//! Opens an agent brain's two pipes inside the computer (see `potato/acp_brain.rs`).
//!
//! - The agent pipe is a root shell running the launch script (written by `potato/acp_launch.rs`). The script runs the guards, then starts the agent
//!   as its own user in its own private view. The first lines on this pipe are the `NAME=value` settings the agent starts with, ended by an empty
//!   line; everything after is the agent's own conversation. The settings are never an argument and never a file.
//! - The tools pipe is the bridge program (`pm-sbx-acp-tools`, root). The agent's tool server talks to it over a socket only the agent's user and root
//!   can reach; every request comes up this pipe to the app, which decides (`sandbox_calls`). It is started first and must say it is ready.
//!
//! A closed pipe, or a program that does not start, is an error here. The caller stops both pipes and clears the agent's processes
//! (`Sandbox::acp_clear`) however the brain ended.

use std::time::Duration;

use serde_json::{json, Value};

use super::wsl::{GuestUser, Pipe, PipeLimits, SandboxName, Wsl, SHORT};
use super::{SandboxError, SbxResult};

/// The bridge program, installed by the base recipe and by the guest refresh.
pub const TOOLS_BRIDGE: &str = "/usr/local/sbin/pm-sbx-acp-tools";
/// The tool server the agent starts (MCP over its standard input and output). Readable by the agent's user.
pub const BOT_TOOLS: &str = "/usr/local/lib/pm-acp/pm-sbx-bot-tools";
/// Where the launch script is written (root only) before it runs.
pub const LAUNCH_PATH: &str = "/run/pm-acp-launch.sh";
const READY_WAIT: Duration = Duration::from_secs(10);

/// What to open.
pub struct Start {
    pub bot: String,
    /// The launch script text (no secret in it).
    pub script: String,
    /// What the agent starts with: names and values (the key relay's base address and token). Only these cross.
    pub env: Vec<(String, String)>,
    /// The tools bridge's lock: the agent's tool server must show it.
    pub token: String,
    /// The tool specs the tool server offers (`[{name, description, parameters}]`).
    pub tools: Value,
}

pub struct Pipes {
    pub agent: Box<dyn Pipe>,
    pub tools: Box<dyn Pipe>,
}

fn failed(what: &str) -> SandboxError {
    SandboxError::new("SANDBOX_AGENT_START", format!("The agent could not be started in the computer ({what})."))
}

/// A setting name the agent may be given: capital letters, digits and `_`, not starting with a digit.
pub fn env_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && !name.as_bytes()[0].is_ascii_digit() && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

pub fn env_value_ok(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4096 && !value.chars().any(|c| c == '\n' || c == '\r' || c == '\0')
}

pub fn open(wsl: &Wsl, name: &SandboxName, start: &Start) -> SbxResult<Pipes> {
    if start.env.iter().any(|(n, v)| !env_name_ok(n) || !env_value_ok(v)) {
        return Err(failed("a setting was not valid"));
    }
    let staged = wsl
        .exec(name, GuestUser::Root, &["/bin/sh", "-c", &format!("umask 077; cat > {LAUNCH_PATH}")], Some(start.script.clone().into_bytes()), SHORT)
        .map_err(|_| failed("the program could not be written"))?;
    if !staged.success() {
        return Err(failed("the program could not be written"));
    }
    let mut tools = wsl.spawn_piped_root(name, &["/usr/bin/python3", "-I", TOOLS_BRIDGE], PipeLimits::HUB).map_err(|_| failed("the tools program did not start"))?;
    let line = json!({ "start": { "bot": start.bot, "token": start.token, "tools": start.tools } }).to_string();
    let ready = tools.send(&line).ok().and_then(|_| tools.recv(READY_WAIT).ok().flatten()).is_some_and(|answer| answer.contains("\"ready\""));
    if !ready {
        tools.stop();
        return Err(failed("the tools program did not answer"));
    }
    let mut agent = match wsl.spawn_piped_root(name, &["/bin/sh", LAUNCH_PATH], PipeLimits::HUB) {
        Ok(pipe) => pipe,
        Err(_) => {
            tools.stop();
            return Err(failed("the program did not start"));
        }
    };
    let sent = start.env.iter().try_for_each(|(n, v)| agent.send(&format!("{n}={v}"))).and_then(|_| agent.send(""));
    if sent.is_err() {
        agent.stop();
        tools.stop();
        return Err(failed("the program closed at once"));
    }
    Ok(Pipes { agent, tools })
}

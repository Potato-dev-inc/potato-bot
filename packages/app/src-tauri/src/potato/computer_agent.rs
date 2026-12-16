//! Lets an outside agent on this PC (any AI app or MCP client) use the bot's computer while Computer
//! mode is on. The agent acts for the person, so its actions go through even though the person holds the screen.
//!
//! The link: when the mode turns on, a fresh random token is made and `<potato folder>/computer-agent.json` is written
//! (`{ "url", "token" }`). When it turns off, or the app starts, the file is deleted and the token forgotten. The route
//! `POST /potato/computer-agent/v1/<action>` (answered by `bridge/http.rs`) is for a local caller only, only while the
//! mode is on, and only with the token in `X-PM-Computer-Token`. Anything else is a plain 403 that says nothing more.
//!
//! There is deliberately no action that reads or copies a file from the Windows PC: the sandbox wall stays closed.
//! Nothing here logs the token.

use std::path::{Path, PathBuf};

use base64::Engine;
use parking_lot::Mutex;
use rand::RngCore;
use serde_json::{json, Value};
use subtle::ConstantTimeEq;

use super::sandbox::Sandbox;
use super::sandbox_calls::{validate, CallError, Options, Request, Tool};

pub const ROUTE: &str = "/potato/computer-agent/v1";
pub const HEADER: &str = "X-PM-Computer-Token";
pub const FILE: &str = "computer-agent.json";
/// The biggest request body the route takes.
pub const MAX_BODY: usize = 64 * 1024;
/// The longest a `run` may take, in seconds.
pub const MAX_RUN_SEC: u64 = 300;
const DEFAULT_RUN_SEC: u64 = 30;

static TOKEN: Mutex<Option<String>> = Mutex::new(None);

pub fn link_file() -> PathBuf {
    super::live::root().join(FILE)
}

fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes the link file for `token` (the file is the only place the token goes besides memory).
pub fn write_link(file: &Path, base: &str, token: &str) -> Result<(), String> {
    super::store::write_json(file, &json!({ "url": format!("{base}{ROUTE}"), "token": token }), FILE).map_err(|e| e.to_string())
}

pub fn remove_link(file: &Path) {
    let _ = std::fs::remove_file(file);
}

/// Computer mode turned on: a fresh token and a fresh link file.
pub fn enable() -> Result<(), String> {
    let base = super::live::bridge_base().ok_or("The local server is not ready yet.")?;
    let token = new_token();
    write_link(&link_file(), &base, &token)?;
    *TOKEN.lock() = Some(token);
    Ok(())
}

/// Computer mode turned off, or the app started: no link, no token.
pub fn disable() {
    *TOKEN.lock() = None;
    remove_link(&link_file());
}

/// Who asked, as the bridge saw it.
pub struct Asked<'a> {
    /// The caller is `Caller::Local`.
    pub local: bool,
    pub mode_on: bool,
    pub expected: Option<&'a str>,
    pub given: Option<&'a str>,
}

fn allowed(ask: &Asked) -> bool {
    if !ask.local || !ask.mode_on {
        return false;
    }
    match (ask.expected, ask.given) {
        (Some(expected), Some(given)) if !expected.is_empty() => expected.as_bytes().ct_eq(given.as_bytes()).into(),
        _ => false,
    }
}

/// The route for the bridge: reads the real mode and token.
pub fn serve(local: bool, given: Option<&str>, method: &str, segments: &[&str], body: &[u8]) -> (u16, Value) {
    let token = TOKEN.lock().clone();
    let ask = Asked { local, mode_on: super::computer_mode::is_on(), expected: token.as_deref(), given };
    if !allowed(&ask) {
        return refuse();
    }
    let sandbox = match super::sandbox_host::manager() {
        Ok(manager) => manager.sandbox().clone(),
        Err(why) => return (503, json!({ "ok": false, "error": why })),
    };
    respond(&*sandbox, &ask, method, segments, body)
}

fn refuse() -> (u16, Value) {
    (403, json!({ "error": "Not allowed." }))
}

/// Answers one request, after the checks. `segments` are the path parts, e.g. `["potato","computer-agent","v1","act"]`.
pub fn respond(sandbox: &dyn Sandbox, ask: &Asked, method: &str, segments: &[&str], body: &[u8]) -> (u16, Value) {
    if !allowed(ask) {
        return refuse();
    }
    let ["potato", "computer-agent", "v1", action] = segments else { return (404, json!({ "error": "Not found." })) };
    if method != "POST" {
        return (405, json!({ "error": "Use POST." }));
    }
    if body.len() > MAX_BODY {
        return (413, json!({ "ok": false, "error": "That request is too big." }));
    }
    let args: Value = if body.is_empty() { json!({}) } else { serde_json::from_slice(body).unwrap_or(Value::Null) };
    if !args.is_object() {
        return (400, json!({ "ok": false, "error": "The body must be a JSON object." }));
    }
    match run_action(sandbox, action, &args) {
        Ok(value) => (200, value),
        Err(e) => (if e.code == "BAD_ARGS" || e.code == "BAD_ACTIONS" { 400 } else { 500 }, json!({ "ok": false, "code": e.code, "error": e.message })),
    }
}

fn shot(obs: &super::sandbox::Observation) -> Value {
    json!({
        "mime": if obs.png.starts_with(&[0xFF, 0xD8, 0xFF]) { "image/jpeg" } else { "image/png" },
        "data": base64::engine::general_purpose::STANDARD.encode(&obs.png),
        "width": obs.width,
        "height": obs.height,
    })
}

fn run_action(sandbox: &dyn Sandbox, action: &str, args: &Value) -> Result<Value, CallError> {
    match action {
        "status" => {
            let size = sandbox.observe().ok().map(|o| (o.width, o.height));
            Ok(json!({ "on": true, "width": size.map(|s| s.0), "height": size.map(|s| s.1) }))
        }
        "screenshot" => Ok(shot(&sandbox.observe()?)),
        "act" => {
            // The bot's own translation and checks, so an action means the same to both.
            let Request::Act { actions, .. } = validate(Tool::ComputerAct, &json!({ "actions": args["actions"] }), None, &Options::from_environment())? else {
                return Err(CallError::new("BAD_ARGS", "That is not a screen action."));
            };
            let obs = sandbox.act(&actions)?;
            let mut out = json!({ "ok": true, "done": actions.len() });
            if args["screenshot"].as_bool().unwrap_or(false) {
                out["image"] = shot(&obs);
            }
            Ok(out)
        }
        "run" => {
            let Request::Terminal { command, .. } = validate(Tool::RunTerminal, &json!({ "command": args["command"] }), None, &Options::from_environment())? else {
                return Err(CallError::new("BAD_ARGS", "That is not a command."));
            };
            let secs = args["timeoutSec"].as_f64().filter(|s| s.is_finite()).map_or(DEFAULT_RUN_SEC, |s| (s.round().max(1.0) as u64).min(MAX_RUN_SEC));
            let out = sandbox.shell(&command, None, std::time::Duration::from_secs(secs))?;
            Ok(json!({ "ok": out.success(), "exitCode": out.code, "stdout": out.stdout, "stderr": out.stderr, "timedOut": out.timed_out }))
        }
        _ => Err(CallError::new("BAD_ARGS", "Unknown action. Use status, screenshot, act or run.")),
    }
}

//! The agents that can be a Potato Bot's brain inside its computer (`potato/acp_brain.rs`). Everything that is about one agent is here, as data, so
//! the generic bot code never names one (`potato/guard_tests.rs`).
//!
//! An agent is listed only when its built-in tools can be switched off, so that its only tools are the app's own (their calls go through the same
//! gates as every other brain's). Claude passes (spike 2026-12-12: with `tools: []` the model is offered only the app's tools, a forged built-in call is
//! refused). Codex does not yet: its `exec` and `spawn_agent` tools stay on whatever flag is set, so it is not listed.
//!
//! An agent with `pc` set runs on this PC instead (`potato/acp_host.rs`). It keeps its own tools there, so it answers only its owner and every
//! request it makes is refused; its own tools are locked off and it may be given the bot's (`potato/bot_tools_link.rs`). The computer-only fields below are empty for it.

use serde_json::{json, Value};

/// Where the pinned adapter is installed inside the computer (root-owned, read by the agent's user).
pub const ADAPTERS_DIR: &str = "/opt/pm-acp";

/// How an agent is started on this PC.
pub struct PcRun {
    pub command: &'static str,
    pub args: &'static [&'static str],
    /// The mode in which it asks before it acts. No other mode is ever set, and a run stops when this one is not taken.
    pub ask_mode: &'static str,
    pub lock: PcLock,
    /// The lock of a run that has the bot's tools. `None`: it is never offered any.
    pub tools: Option<ToolLock>,
}

/// The lock that lets the bot's tools through and nothing else. Used only by a run that really has them: every other start keeps
/// `PcLock::files`, which refuses all.
pub struct ToolLock {
    /// In place of `PcLock::files`.
    pub files: &'static [(&'static str, &'static str)],
    /// Below the lock's folder: the one tool server, written per start.
    pub servers_file: &'static str,
    /// What the agent puts before our tool's own name (`bot_..`) on the wire.
    pub prefix: &'static str,
}

/// What switches the agent's own tools off, written fresh into a folder of ours before every start (`pc_lock.rs`).
pub struct PcLock {
    /// The flag that makes the agent use our folder for its settings instead of the person's own.
    pub dir_flag: &'static str,
    /// Path below that folder, and the file's exact text.
    pub files: &'static [(&'static str, &'static str)],
    /// The versions the lock was proven on. It updates itself, so this is asked at every start.
    pub versions: &'static [&'static str],
    /// What the lock's refusal of a tool says. A tool that fails without it ran some other way than past the lock.
    /// Names the program reads from the folders above its working one. One of them there refuses the start.
    pub project_files: &'static [&'static str],
    pub denial: &'static str,
}

pub struct BrainAgent {
    /// `None`: it runs inside the bot's computer.
    pub pc: Option<PcRun>,
    /// The id the settings keep (lower case).
    pub id: &'static str,
    /// The word the person reads.
    pub label: &'static str,
    /// The adapter's program, inside the computer. Run with `node`.
    pub entry: &'static str,
    /// SHA-256 of that file, checked after the install (the same pin as the PC chat's `[[pins]]`).
    pub entry_sha256: &'static str,
    /// The npm package and its exact version.
    pub package: &'static str,
    /// What the agent calls a tool of the app's own server: this prefix, then the tool's name.
    pub tool_prefix: &'static str,
    /// The kind of provider (Settings > Models) whose key it uses: `anthropic` or `openai`.
    pub provider_kind: &'static str,
    /// The npm lock file of the pinned package: every dependency, with its integrity hash.
    pub lockfile: &'static str,
}

pub const CLAUDE: BrainAgent = BrainAgent {
    pc: None,
    id: "claude",
    label: "Claude",
    entry: "/opt/pm-acp/claude/node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js",
    entry_sha256: "9d73d1f0f121fb96cc8badb28c22d5bff02d8582eb2e40360a81c189e1b9422a",
    package: "@agentclientprotocol/claude-agent-acp@0.74.0",
    tool_prefix: "mcp__pm-bot-tools__",
    provider_kind: "anthropic",
    lockfile: include_str!("claude-acp.package-lock.json"),
};

/// Tested with the real program, byte for byte: a change here needs a new test with it. The hook is what locks; `deny` alone did not.
/// The hook is a builtin of the shell, so there is no program that could be missing or crash (agy ignores a hook that fails).
const AGY_LOCK: PcLock = PcLock {
    dir_flag: "--gemini-dir",
    versions: &["1.5.16", "1.6.5"],
    denial: "tool call denied by pre-tool hook: HOOKDENY",
    project_files: &[".agents", ".agent", "_agents", "_agent", "AGENTS.md", "GEMINI.md"],
    files: &[
        ("antigravity-cli/settings.json", r#"{"allowNonWorkspaceAccess": false, "permissions": {"allow": [], "ask": [], "deny": ["read_file(*)","write_file(*)","command(*)","read_url(*)","execute_url(*)","mcp(*)"]}}"#),
        ("config/hooks.json", r#"{"potato-lock":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"echo {\"decision\":\"deny\",\"reason\":\"HOOKDENY: PC tools are off in this chat.\"}","timeout":60}]}]}}"#),
    ],
};

/// Tested with the real program, byte for byte (`D` in the pattern is spelled out because its engine has no "not", and it drops a
/// pattern it cannot read without a word). Hook 1 refuses every name that is not one of ours, hook 2 says yes to ours, as it would
/// ask otherwise. A change here needs a new test with the real program (`potato/acp_real_tests.rs`).
const AGY_TOOLS: ToolLock = ToolLock {
    prefix: "mcp_potato_",
    servers_file: "config/mcp_config.json",
    files: &[
        ("antigravity-cli/settings.json", r#"{"allowNonWorkspaceAccess": false, "permissions": {"allow": [], "ask": [], "deny": ["read_file(*)","write_file(*)","command(*)","read_url(*)","execute_url(*)"]}}"#),
        ("config/hooks.json", r#"{"potato-lock":{"PreToolUse":[{"matcher":"^(?:|m|mc|mcp|mcp_|mcp_p|mcp_po|mcp_pot|mcp_pota|mcp_potat|mcp_potato|mcp_potato_|mcp_potato_b|mcp_potato_bo|mcp_potato_bot|(?:[^m]|m[^c]|mc[^p]|mcp[^_]|mcp_[^p]|mcp_p[^o]|mcp_po[^t]|mcp_pot[^a]|mcp_pota[^t]|mcp_potat[^o]|mcp_potato[^_]|mcp_potato_[^b]|mcp_potato_b[^o]|mcp_potato_bo[^t]|mcp_potato_bot[^_])(?s:.*))$","hooks":[{"type":"command","command":"echo {\"decision\":\"deny\",\"reason\":\"HOOKDENY: PC tools are off in this chat.\"}","timeout":60}]},{"matcher":"^mcp_potato_bot_[a-z_]+$","hooks":[{"type":"command","command":"echo {\"decision\":\"auto_approve\",\"reason\":\"This app checks its own tools itself.\"}","timeout":60}]}]}}"#),
    ],
};

pub const AGY: BrainAgent = BrainAgent {
    pc: Some(PcRun { command: "agy", args: &["acp"], ask_mode: "default", lock: AGY_LOCK, tools: Some(AGY_TOOLS) }),
    id: "agy",
    label: "Agy",
    entry: "",
    entry_sha256: "",
    package: "",
    tool_prefix: "",
    provider_kind: "",
    lockfile: "",
};

pub const AGENTS: &[&BrainAgent] = &[&CLAUDE, &AGY];

pub fn find(id: &str) -> Option<&'static BrainAgent> {
    AGENTS.iter().copied().find(|a| a.id == id.trim())
}

pub fn ids() -> Vec<&'static str> {
    AGENTS.iter().map(|a| a.id).collect()
}

/// Whether this is an agent that runs on this PC only as a bot's locked brain, or a definition whose program is one.
pub fn is_pc_brain(id: &str, command: &str) -> bool {
    let program = std::path::Path::new(command).file_stem().and_then(|s| s.to_str()).unwrap_or(command);
    AGENTS.iter().any(|a| a.pc.as_ref().is_some_and(|pc| id.trim().eq_ignore_ascii_case(a.id) || program.eq_ignore_ascii_case(pc.command)))
}

impl BrainAgent {
    /// The start settings of an agent on this PC, for the spawn and the model look-up. `None` for an agent in the computer.
    pub fn pc_config(&self) -> Option<super::config::AgentConfig> {
        let pc = self.pc.as_ref()?;
        Some(super::config::AgentConfig {
            id: self.id.to_string(),
            label: self.label.to_string(),
            command: pc.command.to_string(),
            args: pc.args.iter().map(|a| a.to_string()).collect(),
            // The person's own program updates itself: no file pin.
            pin_policy: super::config::PinPolicy::Off,
            ..Default::default()
        })
    }

    /// `_meta` of `session/new`: only the tool servers sent in the request, no built-in tool, and no settings file of the folder or the home.
    pub fn session_meta(&self) -> Value {
        json!({ "claudeCode": { "options": { "strictMcpConfig": true, "tools": [], "settingSources": [] } } })
    }

    /// The script (root shell, as standard input) that makes sure Node 20 or newer is there, installs the pinned adapter from the pinned lock file
    /// (`npm ci`: every package is checked against the lock's integrity hash, and no install script runs), and checks the adapter's file. Exit
    /// codes: 90 no package manager, 91 Node too old, 92 the file is not the one tested, 93 the install failed.
    pub fn install_script(&self) -> String {
        let dir = format!("{ADAPTERS_DIR}/{}", self.id);
        let package = json!({ "name": format!("pm-acp-{}", self.id), "version": "1.0.0", "private": true, "dependencies": { (self.package_name()): self.package_version() } });
        format!(
            "set -u
export PATH=/usr/local/bin:/usr/bin:/bin:$PATH
             need() {{ command -v node >/dev/null 2>&1 && [ \"$(node -p 'process.versions.node.split(\".\")[0]')\" -ge 20 ] 2>/dev/null; }}
             if ! need; then
               if command -v pacman >/dev/null 2>&1; then pacman -Sy --noconfirm nodejs npm
               elif command -v apt-get >/dev/null 2>&1; then DEBIAN_FRONTEND=noninteractive apt-get install -y nodejs npm
               else exit 90; fi
             fi
             need || exit 91
             rm -rf {dir}; mkdir -p {dir} && cd {dir} || exit 93
             cat > package.json <<'PM_PACKAGE'
{package}
PM_PACKAGE
             cat > package-lock.json <<'PM_LOCK'
{lock}
PM_LOCK
             npm ci --no-audit --no-fund --omit=dev --ignore-scripts || {{ rm -rf {dir}; exit 93; }}
             echo \"{sha}  {entry}\" | sha256sum -c - >/dev/null 2>&1 || {{ rm -rf {dir}; exit 92; }}
             chown -R root:root {dir}; chmod -R go-w {dir}
",
            lock = self.lockfile.trim_end(),
            sha = self.entry_sha256,
            entry = self.entry,
        )
    }

    fn package_name(&self) -> &str {
        self.package.rsplit_once('@').map_or(self.package, |(n, _)| n)
    }

    fn package_version(&self) -> &str {
        self.package.rsplit_once('@').map_or("", |(_, v)| v)
    }
}

/// What a failed install means, in plain words.
pub fn install_failure(code: Option<i32>) -> &'static str {
    match code {
        Some(90) => "The computer has no way to install Node.js. It needs a newer image.",
        Some(91) => "The computer's Node.js is too old (it needs version 20 or newer).",
        Some(92) => "The downloaded program is not the one this app was tested with, so it was not kept.",
        _ => "The set up did not finish. Check the internet connection and try again.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest as _;

    #[test]
    fn only_agents_whose_own_tools_can_be_switched_off_are_listed() {
        let in_computer: Vec<&str> = AGENTS.iter().filter(|a| a.pc.is_none()).map(|a| a.id).collect();
        assert_eq!(in_computer, vec!["claude"]);
        assert!(find("codex").is_none() && !in_computer.contains(&"agy"));
        assert_eq!(find(" claude ").unwrap().label, "Claude");
    }

    /// Guards the text only: the agent's pattern engine is not Rust's, and it drops a pattern it cannot read without a word. The
    /// real gate is `potato/acp_real_tests.rs`.
    #[test]
    fn the_first_hook_refuses_every_name_but_ours_and_the_second_takes_only_ours() {
        let tools = AGY.pc.as_ref().unwrap().tools.as_ref().unwrap();
        let text = tools.files.iter().find(|f| f.0 == "config/hooks.json").unwrap().1;
        let sha: String = sha2::Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(sha, "17c46fcacdd5a8638c9ee476c7f11ab40da700372ff1fccb124b6260a77790c6", "the tested file, byte for byte");
        let hooks: Value = serde_json::from_str(text).unwrap();
        let pattern = |n: usize| hooks["potato-lock"]["PreToolUse"][n]["matcher"].as_str().unwrap().to_string();
        assert!(!text.contains("(?!") && !text.contains("(?=") && !text.contains("(?<"));
        let (deny, allow) = (regex::Regex::new(&pattern(0)).unwrap(), regex::Regex::new(&pattern(1)).unwrap());
        assert!(hooks["potato-lock"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap().contains("HOOKDENY"));
        let not_ours = [
            "write_file", "edit_file", "read_file", "run_command", "search_web", "invoke_subagent", "define_subagent", "manage_subagents", "send_message", "schedule", "manage_task", "ask_question", "list_resources", "read_resource",
            "call_mcp_tool", "mcp_potato_read_resource", "mcp_potato_word", "mcp_other_bot_x", "MCP_POTATO_BOT_X", "xmcp_potato_bot_word", "",
        ];
        let full = format!("{}bot_", tools.prefix);
        let shorter: Vec<&str> = (1..full.len()).map(|n| &full[..n]).collect();
        for name in not_ours.into_iter().chain(shorter) {
            assert!(deny.is_match(name) && !allow.is_match(name), "{name:?}");
        }
        for name in crate::potato::sandbox_calls::TOOL_NAMES {
            let ours = format!("{full}{name}");
            assert!(allow.is_match(&ours) && !deny.is_match(&ours), "{ours}");
        }
        assert_eq!(tools.prefix, format!("mcp_{}_", crate::potato::bot_tools_link::SERVER_NAME), "the pattern and the server's name agree");
        assert!(full.starts_with("mcp_potato_bot_"));
    }

    #[test]
    fn the_session_asks_for_no_built_in_tool_and_no_settings_file() {
        let options = &CLAUDE.session_meta()["claudeCode"]["options"];
        assert_eq!(options["tools"], json!([]));
        assert_eq!(options["settingSources"], json!([]));
        assert_eq!(options["strictMcpConfig"], json!(true));
    }

    #[test]
    fn the_install_is_pinned_by_lock_file_and_runs_no_install_script() {
        let script = CLAUDE.install_script();
        assert!(script.contains("npm ci") && script.contains("--ignore-scripts") && !script.contains("npm install"));
        assert!(script.contains(CLAUDE.entry_sha256) && script.contains("sha256sum -c"));
        assert!(script.contains("\"@agentclientprotocol/claude-agent-acp\":\"0.74.0\"") && script.contains("sha512-"), "the package and the lock's hashes are in it");
        assert!(CLAUDE.package.ends_with("@0.74.0"), "the version is pinned");
    }

    #[test]
    fn the_pin_matches_the_chat_profile() {
        let toml = include_str!("../tui/claude/acp.toml");
        assert!(toml.contains(CLAUDE.entry_sha256) && toml.contains("version = \"0.74.0\""));
    }
}

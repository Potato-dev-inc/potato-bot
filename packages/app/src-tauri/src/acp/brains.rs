//! The agents that can be a Potato Bot's brain inside its computer (`potato/acp_brain.rs`). Everything that is about one agent is here, as data, so
//! the generic bot code never names one (`potato/guard_tests.rs`).
//!
//! An agent is listed only when its built-in tools can be switched off, so that its only tools are the app's own (their calls go through the same
//! gates as every other brain's). Claude passes (spike 2026-12-12: with `tools: []` the model is offered only the app's tools, a forged built-in call is
//! refused). Codex does not yet: its `exec` and `spawn_agent` tools stay on whatever flag is set, so it is not listed.

use serde_json::{json, Value};

/// Where the pinned adapter is installed inside the computer (root-owned, read by the agent's user).
pub const ADAPTERS_DIR: &str = "/opt/pm-acp";

pub struct BrainAgent {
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
    id: "claude",
    label: "Claude",
    entry: "/opt/pm-acp/claude/node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js",
    entry_sha256: "9d73d1f0f121fb96cc8badb28c22d5bff02d8582eb2e40360a81c189e1b9422a",
    package: "@agentclientprotocol/claude-agent-acp@0.74.0",
    tool_prefix: "mcp__pm-bot-tools__",
    provider_kind: "anthropic",
    lockfile: include_str!("claude-acp.package-lock.json"),
};

pub const AGENTS: &[&BrainAgent] = &[&CLAUDE];

pub fn find(id: &str) -> Option<&'static BrainAgent> {
    AGENTS.iter().copied().find(|a| a.id == id.trim())
}

pub fn ids() -> Vec<&'static str> {
    AGENTS.iter().map(|a| a.id).collect()
}

impl BrainAgent {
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

    #[test]
    fn only_agents_whose_own_tools_can_be_switched_off_are_listed() {
        assert_eq!(ids(), vec!["claude"]);
        assert!(find("codex").is_none() && find("agy").is_none());
        assert_eq!(find(" claude ").unwrap().label, "Claude");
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

//! The brain's environment (spec section 6.3). It is an allowlist: the process starts from
//! `env_clear()` and gets only the names below, nothing inherited.
//!
//! - always: `PATH`, `SystemRoot`, `WINDIR`, `TEMP`, `TMP`;
//! - the home variables, only for the Go plan brain and the Anthropic plan brain (each runs the person's own sign-in; the brain never reads it);
//! - the brain's own settings: `FISHD_PROVIDER`, `FISHD_MODEL`, `FISHD_VAULT`, `FISHD_PERSONA_DIR`,
//!   `FISHD_STATE_DIR`, `FISHD_PACK`, plus the fixed `FISHD_VOICE=0`, `FISHD_GATE=heuristic` and
//!   `FISHD_SHARE_DIR` (an empty folder);
//! - `DEEPSEEK_API_KEY`, only for the DeepSeek brain, and only in the environment: never an argument;
//! - the Go plan's key (`GO_KEY_NAME`), only for the Go brain and only when the host found the key;
//! - `PM_POTATO_URL`, `PM_POTATO_TOKEN`, `PM_POTATO_BOT`.
//!
//! Never in it: any `PUPPET_MASTER_*` variable (so no port file and no local secret reach the brain),
//! any other secret. `Debug` prints names only. Pure: the caller passes in what it read from the host.

use std::fmt;
use std::path::Path;
use std::process::Command;

use super::wire_names;

/// The names the host contributes, in the form the host spells them.
pub const HOST_NAMES: [&str; 5] = ["PATH", "SystemRoot", "WINDIR", "TEMP", "TMP"];
/// Where the Go plan sign-in file is looked for.
pub const HOME_NAMES: [&str; 5] = ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_DATA_HOME"];
pub const KEY_NAME: &str = "DEEPSEEK_API_KEY";
pub const GO_KEY_NAME: &str = wire_names::GO_KEY_ENV;
/// The key of a Custom (OpenAI-compatible) brain. In the environment only, like the DeepSeek one.
pub const CUSTOM_KEY_NAME: &str = "POTATO_PROVIDER_API_KEY";
/// The key of the Anthropic (API key) brain. In the environment only, for that brain only.
pub const ANTHROPIC_KEY_NAME: &str = wire_names::ANTHROPIC_KEY_ENV;
/// Where the Anthropic plan brain finds the person's own Anthropic Code settings folder, when they moved it.
const HOME_DIR_NAME: &str = super::anthropic_cli::CONFIG_DIR_ENV;

#[cfg(debug_assertions)]
const DEBUG_BASE_URL: &str = "FISHD_DEEPSEEK_BASE_URL";

/// Which model the brain talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brain {
    /// Pays the model maker per message, with the person's own key.
    DeepSeek,
    /// Uses the person's Go plan sign-in. Needs the home variables.
    Go,
    /// Any OpenAI-compatible endpoint with a key, a base URL and a model.
    Custom,
    /// Anthropic with the person's Anthropic API key.
    Anthropic,
    /// Anthropic on the person's plan: the brain runs their own the program program, signed in by them. No key.
    AnthropicPlan,
}

/// What the host process has, read once by the caller.
#[derive(Debug, Clone, Default)]
pub struct HostEnv {
    pub values: Vec<(String, String)>,
}

impl HostEnv {
    /// `PATH` is passed in (the app's own discovered path), the rest is read from this process.
    pub fn from_process(path: &str) -> HostEnv {
        let mut values = vec![("PATH".to_string(), path.to_string())];
        for name in HOST_NAMES.iter().skip(1).chain(HOME_NAMES.iter()).chain([HOME_DIR_NAME].iter()) {
            if let Some(value) = std::env::var_os(name).and_then(|v| v.into_string().ok()).filter(|v| !v.is_empty()) {
                values.push(((*name).to_string(), value));
            }
        }
        // Debug builds only: the brain may be pointed at a local stand-in for the model maker.
        #[cfg(debug_assertions)]
        if let Ok(value) = std::env::var(DEBUG_BASE_URL) {
            values.push((DEBUG_BASE_URL.to_string(), value));
        }
        HostEnv { values }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.values.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// Everything the environment is made from.
pub struct Inputs<'a> {
    pub brain: Brain,
    pub pack: &'a str,
    pub model: Option<&'a str>,
    pub vault: &'a Path,
    pub persona_dir: &'a Path,
    pub state_dir: &'a Path,
    /// An empty folder, so the brain has nothing to share.
    pub share_dir: &'a Path,
    pub url: &'a str,
    pub token: &'a str,
    pub bot: &'a str,
    /// This install's random secret (`store::session_salt`): the brain keys the model server's session id with it.
    pub session_salt: &'a str,
    /// Read from the credential store by the caller; used only for `Brain::DeepSeek`.
    pub deepseek_key: Option<&'a str>,
    /// The active Go plan key, read by the host; used only for `Brain::Go`.
    pub go_key: Option<&'a str>,
    /// A Custom brain's endpoint and key (read from the credential store by the caller).
    pub custom_base_url: Option<&'a str>,
    pub custom_key: Option<&'a str>,
    /// The Anthropic brain's API key (only for `Brain::Anthropic`) and the path of the person's the program program (only for `Brain::AnthropicPlan`).
    pub anthropic_key: Option<&'a str>,
    pub plan_bin: Option<&'a str>,
    pub host: &'a HostEnv,
}

/// The built environment: names and values. `Debug` shows the names and never a value.
#[derive(Clone)]
pub struct BrainEnv {
    vars: Vec<(String, String)>,
}

impl fmt::Debug for BrainEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrainEnv").field("names", &self.names()).finish()
    }
}

impl BrainEnv {
    pub fn names(&self) -> Vec<&str> {
        self.vars.iter().map(|(k, _)| k.as_str()).collect()
    }

    #[cfg(test)]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// The exact secret values in it, for the log cleaner.
    pub fn secrets(&self) -> Vec<String> {
        self.vars
            .iter()
            .filter(|(k, _)| k == KEY_NAME || k == GO_KEY_NAME || k == CUSTOM_KEY_NAME || k == ANTHROPIC_KEY_NAME || k == "PM_POTATO_TOKEN")
            .map(|(_, v)| v.clone())
            .collect()
    }

    /// Clears the command's environment and sets exactly this one.
    pub fn apply(&self, command: &mut Command) {
        command.env_clear();
        for (name, value) in &self.vars {
            command.env(name, value);
        }
    }
}

fn is_allowed(name: &str, brain: Brain) -> bool {
    #[cfg(debug_assertions)]
    if brain == Brain::DeepSeek && name == DEBUG_BASE_URL {
        return true;
    }
    HOST_NAMES.iter().any(|n| n.eq_ignore_ascii_case(name))
        || (matches!(brain, Brain::Go | Brain::AnthropicPlan) && HOME_NAMES.iter().any(|n| n.eq_ignore_ascii_case(name)))
        || (brain == Brain::AnthropicPlan && name.eq_ignore_ascii_case(HOME_DIR_NAME))
}

pub fn build(i: &Inputs) -> BrainEnv {
    let mut vars: Vec<(String, String)> = Vec::new();
    for (name, value) in &i.host.values {
        if is_allowed(name, i.brain) && !vars.iter().any(|(k, _)| k.eq_ignore_ascii_case(name)) {
            vars.push((name.clone(), value.clone()));
        }
    }
    if i.host.get("PATH").is_none() {
        vars.push(("PATH".into(), String::new()));
    }
    let provider = match i.brain {
        Brain::DeepSeek => wire_names::DEEPSEEK,
        Brain::Go => wire_names::GO,
        Brain::Custom => wire_names::CUSTOM,
        Brain::Anthropic => wire_names::ANTHROPIC,
        Brain::AnthropicPlan => wire_names::ANTHROPIC_PLAN,
    };
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut own = vec![
        ("FISHD_PROVIDER", provider.to_string()),
        ("FISHD_VAULT", path(i.vault)),
        ("FISHD_PERSONA_DIR", path(i.persona_dir)),
        ("FISHD_STATE_DIR", path(i.state_dir)),
        ("FISHD_PACK", i.pack.to_string()),
        ("FISHD_VOICE", "0".to_string()),
        ("FISHD_GATE", "heuristic".to_string()),
        ("FISHD_SHARE_DIR", path(i.share_dir)),
        ("PM_POTATO_URL", i.url.to_string()),
        ("PM_POTATO_TOKEN", i.token.to_string()),
        ("PM_POTATO_BOT", i.bot.to_string()),
        ("PM_POTATO_SESSION_SALT", i.session_salt.to_string()),
    ];
    if let Some(model) = i.model.filter(|m| !m.trim().is_empty()) {
        own.push(("FISHD_MODEL", model.trim().to_string()));
    }
    vars.extend(own.into_iter().map(|(k, v)| (k.to_string(), v)));
    if let (Brain::DeepSeek, Some(key)) = (i.brain, i.deepseek_key.filter(|k| !k.is_empty())) {
        vars.push((KEY_NAME.to_string(), key.to_string()));
    }
    if let (Brain::Go, Some(key)) = (i.brain, i.go_key.filter(|k| !k.trim().is_empty())) {
        vars.push((GO_KEY_NAME.to_string(), key.trim().to_string()));
    }
    if let (Brain::Custom, Some(key)) = (i.brain, i.custom_key.filter(|k| !k.is_empty())) {
        vars.push((CUSTOM_KEY_NAME.to_string(), key.to_string()));
        if let Some(base) = i.custom_base_url.filter(|u| !u.trim().is_empty()) {
            vars.push(("PM_PROVIDER_BASE_URL".to_string(), base.trim().to_string()));
        }
    }
    if let (Brain::Anthropic, Some(key)) = (i.brain, i.anthropic_key.filter(|k| !k.trim().is_empty())) {
        vars.push((ANTHROPIC_KEY_NAME.to_string(), key.trim().to_string()));
    }
    if let (Brain::AnthropicPlan, Some(bin)) = (i.brain, i.plan_bin.filter(|b| !b.trim().is_empty())) {
        vars.push((wire_names::PLAN_BIN_ENV.to_string(), bin.trim().to_string()));
    }
    BrainEnv { vars }
}

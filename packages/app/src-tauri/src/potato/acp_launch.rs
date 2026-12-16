//! The launch script of a long-lived agent brain (`acp_brain.rs`): the same guards as one agent turn (`custom_agents.rs`), then the agent starts as its
//! own user in its own private view, and keeps running with the host's pipe as its standard input and output.
//!
//! Differences from a one-turn run, and why:
//! - the settings (`NAME=value` lines, then an empty line) are read from the pipe, and what follows is the agent's own conversation;
//! - there is no time limit (the host stops it: idle, Stop, a crash), and every process of the agent's user is cleared when it ends;
//! - the agent's own messages to standard error are folded into standard output, so a guard that fails ("... Nothing was started.") can be read
//!   by the host as plain words. Lines that are not JSON are never shown as they are.
//!
//! The agent uses the agent user, like a one-turn agent: only one of them runs in the computer at a time (the service keeps one slot).

use super::custom_agents::{drop_privs, fill, ns_tail, relay_holes, safe_part, AGENT_HOME, AGENT_PATH, AGENT_UID, FILE_LIMIT_BLOCKS, GUARDS, HOME_IMAGE_DIR, HOME_IMAGE_MB, KILL_FUNCS, TMP_TMPFS_MB};
use super::sandbox::secrets::{CONTROL_FILE, SECRETS_DIR, TOKEN_FILE, VIEW_FILE};
use super::sandbox::shell_quote;

/// The home image of a bot's brain: one per bot, never shared with its one-turn agents.
pub fn home_image(bot: &str) -> String {
    format!("{HOME_IMAGE_DIR}/{}--brain.img", safe_part(bot))
}

/// The script (as text for a root shell). `program` and `entry` are fixed paths inside the computer; `bot` only names the home image.
pub fn launch_script(bot: &str, program: &str, entry: &str) -> String {
    let uid = AGENT_UID.to_string();
    let drop = drop_privs();
    let image = home_image(bot);
    let tail = ns_tail(&drop, true);
    // An agent brain always calls its model through the key relay.
    let (relay_ipt, relay_nft) = relay_holes(true, &uid);
    let fixed = [
        ("UID", uid.as_str()),
        ("HOME", AGENT_HOME),
        ("SECRETS", SECRETS_DIR),
        ("TOKEN", TOKEN_FILE),
        ("VIEW", VIEW_FILE),
        ("CONTROL", CONTROL_FILE),
        ("DROP", drop.as_str()),
        ("HOMEMB", HOME_IMAGE_MB),
        ("TMPMB", TMP_TMPFS_MB),
        ("FSIZE", FILE_LIMIT_BLOCKS),
        ("IMGDIR", HOME_IMAGE_DIR),
        ("IMG", image.as_str()),
        ("NSTAIL", tail.as_str()),
        ("RELAYIPT", relay_ipt.as_str()),
        ("RELAYNFT", relay_nft.as_str()),
    ];
    let (program, entry) = (shell_quote(program), shell_quote(entry));
    let mut script = String::from("set -u\nexec 2>&1\n");
    script.push_str(&fill(KILL_FUNCS, &fixed));
    script.push_str(&fill(GUARDS, &fixed));
    let run = "guards </dev/null\n\
               [ -f @ENTRY@ ] || fail 127 'AGENT_NOT_INSTALLED'\n\
               PROG=$(PATH=@PATH@ command -v @PROG@) || fail 127 'AGENT_NOT_INSTALLED'\n\
               unshare -m --propagation private env -i HOME=@HOME@ PATH=@PATH@ LANG=C.UTF-8 sh /run/pm-agent-ns.sh \"$PROG\" @ENTRY@\n\
               rc=$?\n\
               clear_agent </dev/null || fail 73 'The sandbox could not stop everything the agent started.'\n\
               exit \"$rc\"\n";
    script.push_str(&fill(run, &[("PATH", AGENT_PATH), ("HOME", AGENT_HOME), ("PROG", &program), ("ENTRY", &entry)]));
    script
}

/// What the host reads of a line the agent's shell printed that is not part of the conversation: a guard's plain sentence, or nothing.
/// Anything else (the agent's own chatter) is dropped, so it is never shown.
pub fn guard_words(line: &str) -> Option<String> {
    let line = line.trim();
    if line == "AGENT_NOT_INSTALLED" {
        return Some("not installed".to_string());
    }
    (line.ends_with("Nothing was started.") && line.len() <= 240 && line.is_ascii()).then(|| line.to_string())
}

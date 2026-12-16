//! The plan brain's one question: is the person's own Claude program here, and signed in? The answer comes from running
//! `claude auth status` (the program prints whether it is signed in; nothing is read from its sign-in files), and "Set up" starts
//! the program's own `claude auth login`, which opens the browser. The sign-in itself stays between the person and the program.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use serde::Serialize;

/// The names this file keeps for the rest of `potato/` (which never names an agent): the program, its settings-folder variable, the model ids.
pub const CONFIG_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";
/// Shown after the model of a reply that the person's plan paid for.
pub const PLAN_NOTE: &str = "on your Claude plan";
pub const MODEL_PREFIX: &str = "claude-";
pub const SONNET: &str = "claude-sonnet-5-5";
pub const HAIKU: &str = "claude-haiku-5-5";
pub const OPUS: &str = "claude-opus-5-5";
/// Price rows (prefix, cache hit, miss, output), nano-dollars per token. An unlisted model is charged as the last row.
pub const PRICES: &[(&str, u64, u64, u64)] = &[
    ("claude-haiku-5", 10, 100, 500),
    ("claude-haiku-4", 100, 1_000, 5_000),
    ("claude-sonnet-5", 100, 2_000, 10_000),
    ("claude-sonnet-4", 300, 3_000, 15_000),
    ("claude-opus-5-5", 200, 4_000, 20_000),
    ("claude-opus", 500, 5_000, 25_000),
];

/// The person's own program on this PC, when there is one.
/// On Windows only a real `claude.exe` counts: a `.cmd` shim would need a shell to start, so it is treated as not installed.
pub fn program() -> Option<PathBuf> {
    if !cfg!(windows) {
        return crate::env_probe::find_on_path("claude");
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join("claude.exe")).find(|p| p.is_file())
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PlanState {
    /// No `claude` program was found.
    Missing,
    /// It is here, but not signed in (or it did not answer).
    SignedOut,
    Ready,
}

/// What `claude auth status` printed: signed in when it says `"loggedIn": true`. Anything else is signed out.
pub fn parse_status(output: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(output.trim()).ok().and_then(|v| v.get("loggedIn").and_then(serde_json::Value::as_bool)).unwrap_or(false)
}

/// Finds the program and asks it. Takes up to ten seconds.
pub fn state() -> PlanState {
    let Some(program) = program() else { return PlanState::Missing };
    match status_text(&program) {
        Some(text) if parse_status(&text) => PlanState::Ready,
        _ => PlanState::SignedOut,
    }
}

fn status_text(program: &Path) -> Option<String> {
    let mut command = crate::proc_util::hidden_command(program);
    command.args(["auth", "status", "--json"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = (&mut stdout).take(64 * 1024).read_to_string(&mut text);
        let _ = tx.send(text);
    });
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(text) => {
            let _ = child.wait();
            Some(text)
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

/// Starts the program's own sign-in (it opens the browser). Returns at once; the program is ended after five minutes if still open.
pub fn start_sign_in() -> Result<(), String> {
    // Only one sign-in at a time: a second press while one is open does nothing.
    if SIGN_IN_OPEN.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let started = open_sign_in();
    if started.is_err() {
        SIGN_IN_OPEN.store(false, Ordering::SeqCst);
    }
    started
}

static SIGN_IN_OPEN: AtomicBool = AtomicBool::new(false);

fn open_sign_in() -> Result<(), String> {
    let program: PathBuf = program().ok_or_else(|| "The Claude program is not installed on this PC.".to_string())?;
    let mut command = crate::proc_util::hidden_command(&program);
    command.args(["auth", "login"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|_| "The Claude program could not be opened.".to_string())?;
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(300);
        while std::time::Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                SIGN_IN_OPEN.store(false, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        let _ = child.kill();
        let _ = child.wait();
        SIGN_IN_OPEN.store(false, Ordering::SeqCst);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_in_only_when_the_program_says_so() {
        assert!(parse_status(r#"{"loggedIn": true, "authMethod": "claude.ai"}"#));
        assert!(!parse_status(r#"{"loggedIn": false}"#));
        assert!(!parse_status("Not logged in"));
        assert!(!parse_status(""));
    }

    #[test]
    fn a_second_sign_in_press_does_nothing_while_one_is_open() {
        SIGN_IN_OPEN.store(true, Ordering::SeqCst);
        assert_eq!(start_sign_in(), Ok(()));
        assert!(SIGN_IN_OPEN.load(Ordering::SeqCst), "the open sign-in is still the only one");
        SIGN_IN_OPEN.store(false, Ordering::SeqCst);
    }
}

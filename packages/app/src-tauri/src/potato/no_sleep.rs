//! No sleep: while it is awake, Windows keeps this PC and its display on, and the bot's computer is not stopped for
//! being idle. Awake = the "No sleep" switch, or computer mode on with "also in computer mode" (default on).
//!
//! The prefs are saved in `<potato folder>/no-sleep.json`. A missing or damaged file means the defaults.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter};

use super::{computer_mode, store};

/// Payload `{ on, inComputerMode, awake }`: a pref or the awake state changed.
pub const EVENT: &str = "potato://no-sleep";
const FILE: &str = "no-sleep.json";

/// How long the bot's computer is held up past each 30 s tick of the idle timer (it renews while awake).
pub const SANDBOX_HOLD_MS: i64 = 90_000;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub on: bool,
    pub in_computer_mode: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { on: false, in_computer_mode: true }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoSleep {
    pub on: bool,
    pub in_computer_mode: bool,
    pub awake: bool,
}

/// The one rule: awake when the switch is on, or computer mode is on and the person wants no sleep there.
pub fn awake_for(prefs: Prefs, computer_mode_on: bool) -> bool {
    prefs.on || (computer_mode_on && prefs.in_computer_mode)
}

fn file() -> PathBuf {
    super::live::root().join(FILE)
}

pub fn load_from(path: &Path) -> Prefs {
    store::read_json::<Prefs>(path, FILE).ok().flatten().unwrap_or_default()
}

fn save_to(path: &Path, prefs: &Prefs) -> Result<(), String> {
    store::write_json(path, prefs, FILE).map_err(|e| e.to_string())
}

static AWAKE: AtomicBool = AtomicBool::new(false);
static SENDER: OnceLock<Mutex<Sender<bool>>> = OnceLock::new();

/// True while the PC is being kept awake.
pub fn is_awake() -> bool {
    AWAKE.load(Ordering::SeqCst)
}

/// The execution state belongs to the calling thread, so one long-lived thread sets and clears it.
fn tell_thread(awake: bool) {
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = channel::<bool>();
        let _ = std::thread::Builder::new().name("potato-no-sleep".into()).spawn(move || {
            while let Ok(awake) = rx.recv() {
                set_execution_state(awake);
            }
            set_execution_state(false);
        });
        Mutex::new(tx)
    });
    if let Ok(tx) = sender.lock() {
        let _ = tx.send(awake);
    }
}

#[cfg(windows)]
fn set_execution_state(awake: bool) {
    use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
    let flags = if awake { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
    // SAFETY: plain Win32 call with flag constants; it only changes this thread's power request.
    let previous = unsafe { SetThreadExecutionState(flags) };
    // `previous` is this thread's earlier state: 0 means the call failed.
    tracing::info!(awake, previous = format!("{previous:#x}"), "no sleep: execution state set");
}

#[cfg(not(windows))]
fn set_execution_state(_awake: bool) {}

/// Reads the prefs and computer mode, and brings the awake state in line. Call it at app start and after any change.
pub fn recompute(app: Option<&AppHandle>) -> NoSleep {
    let prefs = load_from(&file());
    let awake = awake_for(prefs, computer_mode::is_on());
    if AWAKE.swap(awake, Ordering::SeqCst) != awake {
        tell_thread(awake);
    }
    let view = NoSleep { on: prefs.on, in_computer_mode: prefs.in_computer_mode, awake };
    if let Some(app) = app {
        let _ = app.emit(EVENT, json!({ "on": view.on, "inComputerMode": view.in_computer_mode, "awake": awake }));
    }
    view
}

#[tauri::command]
pub fn potato_no_sleep_get() -> NoSleep {
    let prefs = load_from(&file());
    NoSleep { on: prefs.on, in_computer_mode: prefs.in_computer_mode, awake: is_awake() }
}

#[tauri::command]
pub fn potato_no_sleep_set(app: AppHandle, on: Option<bool>, in_computer_mode: Option<bool>) -> Result<NoSleep, String> {
    let mut prefs = load_from(&file());
    prefs.on = on.unwrap_or(prefs.on);
    prefs.in_computer_mode = in_computer_mode.unwrap_or(prefs.in_computer_mode);
    save_to(&file(), &prefs)?;
    Ok(recompute(Some(&app)))
}

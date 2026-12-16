//! "Start the bot computer when the app opens" (default on). At app start, in the background, the ACTIVE computer
//! (Mint, Panacea or Ubuntu: the one `Switch` has chosen) is started if one is installed and it is not already up.
//!
//! The pref is saved in `<potato folder>/computer-autostart.json`. A missing or damaged file means the default (on).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter};

use super::store;

/// Payload `{ on }`: the pref changed.
pub const EVENT: &str = "potato://computer-autostart";
const FILE: &str = "computer-autostart.json";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub on: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { on: true }
    }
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

/// The one rule: start only when the pref is on and a computer is installed and asleep. `state` is the manager's word
/// (`not_installed`, `installing`, `incomplete`, `stopped`, `starting`, `running`, `failed`). A `failed` computer is
/// left alone: its reason is already shown, and a start loop at every launch would hide it.
pub fn should_start(prefs: Prefs, state: &str) -> bool {
    prefs.on && state == "stopped"
}

/// At app start: starts the active computer in a background thread (no window, nothing waits for it).
pub fn run_at_startup() {
    let prefs = load_from(&file());
    if !prefs.on {
        return;
    }
    let _ = std::thread::Builder::new().name("potato-computer-autostart".into()).spawn(|| {
        // `manager()` is Err while the sandbox switch is off in Labs: then there is nothing to start.
        let Ok(manager) = super::sandbox_host::manager() else { return };
        let Ok(view) = manager.status() else { return };
        if !should_start(load_from(&file()), view.state) {
            return;
        }
        match manager.start() {
            Ok(()) => tracing::info!(computer = %view.name, "computer autostart: started"),
            Err(error) => tracing::warn!(computer = %view.name, error = %error, "computer autostart: could not start"),
        }
    });
}

#[tauri::command]
pub fn potato_computer_autostart_get() -> Prefs {
    load_from(&file())
}

#[tauri::command]
pub fn potato_computer_autostart_set(app: AppHandle, on: bool) -> Result<Prefs, String> {
    let prefs = Prefs { on };
    save_to(&file(), &prefs)?;
    let _ = app.emit(EVENT, json!({ "on": on }));
    Ok(prefs)
}

//! Computer mode: the app window becomes the bot's computer (the sandbox Linux desktop). On: the computer is running,
//! the person holds the screen (mouse and keyboard, so the bot's desktop actions are refused with `LEASE_HELD_BY_PERSON`)
//! and the screen runs fast. Off: the screen goes back to the bot and the screen runs at its normal pace.
//!
//! The switch is saved in `<potato folder>/computer-mode.json`, so it survives a restart. A restart does not take the
//! screen by itself: the window asks again when it opens (`potato_computer_mode_set(true)` can be repeated safely).

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter};

use super::sandbox::manager::Manager;
use super::sandbox::screen::ScreenHub;
use super::sandbox::State;
use super::{sandbox_host, store};

/// Payload `{ on }`: the switch changed. The window and the Potato page read the switch again.
pub const EVENT: &str = "potato://computer-mode";
const FILE: &str = "computer-mode.json";

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    on: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerMode {
    pub on: bool,
}

fn file() -> PathBuf {
    super::live::root().join(FILE)
}

/// The saved switch. A missing or unreadable file is off.
pub fn is_on() -> bool {
    store::read_json::<Saved>(&file(), FILE).ok().flatten().is_some_and(|saved| saved.on)
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// How long after a failed fast-screen step the one retry waits: the viewer has connected by then.
const SPEED_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

/// On: start the computer if it is down, take the screen for the person, then ask for the fast screen. A failed fast
/// screen does not block the mode: the person keeps the screen, and the fast screen is tried once more in the background.
pub fn turn_on(manager: &Arc<Manager>, hub: &Arc<ScreenHub>) -> Result<(), String> {
    let sandbox = manager.sandbox();
    if sandbox.status().map_err(text)?.state != State::Running {
        manager.start().map_err(text)?;
    }
    hub.take_over().map_err(text)?;
    if let Err(error) = sandbox.screen_speed(true) {
        tracing::warn!("computer mode: the fast screen is not ready yet ({}); retrying shortly", error.code);
        let (sandbox, hub) = (sandbox.clone(), hub.clone());
        std::thread::spawn(move || {
            std::thread::sleep(SPEED_RETRY_AFTER);
            // Only while the person still holds the screen: a switch off in the meantime must keep the normal speed.
            if hub.state().phase == "you" && sandbox.screen_speed(true).is_err() {
                tracing::warn!("computer mode: the fast screen is still not ready");
            }
        });
    }
    Ok(())
}

/// Off: give the screen back to the bot and bring the normal screen speed back (the speed is only changed on a running
/// computer). Never fails: a failed step is logged and the rest still runs, so the person can always leave the mode.
pub fn turn_off(manager: &Arc<Manager>, hub: &ScreenHub) {
    if hub.hand_back().is_err() {
        tracing::warn!("computer mode: could not hand the screen back");
    }
    match manager.sandbox().status() {
        Ok(status) if status.state == State::Running => {
            if manager.sandbox().screen_speed(false).is_err() {
                tracing::warn!("computer mode: could not restore the normal screen speed");
            }
        }
        Ok(_) => {}
        Err(_) => tracing::warn!("computer mode: could not read the computer state"),
    }
}

fn save(on: bool) -> Result<(), String> {
    store::write_json(&file(), &Saved { on }, FILE).map_err(text)
}

#[tauri::command]
pub fn potato_computer_mode_get() -> ComputerMode {
    ComputerMode { on: is_on() }
}

#[tauri::command]
pub async fn potato_computer_mode_set(app: AppHandle, on: bool) -> Result<ComputerMode, String> {
    let manager = sandbox_host::manager()?;
    let hub = screen_hub();
    tauri::async_runtime::spawn_blocking(move || if on { turn_on(&manager, &hub) } else { Ok(turn_off(&manager, &hub)) })
        .await
        .map_err(|e| format!("INTERNAL: {e}"))??;
    // Off closes the outside agent's route first, so a failed save cannot leave it open.
    if on {
        super::computer_agent::enable()?;
    } else {
        super::computer_agent::disable();
    }
    save(on)?;
    super::no_sleep::recompute(Some(&app));
    let _ = app.emit(EVENT, json!({ "on": on }));
    Ok(ComputerMode { on })
}

fn screen_hub() -> Arc<ScreenHub> {
    super::sandbox::screen::hub().clone()
}

//! Tauri commands of Lend an App (the person lends an open Windows app to their bot). Windows only for now;
//! other systems get "not supported". Every command but `candidates` and `list` needs the Labs switch
//! `potato_lend_app_enabled`. `potato://lend` (no payload) tells the page to read `potato_lend_list` again.

use crate::potato::lend::session::{self, LentView, Mode};
#[cfg(windows)]
use crate::potato::lend::web::launch_win::RealLaunch;
use crate::potato::lend::web::launch::{Failure, Kind};
use crate::potato::lend::web::manage::{manager, Prepared, RestartOffer, WebView};
use crate::potato::lend::web::proxy::global as web_global;
#[cfg(windows)]
use crate::potato::lend::web::proxy::LocalLink;
use crate::potato::lend::{LendError, WinInfo};

const OFF: &str = "Lend an App is off (Labs)";

fn gate() -> Result<(), String> {
    if crate::potato::live::lend_labs_on() {
        Ok(())
    } else {
        Err(OFF.to_string())
    }
}

fn text(error: LendError) -> String {
    error.to_string()
}

fn mode_of(mode: &str) -> Result<Mode, String> {
    Mode::parse(mode).ok_or_else(|| "mode is visible or hidden".to_string())
}

/// Open windows the person could lend (already-lent ones are included; the page marks them).
#[tauri::command(async)]
pub fn potato_lend_candidates() -> Vec<WinInfo> {
    #[cfg(windows)]
    {
        crate::potato::lend::win::candidates()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[tauri::command(async)]
pub fn potato_lend_start(hwnd: isize, mode: String) -> Result<LentView, String> {
    gate()?;
    session::hub().lend(hwnd, mode_of(&mode)?).map_err(text)
}

#[tauri::command]
pub fn potato_lend_list() -> Vec<LentView> {
    session::hub().list()
}

/// Stops lending. For an app that was restarted for the bot this answers the offer "Restart <app> normally?".
#[tauri::command(async)]
pub fn potato_lend_bring_back(id: String) -> Result<Option<RestartOffer>, String> {
    gate()?;
    session::hub().bring_back(&id).map_err(text)?;
    Ok(manager().stopped(&web_global(), &id))
}

/// Which of these processes could be lent as a web app (for the badge). Reads only; Windows only.
#[tauri::command(async)]
pub fn potato_lend_web_kinds(pids: Vec<u32>) -> std::collections::HashMap<u32, Kind> {
    #[cfg(windows)]
    {
        pids.into_iter().filter_map(|p| manager().kind_of(&RealLaunch, p).map(|k| (p, k))).collect()
    }
    #[cfg(not(windows))]
    {
        let _ = pids;
        Default::default()
    }
}

/// Restart the app with its door (the person confirmed in the card). Answers its pages for the checklist, or why not and which window
/// can still be lent as a picture.
#[tauri::command(async)]
pub fn potato_lend_web_restart(hwnd: isize) -> Result<Prepared, Failure> {
    gate().map_err(|message| Failure { code: "LEND_OFF", message, hwnd: None })?;
    #[cfg(windows)]
    {
        let win = crate::potato::lend::win::info(hwnd).map_err(|e| Failure { code: "GONE", message: e.to_string(), hwnd: None })?;
        manager().prepare(&RealLaunch, &RealLaunch, &LocalLink, &win)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        Err(Failure { code: "UNSUPPORTED", message: text(LendError::Unsupported), hwnd: None })
    }
}

/// Lend the restarted app on the ticked pages.
#[tauri::command(async)]
pub fn potato_lend_web_start(hwnd: isize, mode: String, page_ids: Vec<String>) -> Result<LentView, String> {
    gate()?;
    let mode = mode_of(&mode)?;
    let holds = std::sync::Arc::new(|id: &str| session::hub().view(id).is_ok_and(|v| matches!(v.phase, session::Phase::You | session::Phase::NeedsYou)));
    let id = manager().start(&web_global(), hwnd, &page_ids, |h| session::hub().lend(h, mode).map(|v| v.id).map_err(text), holds)?;
    session::hub().view(&id).map_err(text)
}

/// The web lends with their pages and what the bot did.
#[tauri::command]
pub fn potato_lend_web_list() -> Vec<WebView> {
    let live: Vec<String> = session::hub().list().into_iter().map(|v| v.id).collect();
    manager().views(&web_global(), &live)
}

/// The person gave up after the restart: the offer to restart the app normally (then `potato_lend_web_restart_now`).
#[tauri::command]
pub fn potato_lend_web_abandon(hwnd: isize) -> Option<RestartOffer> {
    manager().abandon(hwnd)
}

/// "Restart <app> normally": yes (the default button) or later.
#[tauri::command(async)]
pub fn potato_lend_web_restart_now(id: String, restart: bool) -> Result<bool, String> {
    if !restart {
        manager().dismiss(&id);
        return Ok(false);
    }
    #[cfg(windows)]
    {
        manager().restart_now(&RealLaunch, &id)
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Err(text(LendError::Unsupported))
    }
}

#[tauri::command(async)]
pub fn potato_lend_set_mode(id: String, mode: String) -> Result<LentView, String> {
    gate()?;
    session::hub().set_mode(&id, mode_of(&mode)?).map_err(text)
}

#[tauri::command(async)]
pub fn potato_lend_take_over(id: String) -> Result<LentView, String> {
    gate()?;
    session::hub().take_over(&id).map_err(text)
}

#[tauri::command(async)]
pub fn potato_lend_hand_back(id: String) -> Result<LentView, String> {
    gate()?;
    session::hub().hand_back(&id).map_err(text)
}

/// A small PNG (at most 320 px wide) of a window, base64, for the picker.
#[tauri::command(async)]
pub fn potato_lend_thumbnail(hwnd: isize) -> Result<String, String> {
    gate()?;
    #[cfg(windows)]
    {
        use base64::Engine;
        let png = crate::potato::lend::capture::png_scaled(hwnd, 320).map_err(text)?;
        Ok(base64::engine::general_purpose::STANDARD.encode(png))
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        Err(text(LendError::Unsupported))
    }
}

//! What the commands call for a web lend: restart the app with its door (after the person said yes), let the person tick pages, start the
//! lend, and on Stop offer to start the app normally again. The OS, the app door and the hubs are passed in, so this is tested on fakes.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

use super::filter::Page;
use super::launch::{self, node_check, restart_normally, restart_with_port, Detected, Failure, Kind, LaunchOs, Probe};
use super::proxy::{AppLink, Hub, LendWeb};
use crate::potato::lend::{Hwnd, Rect, WinInfo};

/// One page of the app as the checklist shows it. `ok` is false for a page that can reach Node (it can never be ticked).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PageChoice {
    pub id: String,
    pub title: String,
    pub url: String,
    pub ok: bool,
    pub why: Option<String>,
    /// The first page the app lists: the person's main window, ticked by default.
    pub main: bool,
}

/// The app after its restart, waiting for the person to tick pages. `hwnd` is the NEW window to lend.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Prepared {
    pub hwnd: Hwnd,
    pub kind: Kind,
    pub pages: Vec<PageChoice>,
    /// False when the window could not be put back at its old place (the page says so).
    pub placed: bool,
    pub foreground_changed: bool,
}

/// What the person calls the app: the window's title (the exe's product name is often just "Electron").
fn shown_name(win: &WinInfo) -> String {
    if win.title.trim().is_empty() {
        win.app_name.clone()
    } else {
        win.title.clone()
    }
}

struct Pending {
    detected: Detected,
    /// The restarted app's main process and window: what "restart normally" closes (not looked up again by its file name).
    pid: u32,
    hwnd: Hwnd,
    port: u16,
    pages: Vec<PageChoice>,
    app_name: String,
}

struct WebApp {
    detected: Detected,
    pid: u32,
    hwnd: Hwnd,
    app_name: String,
    kind: Kind,
    page_titles: Vec<String>,
}

/// Said after Stop: the app was restarted for the bot, so offer to restart it as it was.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RestartOffer {
    pub id: String,
    pub app_name: String,
}

/// The page's view of one web lend (the session's `LentView` stays as it is).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct WebView {
    pub id: String,
    pub kind: Kind,
    pub pages: Vec<String>,
    /// What the bot did, newest last (never the typed words).
    pub journal: Vec<String>,
}

/// The process-wide manager the commands use.
pub fn manager() -> &'static Manager {
    static M: std::sync::OnceLock<Manager> = std::sync::OnceLock::new();
    M.get_or_init(Manager::default)
}

/// A restart the person was offered: the app as it was restarted for the bot.
struct Offer {
    detected: Detected,
    pid: u32,
    hwnd: Hwnd,
}

#[derive(Default)]
pub struct Manager {
    pending: Mutex<HashMap<Hwnd, Pending>>,
    lends: Mutex<HashMap<String, WebApp>>,
    /// Stopped lends whose app has not been restarted normally yet.
    offers: Mutex<HashMap<String, Offer>>,
}

impl Manager {
    /// `Some(kind)` when this process can be lent as a web app. Reads only.
    pub fn kind_of(&self, probe: &dyn Probe, pid: u32) -> Option<Kind> {
        launch::kind(probe, pid)
    }

    /// The restart. Call it only after the person confirmed. `Err` carries the window to lend as a picture, when there is one.
    pub fn prepare(&self, os: &dyn LaunchOs, probe: &dyn Probe, link: &dyn AppLink, win: &WinInfo) -> Result<Prepared, Failure> {
        let detected = launch::detect(probe, win.pid).ok_or(Failure { code: "NOT_A_WEB_APP", message: "This app cannot be lent as a web app.".into(), hwnd: Some(win.hwnd) })?;
        let orig: Rect = win.rect;
        let r = restart_with_port(os, link, &detected, orig, win.hwnd)?;
        let mut pages: Vec<PageChoice> = Vec::new();
        for (i, p) in r.pages.iter().enumerate() {
            let (ok, why) = match node_check(link, r.port, &p.id) {
                Ok(()) => (true, None),
                Err(e) => (false, Some(e)),
            };
            pages.push(PageChoice { id: p.id.clone(), title: p.title.clone(), url: p.url.clone(), ok, why, main: i == 0 });
        }
        if !pages.iter().any(|p| p.ok) {
            let why = pages.iter().find_map(|p| p.why.clone()).unwrap_or_default();
            // The app stays restarted with its door: the person can still restart it normally (`abandon`).
            self.pending.lock().insert(r.hwnd, Pending { detected, pid: r.pid, hwnd: r.hwnd, port: r.port, pages, app_name: shown_name(win) });
            return Err(Failure { code: "NODE_ACCESS", message: why, hwnd: Some(r.hwnd) });
        }
        let prepared = Prepared { hwnd: r.hwnd, kind: detected.kind, pages: pages.clone(), placed: r.placed, foreground_changed: r.foreground_changed };
        self.pending.lock().insert(r.hwnd, Pending { detected, pid: r.pid, hwnd: r.hwnd, port: r.port, pages, app_name: shown_name(win) });
        Ok(prepared)
    }

    /// The person gave up after the restart (a page that reaches Node, or the checklist closed): offer to restart the app the plain way.
    pub fn abandon(&self, hwnd: Hwnd) -> Option<RestartOffer> {
        let p = self.pending.lock().remove(&hwnd)?;
        let id = format!("restart-{hwnd}");
        self.offers.lock().insert(id.clone(), Offer { detected: p.detected, pid: p.pid, hwnd: p.hwnd });
        Some(RestartOffer { id, app_name: p.app_name })
    }

    /// Start the lend on the ticked pages. `lend` puts the window in the session and answers its id. The restarted app stays as it is on
    /// failure (it still has its door, only now nobody can reach it: the door is on loopback and the bot has no token).
    pub fn start(&self, hub: &Hub, hwnd: Hwnd, page_ids: &[String], lend: impl FnOnce(Hwnd) -> Result<String, String>, person_holds: Arc<dyn Fn(&str) -> bool + Send + Sync>) -> Result<String, String> {
        let pending = self.pending.lock().remove(&hwnd).ok_or("The app was not restarted for lending.")?;
        let picked: Vec<Page> = pending
            .pages
            .iter()
            .filter(|p| p.ok && page_ids.contains(&p.id))
            .map(|p| Page { id: p.id.clone(), title: p.title.clone(), url: p.url.clone() })
            .collect();
        if picked.is_empty() {
            self.pending.lock().insert(hwnd, pending);
            return Err("Tick at least one page.".into());
        }
        // The app may have changed since the checklist: ask the pages about Node again, right before the bot can reach them.
        if let Some(why) = picked.iter().find_map(|p| hub.check_node(pending.port, &p.id).err()) {
            self.pending.lock().insert(hwnd, pending);
            return Err(why);
        }
        let id = lend(hwnd)?;
        let titles = picked.iter().map(|p| p.title.clone()).collect();
        let lend_id = id.clone();
        hub.add_lend(&id, LendWeb { app_port: pending.port, pages: picked, person_holds: Arc::new(move || person_holds(&lend_id)) });
        self.lends.lock().insert(id.clone(), WebApp { kind: pending.detected.kind, pid: pending.pid, hwnd, detected: pending.detected, app_name: pending.app_name, page_titles: titles });
        Ok(id)
    }

    /// The person stopped lending (or the window went): no more bot access, and an offer to restart the app normally.
    pub fn stopped(&self, hub: &Hub, id: &str) -> Option<RestartOffer> {
        hub.stop_lend(id);
        let app = self.lends.lock().remove(id)?;
        self.offers.lock().insert(id.to_string(), Offer { detected: app.detected, pid: app.pid, hwnd: app.hwnd });
        Some(RestartOffer { id: id.to_string(), app_name: app.app_name })
    }

    /// "Restart now": the app as it runs now is closed and started the plain way, at the place it is. False: it is not running. The process
    /// is the one recorded when it was restarted for the bot (so it is found whatever its window is doing); only when that one has gone is
    /// the app looked for by its file.
    pub fn restart_now(&self, os: &dyn LaunchOs, id: &str) -> Result<bool, String> {
        let Some(offer) = self.offers.lock().remove(id) else { return Ok(false) };
        if os.alive(offer.pid) {
            let rect = os.rect(offer.hwnd);
            return restart_normally(os, &offer.detected, offer.pid, rect);
        }
        let Some((hwnd, pid)) = os.find_window(&offer.detected.exe) else { return Ok(false) };
        restart_normally(os, &offer.detected, pid, os.rect(hwnd))
    }

    /// "Later": the offer is dropped.
    pub fn dismiss(&self, id: &str) {
        self.offers.lock().remove(id);
    }

    /// Stops any web lend whose session entry is gone (the app closed, or all lends were released) and returns the live ones.
    pub fn views(&self, hub: &Hub, live_ids: &[String]) -> Vec<WebView> {
        let gone: Vec<String> = self.lends.lock().keys().filter(|id| !live_ids.contains(id)).cloned().collect();
        for id in gone {
            self.stopped(hub, &id);
        }
        self.lends.lock().iter().map(|(id, a)| WebView { id: id.clone(), kind: a.kind, pages: a.page_titles.clone(), journal: hub.journal(id) }).collect()
    }
}

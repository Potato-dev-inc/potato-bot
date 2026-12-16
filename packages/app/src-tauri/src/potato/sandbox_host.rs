//! The app's one sandbox: builds the real `WslSandbox` (or, on a computer that cannot have one, a stand-in that says so),
//! wraps it in the `Manager` the settings page talks to, keeps the idle-stop setting, and ticks the idle stop.
//!
//! - `apply_settings(public)` is called with the public settings whenever they change (from `live::apply_settings`):
//!   the Labs switch `potato_sandbox_enabled` (and Potato Bot itself) must both be on. On: the manager is built (on its own
//!   thread) and a sandbox the app lost track of is stopped. Off: a running sandbox is stopped.
//! - ONE sandbox, ONE lease. This file owns the app's sandbox and is the only place that hands it to the rest of the app
//!   (`sync`, run after the manager is built and after every install, start, stop, reset and remove): the screen hub gets it as
//!   its source (`ScreenHub::set_source`, the Computer panel and the screen links) and the brain's tools get it as a `Port`
//!   (`live::install_sandbox`) holding the hub's OWN lease table, so the panel, the dispatcher and this host see one lease.
//!   Labs off: both are given `None`. Labs on: the panel always has the sandbox (it says "not running" at call time); the brain's tools get a
//!   `Port` only while one is set up, and an unreadable status keeps what was wired.
//! - `manager()` is what the commands use; it answers `POTATO_SANDBOX_OFF` while the switch is off.
//! - `stop_on_exit()`: the sandbox leaves with the app, like the brains.
//!
//! The idle-stop minutes are kept in `<app data>/potato/sandbox-settings.json` (the app's own file, not the settings file a
//! phone can patch). Nothing here names a sandbox by its Linux name: `SandboxName::main()` is the one door.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;

use super::sandbox::control::Action;
use super::sandbox::screen::{self, ScreenHub, ScreenSource};
use super::sandbox::install::{GuestFiles, InstallError, InstallOptions, InstallRecords, Layout, Progress, SavedInstall};
use super::sandbox::lifecycle::{Lifecycle, DEFAULT_IDLE_MINUTES, PANACEA_VIEW_PORT};
use super::sandbox::manager::{Events, InstallView, Manager};
use super::sandbox::switch::{ActiveStore, Switch};
use super::sandbox::wsl::{SandboxName, Wsl};
use super::sandbox::{Observation, SandboxError, SbxResult, ScreenTarget, State, Status, WslSandbox};
use super::sandbox::Sandbox;
use super::sandbox_calls::Port;
use super::window_guard::Msrdc;
use super::store;

/// The Labs switch of the sandbox (it needs Potato Bot's too).
pub const LABS_KEY: &str = "potato_sandbox_enabled";
/// The Labs switch that offers the Panacea computer in "Add OS" (it needs the sandbox's).
pub const PANACEA_LABS_KEY: &str = "potato_panacea_enabled";
/// `{ install: InstallView }` while a set up runs and when it ends.
pub const INSTALL_EVENT: &str = "potato://sandbox-install";
/// Something about the sandbox changed: read its status again.
pub const CHANGED_EVENT: &str = "potato://sandbox-changed";

static MANAGER: OnceLock<Arc<Manager>> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static PANACEA_ON: AtomicBool = AtomicBool::new(false);
static SWITCH: OnceLock<Arc<Switch>> = OnceLock::new();
static BUILDING: AtomicBool = AtomicBool::new(false);

/// Called once at startup, with the app handle the events go out through.
pub fn set_app(app: AppHandle) {
    let _ = APP.set(app);
}

/// Both switches are on in a settings value.
pub fn labs_on(public: &Value) -> bool {
    let flag = |key: &str| public.get(key).and_then(Value::as_bool).unwrap_or(false);
    flag(super::live::LABS_KEY) && flag(LABS_KEY)
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Whether "Add OS" may add the Panacea computer (the Labs switch, read from the last settings).
pub fn panacea_enabled() -> bool {
    PANACEA_ON.load(Ordering::SeqCst)
}

/// Called with the public settings whenever they change (and once at startup, from the saved file).
pub fn apply_settings(public: &Value) {
    let on = labs_on(public);
    ENABLED.store(on, Ordering::SeqCst);
    let panacea = public.get(PANACEA_LABS_KEY).and_then(Value::as_bool).unwrap_or(false);
    let was_on = PANACEA_ON.swap(panacea, Ordering::SeqCst);
    if was_on && !panacea {
        // The Panacea switch went off while Panacea may be the computer in use: the Ubuntu computer takes over.
        if let Some(switch) = SWITCH.get().cloned() {
            let _ = std::thread::Builder::new().name("potato-panacea-off".into()).spawn(move || {
                let _ = switch.fall_back_to_main();
                sync();
            });
        }
    }
    if on {
        if MANAGER.get().is_none() && !BUILDING.swap(true, Ordering::SeqCst) {
            // Building asks Windows what is installed, which takes a moment: not on the thread that saved the settings.
            let _ = std::thread::Builder::new().name("potato-sandbox-init".into()).spawn(|| {
                let _ = manager_unchecked();
                BUILDING.store(false, Ordering::SeqCst);
            });
        } else if MANAGER.get().is_some() {
            // Turned back on: a sandbox that is set up is offered again (asking Windows takes a moment).
            let _ = std::thread::Builder::new().name("potato-sandbox-sync".into()).spawn(sync);
        }
    } else {
        // Nothing is offered or shown from this moment (no wait for the stop below).
        sync();
        if let Some(manager) = MANAGER.get().cloned() {
            let _ = std::thread::Builder::new().name("potato-sandbox-off".into()).spawn(move || {
                // A set up that is still running is asked to stop; the stop of a busy sandbox is refused, so it is tried after.
                let _ = manager.cancel_install();
                let _ = manager.stop();
            });
        }
    }
}

// ---- one sandbox, one lease -------------------------------------------------------------------------

/// The hub's source: the host's sandbox, seen as a screen.
struct Source(Arc<dyn Sandbox>);

impl ScreenSource for Source {
    fn name(&self) -> String {
        self.0.status().map(|s| s.name).unwrap_or_default()
    }

    fn target(&self) -> SbxResult<ScreenTarget> {
        self.0.screen_target()
    }
}

/// Gives `sandbox` (or nothing) to the screen `hub` and returns the `Port` the brain's tools use: the same sandbox and the
/// hub's own lease table. This is the only place a `Port` is made.
pub fn wire_into(hub: &ScreenHub, sandbox: Option<&Arc<dyn Sandbox>>) -> Option<Port> {
    hub.set_source(sandbox.map(|s| Arc::new(Source(s.clone())) as Arc<dyn ScreenSource>));
    sandbox.map(|s| Port { sandbox: s.clone(), lease: hub.lease().clone() })
}

static SYNC: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// What the status says about the sandbox now: `Some(true)` set up, `Some(false)` not set up (or not finished), `None` the
/// status could not be read (a restart or a switch is going on): the answer is unknown, not "not installed".
fn set_up(sandbox: &Arc<dyn Sandbox>) -> Option<bool> {
    match sandbox.status() {
        // A set up that did not finish is not a sandbox the bot can use (the settings page offers Continue / Start over).
        Ok(status) => Some(!matches!(status.state, State::NotInstalled | State::Incomplete)),
        Err(_) => None,
    }
}

#[cfg(test)]
/// The sandbox the rest of the app may use: the Labs switches are on (`on`) and one is set up.
pub fn usable_of(on: bool, manager: Option<&Arc<Manager>>) -> Option<Arc<dyn Sandbox>> {
    if !on {
        return None;
    }
    let sandbox = manager?.sandbox().clone();
    set_up(&sandbox).unwrap_or(false).then_some(sandbox)
}

#[cfg(test)]
/// What `sync` does, with its inputs and its screen hub passed in: gives the hub the sandbox (or nothing) and returns the
/// port for the brain's tools (or nothing).
pub fn sync_into(on: bool, manager: Option<&Arc<Manager>>, hub: &ScreenHub) -> Option<Port> {
    sync_keeping(on, manager, hub, None).0
}

/// `sync_into` that also knows the port it gave last time. Returns the port and whether the status was unreadable.
/// - The screen hub gets the sandbox whenever Labs is on and the manager exists, whatever the status says: its target()
///   already answers "not installed / not running" at the moment of each call, so no snapshot can leave it empty for good.
/// - The brain's port follows the status, but an unreadable status keeps the previous wiring instead of unwiring.
pub fn sync_keeping(on: bool, manager: Option<&Arc<Manager>>, hub: &ScreenHub, previous: Option<&Port>) -> (Option<Port>, bool) {
    let sandbox = match (on, manager) {
        (true, Some(m)) => Some(m.sandbox().clone()),
        _ => None,
    };
    let verdict = sandbox.as_ref().and_then(set_up);
    let port = wire_into(hub, sandbox.as_ref());
    let port = match verdict {
        Some(true) => port,
        None if sandbox.is_some() => previous.cloned(),
        _ => None,
    };
    (port, on && verdict.is_none() && sandbox.is_some())
}

static LAST_PORT: parking_lot::Mutex<Option<Port>> = parking_lot::Mutex::new(None);

/// Wires the app to the sandbox as it is now (see the top of this file). Safe to call from any thread, any time.
pub fn sync() {
    sync_with_retries(3);
}

fn sync_with_retries(left: u32) {
    let unreadable = {
        // One at a time, so a slow caller with an old answer cannot overwrite a newer one.
        let _one = SYNC.lock();
        let mut last = LAST_PORT.lock();
        let (port, unreadable) = sync_keeping(enabled(), MANAGER.get(), screen::hub(), last.as_ref());
        *last = port.clone();
        super::live::install_sandbox(port);
        unreadable
    };
    // The status could not be read (mid-restart): look again shortly, so the brain's port never waits for the next change.
    if unreadable && left > 0 {
        let _ = std::thread::Builder::new().name("potato-sandbox-resync".into()).spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            sync_with_retries(left - 1);
        });
    }
}

/// The manager, or the plain reason it may not be used now.
pub fn manager() -> Result<Arc<Manager>, String> {
    if !enabled() {
        return Err("POTATO_SANDBOX_OFF: Turn on the sandbox in Settings > General > Labs first.".to_string());
    }
    Ok(manager_unchecked())
}

fn manager_unchecked() -> Arc<Manager> {
    let mut built = false;
    let manager = MANAGER
        .get_or_init(|| {
            built = true;
            build()
        })
        .clone();
    if built {
        // Just built (maybe long after the switch was turned on): wire it in if a sandbox is already set up.
        sync();
    }
    manager
}

/// The sandbox when the switch is on and the manager already exists. Never builds it (Lend an App's mirror asks this often).
pub fn existing_sandbox() -> Option<Arc<dyn Sandbox>> {
    if !enabled() {
        return None;
    }
    MANAGER.get().map(|m| m.sandbox().clone())
}

/// "Stop everything": Fish's computer goes to sleep now if it was up. Returns whether it was up and is now asleep.
pub fn sleep() -> bool {
    match MANAGER.get() {
        Some(manager) => {
            let state = manager.status().ok().map(|view| view.state);
            sleep_if_up(state, || manager.stop().is_ok())
        }
        None => false,
    }
}

/// Stops the computer only when it was running or starting. Returns whether it was up (only then is it "asleep").
pub fn sleep_if_up(state: Option<&str>, stop: impl FnOnce() -> bool) -> bool {
    match state {
        Some("running") | Some("starting") => stop(),
        _ => false,
    }
}

/// The sandbox leaves with the app.
pub fn stop_on_exit() {
    if let Some(manager) = MANAGER.get() {
        // A set up that is still running is NOT cancelled (that would take the half-made sandbox away): it ends with the app, its
        // record stays "not finished", and the next start of the app shows "Setup didn't finish" with Continue / Start over.
        // A stop of a sandbox that is busy installing is refused, so this does not wait for it.
        let _ = manager.stop();
    }
}

fn data_root() -> PathBuf {
    super::live::root()
}

// ---- the idle-stop setting ------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
struct SandboxSettings {
    v: u32,
    idle_minutes: u32,
    /// `None`: the defaults for this PC (half the CPU, a quarter of the memory).
    limits: Option<super::sandbox::limits::Limits>,
    /// The Panacea computer is the one in use (see `sandbox::switch`). Off: the Ubuntu computer.
    panacea_active: bool,
}

impl Default for SandboxSettings {
    fn default() -> Self {
        Self { v: 1, idle_minutes: DEFAULT_IDLE_MINUTES, limits: None, panacea_active: false }
    }
}

/// Keeps which computer is in use in the sandbox settings file.
struct SettingsActive;

impl ActiveStore for SettingsActive {
    fn panacea_active(&self) -> bool {
        read_settings().panacea_active
    }

    fn panacea_allowed(&self) -> bool {
        panacea_enabled()
    }

    fn set_panacea_active(&self, on: bool) {
        let mut settings = read_settings();
        settings.panacea_active = on;
        let _ = store::write_json(&settings_path(), &settings, "sandbox-settings.json");
    }
}

fn settings_path() -> PathBuf {
    data_root().join("sandbox-settings.json")
}

fn load_idle_minutes() -> u32 {
    match store::read_json::<SandboxSettings>(&settings_path(), "sandbox-settings.json") {
        Ok(Some(settings)) => settings.idle_minutes,
        _ => DEFAULT_IDLE_MINUTES,
    }
}

/// Saves the idle-stop minutes (already clamped by the sandbox) for the next run of the app.
pub fn save_idle_minutes(minutes: u32) {
    let mut settings = read_settings();
    settings.idle_minutes = minutes;
    let _ = store::write_json(&settings_path(), &settings, "sandbox-settings.json");
}

fn read_settings() -> SandboxSettings {
    match store::read_json::<SandboxSettings>(&settings_path(), "sandbox-settings.json") {
        Ok(Some(settings)) => settings,
        _ => SandboxSettings::default(),
    }
}

/// The limits the person chose, or the defaults for this PC, kept inside what the PC can give.
pub fn load_limits() -> super::sandbox::limits::Limits {
    let pc = super::sandbox::limits::pc_memory_mb();
    super::sandbox::limits::clamp(read_settings().limits.unwrap_or_else(|| super::sandbox::limits::default_limits(pc)), pc)
}

pub fn save_limits(limits: super::sandbox::limits::Limits) {
    let mut settings = read_settings();
    settings.limits = Some(limits);
    let _ = store::write_json(&settings_path(), &settings, "sandbox-settings.json");
}

pub fn saved_limits() -> Option<super::sandbox::limits::Limits> {
    read_settings().limits
}

// ---- the record of a set up ------------------------------------------------------------------------

/// Keeps the record of the set up (finished or not, and the answers it started with) in `<app data>/potato/sandbox-install-<name>.json`.
/// The sandbox folder writes no file on Windows, so the host does it.
struct FileRecords;

impl FileRecords {
    fn path(name: &SandboxName) -> PathBuf {
        data_root().join(format!("sandbox-install-{}.json", name.as_str()))
    }
}

impl InstallRecords for FileRecords {
    fn load(&self, name: &SandboxName) -> Option<SavedInstall> {
        let value = store::read_json::<Value>(&Self::path(name), "sandbox-install.json").ok()??;
        SavedInstall::from_json(name, &value)
    }

    fn save(&self, name: &SandboxName, saved: &SavedInstall) {
        let _ = store::write_json(&Self::path(name), &saved.to_json(), "sandbox-install.json");
    }

    fn clear(&self, name: &SandboxName) {
        let _ = std::fs::remove_file(Self::path(name));
    }
}

// ---- building it ----------------------------------------------------------------------------------

struct LiveEvents;

impl Events for LiveEvents {
    fn install_progress(&self, view: &InstallView) {
        #[cfg(not(test))]
        if let Some(app) = APP.get() {
            use tauri::Emitter;
            let _ = app.emit(INSTALL_EVENT, serde_json::json!({ "install": view }));
        }
        #[cfg(test)]
        let _ = view;
    }

    fn changed(&self) {
        // An install ended, or the sandbox was removed, reset, started or stopped: the app's wiring follows.
        sync();
        #[cfg(not(test))]
        if let Some(app) = APP.get() {
            use tauri::Emitter;
            let _ = app.emit(CHANGED_EVENT, serde_json::json!({}));
        }
    }
}

/// Where the guest files and recipes are: the installed resources; a debug build also tries the staged copy and the
/// source tree. A release build never looks in the source tree, so it cannot pass by accident on a dev PC.
/// The app handle is waited for (a few seconds at most) so a manager built at startup never freezes a wrong root.
pub fn guest_root() -> Option<PathBuf> {
    #[cfg(not(test))]
    {
        let mut waited = 0;
        while APP.get().is_none() && waited < 100 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            waited += 1;
        }
        if let Some(dir) = APP.get().and_then(|app| super::resource_dirs::installed(app, "potato-sandbox", "recipes")) {
            return Some(dir);
        }
    }
    dev_guest_root()
}

#[cfg(not(debug_assertions))]
fn dev_guest_root() -> Option<PathBuf> {
    None
}

#[cfg(debug_assertions)]
fn dev_guest_root() -> Option<PathBuf> {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    [manifest.join("resources").join("potato-sandbox"), manifest.join("..").join("..").join("potato-sandbox")]
        .into_iter()
        .find(|dir| dir.join("recipes").is_dir())
}

fn build() -> Arc<Manager> {
    let name = SandboxName::main();
    let layout = Layout::new(&data_root());
    let root = guest_root();
    write_diag(root.as_deref());
    let sandbox: Arc<dyn Sandbox> = match Wsl::live() {
        _ if fake_requested() => fake(),
        Ok(wsl) => {
            // After every start the guard looks for a visible remote-desktop window; if there is one the start fails.
            let files = GuestFiles::new(root.as_deref().unwrap_or_else(|| std::path::Path::new("")));
            // Two computers, one at a time (`sandbox::switch`): the Ubuntu one, and Panacea with its second, view-only websocket.
            let make = |distro: SandboxName, view_only: Option<u16>| -> Arc<dyn Sandbox> {
                let mut lifecycle = Lifecycle::new(wsl.clone(), distro.clone())
                    .with_guest_files(files.clone())
                    .with_window_check(Arc::new(Msrdc::live()));
                if let Some(port) = view_only {
                    lifecycle = lifecycle.with_view_only_port(port);
                }
                let lifecycle = Arc::new(lifecycle);
                lifecycle.set_idle_minutes(load_idle_minutes());
                lifecycle.set_limits(load_limits());
                Arc::new(WslSandbox::new(wsl.clone(), distro, layout.clone(), files.clone(), lifecycle).with_records(Arc::new(FileRecords)))
            };
            let switch = Arc::new(Switch::new(make(name.clone(), None), make(SandboxName::panacea(), Some(PANACEA_VIEW_PORT)), Arc::new(SettingsActive)));
            // A computer left running by an earlier run of the app (a crash, a forced quit) has lost its passwords: stop both.
            let _ = switch.stop_all();
            let _ = SWITCH.set(switch.clone());
            switch
        }
        Err(_) => Arc::new(NoLinux),
    };
    let _ = sandbox.stop();
    let manager = Manager::new(sandbox, name, Some(layout), root.map(|r| r.join("recipes")), Arc::new(LiveEvents));
    // The bots' settings (their tool-server lists) live under the Potato folder; a start sends the list from there.
    manager.set_mcp_root(super::live::root());
    let ticker = manager.clone();
    let _ = std::thread::Builder::new().name("potato-sandbox-idle".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        if super::no_sleep::is_awake() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
            ticker.sandbox().job_holds(now.saturating_add(super::no_sleep::SANDBOX_HOLD_MS));
        }
        ticker.idle_tick();
    });
    manager
}

/// An end-to-end build with a stand-in brain also gets a stand-in sandbox (no Linux needed).
#[cfg(feature = "dev-fake-tui")]
fn fake_requested() -> bool {
    super::sidecar::fake_brain_active()
}

#[cfg(not(feature = "dev-fake-tui"))]
fn fake_requested() -> bool {
    false
}

#[cfg(feature = "dev-fake-tui")]
fn fake() -> Arc<dyn Sandbox> {
    Arc::new(super::sandbox::FakeSandbox::not_installed())
}

#[cfg(not(feature = "dev-fake-tui"))]
fn fake() -> Arc<dyn Sandbox> {
    Arc::new(NoLinux)
}

/// The stand-in on a computer with no `wsl.exe` (another system, or Windows without the feature): it says what is missing
/// and does nothing else.
pub struct NoLinux;

fn needs_linux<T>() -> SbxResult<T> {
    Err(InstallError::NeedsWindowsFeature.into())
}

impl Sandbox for NoLinux {
    fn status(&self) -> SbxResult<Status> {
        Ok(Status {
            state: State::NotInstalled,
            reason: Some(InstallError::NeedsWindowsFeature.message()),
            name: SandboxName::main().to_string(),
            idle_minutes: DEFAULT_IDLE_MINUTES,
        })
    }
    fn install(&self, _options: &InstallOptions, _progress: &mut dyn FnMut(Progress)) -> SbxResult<()> {
        needs_linux()
    }
    fn start(&self) -> SbxResult<()> {
        needs_linux()
    }
    fn stop(&self) -> SbxResult<()> {
        Ok(())
    }
    fn snapshot(&self, _snapshot: &str) -> SbxResult<()> {
        needs_linux()
    }
    fn reset(&self, _snapshot: &str) -> SbxResult<()> {
        needs_linux()
    }
    fn remove(&self) -> SbxResult<()> {
        Ok(())
    }
    fn observe(&self) -> SbxResult<Observation> {
        needs_linux()
    }
    fn act(&self, _actions: &[Action]) -> SbxResult<Observation> {
        needs_linux()
    }
    fn browser(&self, _args: &[String]) -> SbxResult<String> {
        needs_linux()
    }
    fn screen_target(&self) -> SbxResult<ScreenTarget> {
        Err(SandboxError::new("SANDBOX_NOT_INSTALLED", "The sandbox is not set up yet."))
    }
    fn linux_feature(&self) -> bool {
        false
    }
}

/// Called at start-up (no Windows call, no manager): the same report, for a run that keeps the sandbox off.
pub fn startup_diag() {
    if std::env::var_os("PM_SBX_DIAG_FILE").is_some_and(|f| !f.is_empty()) {
        write_diag(guest_root().as_deref());
    }
}

/// With `PM_SBX_DIAG_FILE=<file>` set, writes where the shipped files were found and whether they load: the proof a
/// release build (not a dev tree) reads its own install folder. Off unless the variable is set; changes nothing else.
fn write_diag(root: Option<&std::path::Path>) {
    let Some(file) = std::env::var_os("PM_SBX_DIAG_FILE").filter(|f| !f.is_empty()) else { return };
    let menu = root.map(|r| super::sandbox::manager::menu(&r.join("recipes")).map(|m| m.len()).map_err(|e| e.code.to_string()));
    let files = root.map(|r| {
        let g = GuestFiles::new(r);
        (g.check().is_ok(), g.tar_stream().map(|t| t.len()).unwrap_or(0))
    });
    #[cfg(not(test))]
    let brain = APP.get().and_then(|app| super::resource_dirs::installed(app, "potato-brain", "brain.mjs"));
    #[cfg(test)]
    let brain: Option<PathBuf> = None;
    let packs: Vec<String> = brain
        .as_ref()
        .and_then(|b| std::fs::read_dir(b.join("persona").join("packs")).ok())
        .map(|d| d.flatten().filter(|e| e.path().join("core.md").is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    let report = serde_json::json!({
        "guest_root": root.map(|r| r.display().to_string()),
        "recipes_in_menu": menu.as_ref().and_then(|m| m.as_ref().ok()),
        "menu_error": menu.as_ref().and_then(|m| m.as_ref().err()),
        "required_files_ok": files.map(|f| f.0),
        "guest_tar_bytes": files.map(|f| f.1),
        "exe": std::env::current_exe().ok().map(|e| e.display().to_string()),
        "brain_dir": brain.map(|b| b.display().to_string()),
        "persona_packs": packs,
    });
    let mut report = report;
    if let (Some(all), Some(extra)) = (report.as_object_mut(), super::sidecar::diag().as_object()) {
        for (k, v) in extra {
            all.insert(k.clone(), v.clone());
        }
    }
    let _ = std::fs::write(file, report.to_string());
}

//! Two bot computers, one at a time: `pm-sbx-main` (the Ubuntu desktops, Mint among them) and `pm-sbx-panacea` (Arch).
//!
//! `Switch` is a `Sandbox` that forwards every call to the ACTIVE computer, so every caller (the screen hub, the lease, computer mode,
//! the MCP tools) keeps one sandbox and does not know there are two. Only the steps that must know are here:
//! - installing or switching to the other computer stops the one that runs first (the two distros share one WSL network namespace,
//!   so they share ports 6080 and 47801, and the person's PC does not carry two desktops), then starts the other if one was running;
//! - the bot's screenshot, mouse and keyboard work on Panacea like on Mint (its control service speaks Wayland (labwc), see `control::Backend`);
//!   the page browser (and so the sign-in card's fill) also works there: it talks to Chrome's debug port on 127.0.0.1, not to a display.
//!   Lend an App is an X11 tool and stays refused there;
//! - computer mode's screen speed is a no-op on Panacea (wayvnc has no such knob; it always runs at 60 frames a second at most).
//! The active computer is remembered through `ActiveStore` (the host keeps it in `sandbox-settings.json`).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::control::Action;
use super::install::{Desktop, InstallOptions, Progress};
use super::{FileRange, FileSlice, Observation, PageFetch, PageHop, SandboxError, SbxResult, ScreenTarget, ShellOutput, State, Status};
use super::{files_script, limits, Sandbox};

/// The word of the Panacea computer in the OS list.
pub const PANACEA_WORD: &str = "panacea";

/// Where the choice of the active computer is kept.
pub trait ActiveStore: Send + Sync {
    /// True when the Panacea computer is the one in use.
    fn panacea_active(&self) -> bool;
    fn set_panacea_active(&self, on: bool);
    /// The Labs switch for Panacea is on. Off: the Ubuntu computer is the only one in use, whatever was saved.
    fn panacea_allowed(&self) -> bool;
}

pub struct Switch {
    main: Arc<dyn Sandbox>,
    panacea: Arc<dyn Sandbox>,
    on_panacea: AtomicBool,
    store: Arc<dyn ActiveStore>,
    /// True while a switch, or the download and import of Panacea, runs: nothing may start a computer then.
    busy: AtomicBool,
    /// Counts the switches. It is added to the screen generation, so a link made for one computer is dead on the other.
    epoch: AtomicU64,
}

/// Held while the computers are being changed; dropping it lets the rest of the app start a computer again.
pub(super) struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn changing() -> SandboxError {
    SandboxError::new("SANDBOX_CHANGING", "The bot's computer is being changed. Try again when that is done.")
}

fn not_for_the_bot() -> SandboxError {
    SandboxError::new(
        "SANDBOX_PANACEA_BOT_UNSUPPORTED",
        "Lend an App does not work on Panacea yet. Switch to Mint in Settings for it; the bot's screen, mouse, keyboard and page browser work on Panacea.",
    )
}

/// No Ubuntu computer at all (a Panacea-only sandbox, or nothing set up).
fn main_absent(main: &Arc<dyn Sandbox>) -> bool {
    main.status().map(|s| s.state == State::NotInstalled).unwrap_or(false)
}

fn is_up(state: State) -> bool {
    matches!(state, State::Running | State::Starting)
}

impl Switch {
    pub fn new(main: Arc<dyn Sandbox>, panacea: Arc<dyn Sandbox>, store: Arc<dyn ActiveStore>) -> Self {
        // A saved choice of Panacea only counts while the Labs switch is on and Panacea is set up and finished.
        let wanted = store.panacea_active();
        let on = wanted
            && (store.panacea_allowed() || main_absent(&main))
            && panacea.status().map(|s| !matches!(s.state, State::NotInstalled | State::Incomplete)).unwrap_or(false);
        if wanted && !on {
            store.set_panacea_active(false);
        }
        Self { main, panacea, on_panacea: AtomicBool::new(on), store, busy: AtomicBool::new(false), epoch: AtomicU64::new(0) }
    }

    /// Takes the "changing" flag, or says someone else holds it.
    pub(super) fn begin(&self) -> SbxResult<Busy<'_>> {
        self.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).map_err(|_| changing())?;
        Ok(Busy(&self.busy))
    }

    fn idle(&self) -> SbxResult<()> {
        if self.busy.load(Ordering::SeqCst) {
            return Err(changing());
        }
        Ok(())
    }

    /// The Labs switch went off: a Panacea in use gives way to the Ubuntu computer (started again if something was up).
    pub fn fall_back_to_main(&self) -> SbxResult<()> {
        // Panacea as the only computer stays in use with the Labs switch off: there is no other computer to fall back to.
        if !self.on_panacea() || self.main_absent() {
            return Ok(());
        }
        let _busy = self.begin()?;
        if self.make_active(false)? {
            self.main.start()?;
        }
        Ok(())
    }

    fn main_absent(&self) -> bool {
        main_absent(&self.main)
    }

    /// Panacea may be used: the Labs switch is on, or it is the only computer there is.
    fn panacea_ok(&self) -> bool {
        self.store.panacea_allowed() || self.main_absent()
    }

    pub fn on_panacea(&self) -> bool {
        self.on_panacea.load(Ordering::SeqCst)
    }

    fn cur(&self) -> &Arc<dyn Sandbox> {
        if self.on_panacea() {
            &self.panacea
        } else {
            &self.main
        }
    }

    /// Stops both computers (the app does this at start-up: a computer left running by an earlier run has lost its passwords).
    pub fn stop_all(&self) -> SbxResult<()> {
        let first = self.main.stop();
        let second = self.panacea.stop();
        first.and(second)
    }

    /// Makes `to_panacea` the active computer: the running one is stopped first. Returns whether a computer was running (and so
    /// whether the new one should be started). Nothing changes when it already is the active one.
    fn make_active(&self, to_panacea: bool) -> SbxResult<bool> {
        if self.on_panacea() == to_panacea {
            return Ok(false);
        }
        let was_up = self.cur().status().map(|s| is_up(s.state)).unwrap_or(false);
        self.cur().stop()?;
        self.on_panacea.store(to_panacea, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.store.set_panacea_active(to_panacea);
        Ok(was_up)
    }

    /// Panacea is there AND its set up finished. A set up that was cut off or failed has a record but is not usable: it can be
    /// tried again from the OS list.
    fn panacea_installed(&self) -> bool {
        !self.panacea.installed_desktops().is_empty() && self.panacea.resume_options().is_none()
    }
}

impl Switch {
    /// Installs Panacea as a new computer and makes it the active one. The caller holds the busy flag.
    fn install_panacea(&self, progress: &mut dyn FnMut(Progress)) -> SbxResult<()> {
        if !self.store.panacea_allowed() {
            return Err(SandboxError::new("POTATO_PANACEA_OFF", "Turn on Panacea in Settings > General > Labs first."));
        }
        if self.panacea_installed() {
            return Err(SandboxError::new("SANDBOX_OS_INSTALLED", "That OS is already installed in the sandbox."));
        }
        // One computer runs at a time, and the new one's first start (its set up checks it starts safely) needs the ports.
        let main_up = self.main.status().map(|s| is_up(s.state)).unwrap_or(false);
        if main_up {
            self.main.stop()?;
        }
        let mut options = InstallOptions::new(Desktop::Panacea.distro(), Desktop::Panacea);
        // A cut-off or failed earlier try left the distro and an unfinished record: carry on from there.
        options.resume = self.panacea.status().map(|s| s.state == State::Incomplete).unwrap_or(false);
        if let Err(error) = self.panacea.install(&options, progress) {
            if main_up {
                let _ = self.main.start();
            }
            return Err(error);
        }
        self.on_panacea.store(true, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.store.set_panacea_active(true);
        // The set up leaves the new computer running. It stays up only if the person's computer was up when they asked.
        if !main_up {
            let _ = self.panacea.stop();
        }
        Ok(())
    }

    /// "Add OS" for an Ubuntu desktop when Panacea is the only computer: a first Ubuntu set up beside it, then it is the one in use.
    fn install_main_beside_panacea(&self, word: &str, progress: &mut dyn FnMut(Progress)) -> SbxResult<()> {
        let desktop = Desktop::parse(word)
            .filter(|d| *d != Desktop::Panacea)
            .ok_or_else(|| SandboxError::new("SANDBOX_BAD_OPTIONS", "Pick an OS this version offers."))?;
        let was_up = self.panacea.status().map(|s| is_up(s.state)).unwrap_or(false);
        if was_up {
            self.panacea.stop()?;
        }
        let mut options = InstallOptions::new(desktop.distro(), desktop);
        options.addons.push("daily".to_string());
        if let Err(error) = self.main.install(&options, progress) {
            if was_up {
                let _ = self.panacea.start();
            }
            return Err(error);
        }
        self.on_panacea.store(false, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.store.set_panacea_active(false);
        // The set up leaves the new computer running; it stays up only if the person's computer was up when they asked.
        if was_up {
            let _ = self.main.start();
        } else {
            let _ = self.main.stop();
        }
        Ok(())
    }
}

/// `fn name(&self, args) -> ret` that forwards to the active computer.
macro_rules! forward {
    ($($(#[$m:meta])* fn $name:ident(&self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        $($(#[$m])* fn $name(&self $(, $arg: $ty)*) -> $ret { self.cur().$name($($arg),*) })*
    };
}

impl Sandbox for Switch {
    forward! {
        fn status(&self) -> SbxResult<Status>;
        fn stop(&self) -> SbxResult<()>;
        fn snapshot(&self, snapshot: &str) -> SbxResult<()>;
        fn reset(&self, snapshot: &str) -> SbxResult<()>;
        fn mcp_tools(&self) -> SbxResult<Value>;
        fn mcp_call(&self, server: &str, tool: &str, arguments: &Value) -> SbxResult<Value>;
        fn mcp_config(&self, servers: &Value) -> SbxResult<()>;
        fn root_shell(&self, command: &str, timeout: Duration) -> SbxResult<ShellOutput>;
        fn secret_config(&self, servers: &Value) -> SbxResult<()>;
        fn relay_ensure(&self, forward: Arc<dyn super::relay_pipe::Forward>) -> SbxResult<()>;
        fn cdp_open(&self) -> SbxResult<Box<dyn super::wsl::Pipe>>;
        fn agent_run(&self, script: &str, timeout: Duration, cancel: &Arc<AtomicBool>) -> SbxResult<ShellOutput>;
        fn agent_home_remove(&self, image: &str) -> SbxResult<()>;
        fn read_file(&self, path: &str, max: usize) -> SbxResult<Vec<u8>>;
        fn read_file_range(&self, path: &str, range: FileRange, max: usize) -> SbxResult<FileSlice>;
        fn fetch_file(&self, path: &str, max: usize) -> SbxResult<Vec<u8>>;
        fn fetch_page(&self, url: &str, max: usize) -> SbxResult<PageFetch>;
        fn fetch_page_hop(&self, url: &str, max: usize) -> SbxResult<PageHop>;
        fn write_file(&self, path: &str, bytes: &[u8], append: bool) -> SbxResult<()>;
        fn files_run(&self, args: &[String], stdin: Option<Vec<u8>>) -> SbxResult<files_script::FilesOutput>;
        fn person_holds(&self, until_ms: i64) -> ();
        fn job_holds(&self, until_ms: i64) -> ();
        fn limits_status(&self) -> Option<limits::GuestStatus>;
        fn idle_tick(&self) -> ();
        fn linux_feature(&self) -> bool;
        fn restart_pending(&self) -> bool;
        fn restart_text(&self) -> &'static str;
    }

    fn start(&self) -> SbxResult<()> {
        self.idle()?;
        self.cur().start()
    }

    fn end_commands(&self, owner: &str) {
        // Both: the computer may have been switched since the command began.
        self.main.end_commands(owner);
        self.panacea.end_commands(owner);
    }

    fn shell(&self, command: &str, cwd: Option<&str>, timeout: Duration) -> SbxResult<ShellOutput> {
        self.idle()?;
        self.cur().shell(command, cwd, timeout)
    }

    fn task_call(&self, op: &str, body: &Value) -> SbxResult<Value> {
        self.idle()?;
        self.cur().task_call(op, body)
    }

    fn copy_in(&self, src: &std::path::Path, name: &str, size: u64, on_sent: &mut dyn FnMut(u64)) -> SbxResult<String> {
        self.idle()?;
        self.cur().copy_in(src, name, size, on_sent)
    }

    fn screen_target(&self) -> SbxResult<ScreenTarget> {
        let mut target = self.cur().screen_target()?;
        // One generation counter for both computers: a link made for the other one can never match.
        target.generation = target.generation.wrapping_add(self.epoch.load(Ordering::SeqCst) << 32);
        Ok(target)
    }

    /// A Panacea set up that was cut off is carried on from the OS list ("Continue setup" for the main computer goes to the main one).
    fn resume_options(&self) -> Option<InstallOptions> {
        self.main.resume_options().or_else(|| self.panacea.resume_options())
    }

    /// Both computers keep the limits, so the one that is not running gets them when it starts.
    fn set_limits(&self, new_limits: limits::Limits) -> Option<limits::GuestStatus> {
        let other = if self.on_panacea() { self.main.set_limits(new_limits) } else { self.panacea.set_limits(new_limits) };
        let _ = other;
        self.cur().set_limits(new_limits)
    }

    fn set_idle_minutes(&self, minutes: u32) -> u32 {
        let a = self.main.set_idle_minutes(minutes);
        self.panacea.set_idle_minutes(minutes);
        a
    }

    fn install(&self, options: &InstallOptions, progress: &mut dyn FnMut(Progress)) -> SbxResult<()> {
        // The first set up (and "start over") is always the Ubuntu computer; Panacea only comes in through `add_desktop`
        // (a cut-off Panacea set up may carry on here).
        if options.desktop == Desktop::Panacea {
            if options.resume {
                let _busy = self.begin()?;
                return self.panacea.install(options, progress);
            }
            // The first set up may be Panacea alone (no Ubuntu computer at all); with an Ubuntu computer it comes in through "Add OS".
            if !self.main_absent() {
                return Err(SandboxError::new("SANDBOX_BAD_OPTIONS", "Panacea is added from the OS list once the sandbox is set up."));
            }
            let _busy = self.begin()?;
            return self.install_panacea(progress);
        }
        self.main.install(options, progress)
    }

    /// "Remove sandbox" removes BOTH computers (and the record of Panacea's set up).
    fn remove(&self) -> SbxResult<()> {
        let _busy = self.begin()?;
        let first = self.panacea.remove();
        let second = self.main.remove();
        self.on_panacea.store(false, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.store.set_panacea_active(false);
        first.and(second)
    }

    fn set_disk_aside(&self, name: &str) -> SbxResult<()> {
        let _busy = self.begin()?;
        let target = if name == Desktop::Panacea.distro().as_str() { &self.panacea } else { &self.main };
        target.set_disk_aside(name)
    }

    fn observe(&self) -> SbxResult<Observation> {
        self.idle()?;
        self.cur().observe()
    }

    fn act(&self, actions: &[Action]) -> SbxResult<Observation> {
        self.idle()?;
        self.cur().act(actions)
    }

    fn screen_speed(&self, fast: bool) -> SbxResult<()> {
        if self.on_panacea() {
            // wayvnc has no speed knob and always runs at its 60 frames a second cap: nothing to change.
            return Ok(());
        }
        self.main.screen_speed(fast)
    }

    fn browser(&self, args: &[String]) -> SbxResult<String> {
        self.idle()?;
        self.cur().browser(args)
    }

    fn reaches_own_loopback(&self, port: u16) -> SbxResult<bool> {
        self.idle()?;
        self.cur().reaches_own_loopback(port)
    }

    fn browser_lend(&self, token: &str, args: &[String]) -> SbxResult<String> {
        self.idle()?;
        self.cur().browser_lend(token, args)
    }

    fn browser_login(&self, stdin: Vec<u8>) -> SbxResult<String> {
        self.cur().browser_login(stdin)
    }

    fn can_sign_in(&self) -> bool {
        self.cur().can_sign_in()
    }

    fn lend_ready(&self) -> bool {
        !self.on_panacea() && self.main.lend_ready()
    }

    fn lend_post(&self, path: &str, body: &Value) -> SbxResult<Value> {
        if self.on_panacea() {
            return Err(not_for_the_bot());
        }
        self.main.lend_post(path, body)
    }

    fn lend_post_raw(&self, path: &str, headers: &[(&str, String)], body: &[u8]) -> SbxResult<Value> {
        if self.on_panacea() {
            return Err(not_for_the_bot());
        }
        self.main.lend_post_raw(path, headers, body)
    }

    // ---- the operating systems ----

    fn installed_desktops(&self) -> Vec<String> {
        let mut all = if self.on_panacea() { Vec::new() } else { self.main.installed_desktops() };
        if self.panacea_installed() {
            if self.on_panacea() {
                all.push(PANACEA_WORD.to_string());
                all.extend(self.main.installed_desktops());
            } else {
                all.push(PANACEA_WORD.to_string());
            }
        }
        all
    }

    fn active_desktop(&self) -> Option<String> {
        if self.on_panacea() {
            Some(PANACEA_WORD.to_string())
        } else {
            self.main.active_desktop()
        }
    }

    fn add_desktop(&self, word: &str, progress: &mut dyn FnMut(Progress)) -> SbxResult<()> {
        let _busy = self.begin()?;
        if word != PANACEA_WORD {
            if self.main_absent() {
                return self.install_main_beside_panacea(word, progress);
            }
            let was_up = self.make_active(false)?;
            let result = self.main.add_desktop(word, progress);
            if was_up {
                let _ = self.main.start();
            }
            return result;
        }
        self.install_panacea(progress)
    }

    fn switch_desktop(&self, word: &str) -> SbxResult<()> {
        let _busy = self.begin()?;
        if word == PANACEA_WORD {
            if !self.panacea_ok() {
                return Err(SandboxError::new("POTATO_PANACEA_OFF", "Turn on Panacea in Settings > General > Labs first."));
            }
            if !self.panacea_installed() {
                return Err(SandboxError::new("SANDBOX_OS_NOT_INSTALLED", "That OS is not installed in the sandbox yet."));
            }
            if self.make_active(true)? {
                self.panacea.start()?;
            }
            return Ok(());
        }
        if self.main_absent() {
            return Err(SandboxError::new("SANDBOX_OS_NOT_INSTALLED", "That OS is not installed in the sandbox yet."));
        }
        let was_up = self.make_active(false)?;
        if self.main.active_desktop().as_deref() != Some(word) {
            self.main.switch_desktop(word)?;
        }
        if was_up {
            self.main.start()?;
        }
        Ok(())
    }

    /// "Remove Panacea": only the Panacea computer and its set up record go. If it is the one in use, the Ubuntu computer takes over
    /// first (started again when something was up), all under the switch lock. The Ubuntu computer is never touched otherwise.
    fn remove_desktop(&self, word: &str) -> SbxResult<()> {
        if word != PANACEA_WORD {
            return Err(SandboxError::new("SANDBOX_OS_UNSUPPORTED", "Only the Panacea computer can be removed on its own."));
        }
        let _busy = self.begin()?;
        let status = self.panacea.status()?;
        if status.state == State::NotInstalled {
            return Err(SandboxError::new("SANDBOX_OS_NOT_INSTALLED", "That OS is not installed in the sandbox."));
        }
        let main_was_wanted = self.make_active(false)?;
        self.panacea.remove()?;
        // Panacea was the only computer: nothing to start, and the sandbox is "not set up" again (the wizard).
        if main_was_wanted && !self.main_absent() {
            let _ = self.main.start();
        }
        Ok(())
    }

    fn cancel_install(&self) {
        self.main.cancel_install();
        self.panacea.cancel_install();
    }
}

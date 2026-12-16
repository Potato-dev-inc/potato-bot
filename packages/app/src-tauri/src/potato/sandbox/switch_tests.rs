//! Two bot computers, one at a time: adding Panacea, switching, what the bot may not do on it, and that Mint is left alone.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::control::Action;
use super::install::{Desktop, InstallOptions};
use super::switch::{ActiveStore, Switch};
use super::wsl::SandboxName;
use super::{FakeSandbox, Sandbox, State};

struct Memory {
    active: AtomicBool,
    allowed: AtomicBool,
}

impl Default for Memory {
    fn default() -> Self {
        Self { active: AtomicBool::new(false), allowed: AtomicBool::new(true) }
    }
}

impl ActiveStore for Memory {
    fn panacea_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
    fn set_panacea_active(&self, on: bool) {
        self.active.store(on, Ordering::SeqCst);
    }
    fn panacea_allowed(&self) -> bool {
        self.allowed.load(Ordering::SeqCst)
    }
}

struct Rig {
    main: Arc<FakeSandbox>,
    panacea: Arc<FakeSandbox>,
    store: Arc<Memory>,
    switch: Switch,
}

/// Mint installed in the main computer, Panacea not there yet.
fn rig() -> Rig {
    let main = Arc::new(FakeSandbox::not_installed());
    main.install(&InstallOptions::new(SandboxName::main(), Desktop::Mint), &mut |_| {}).unwrap();
    let panacea = Arc::new(FakeSandbox::not_installed());
    let store = Arc::new(Memory::default());
    let switch = Switch::new(main.clone(), panacea.clone(), store.clone());
    Rig { main, panacea, store, switch }
}

fn state(sandbox: &Arc<FakeSandbox>) -> State {
    sandbox.status().unwrap().state
}

#[test]
fn before_panacea_is_added_everything_is_the_main_computer() {
    let r = rig();
    assert!(!r.switch.on_panacea());
    assert_eq!(r.switch.installed_desktops(), vec!["mint".to_string()]);
    assert_eq!(r.switch.active_desktop().as_deref(), Some("mint"));
    r.switch.observe().expect("the bot's screenshot goes to the main computer");
}

#[test]
fn adding_panacea_stops_the_running_computer_installs_beside_it_and_switches() {
    let r = rig();
    r.main.start().unwrap();
    assert_eq!(state(&r.main), State::Running);
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    assert_eq!(state(&r.main), State::Stopped, "only one bot computer runs at a time");
    assert_eq!(state(&r.panacea), State::Stopped, "the new computer is set up");
    assert!(r.switch.on_panacea());
    assert!(r.store.panacea_active(), "the choice is remembered");
    assert_eq!(r.switch.active_desktop().as_deref(), Some("panacea"));
    assert_eq!(r.switch.installed_desktops(), vec!["panacea".to_string(), "mint".to_string()], "the active one first");
    assert!(r.switch.add_desktop("panacea", &mut |_| {}).is_err(), "not twice");
}

#[test]
fn a_failed_panacea_install_brings_the_running_computer_back() {
    let r = rig();
    r.main.start().unwrap();
    r.panacea.fail_next(super::SandboxError::new("SANDBOX_INSTALL_FAILED", "no image"));
    assert!(r.switch.add_desktop("panacea", &mut |_| {}).is_err());
    assert!(!r.switch.on_panacea());
    assert!(!r.store.panacea_active());
    assert_eq!(state(&r.main), State::Running, "the person's computer is back");
}

#[test]
fn the_bot_uses_panacea_like_mint_but_only_lend_an_app_is_refused_there() {
    let r = rig();
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    r.panacea.start().unwrap();
    r.switch.observe().expect("the screen is the Panacea one");
    r.switch.act(&[Action::Wait { ms: 1 }]).expect("so are the mouse and keyboard");
    assert!(r.panacea.calls().iter().any(|c| matches!(c, super::Recorded::Act(_))), "the action reached Panacea");
    assert!(r.main.calls().iter().all(|c| !matches!(c, super::Recorded::Act(_) | super::Recorded::Observe)), "and not Mint");
    r.switch.browser(&["origin".to_string()]).expect("the page browser is Panacea's own");
    r.switch.browser_login(b"{}".to_vec()).expect("so is the sign-in fill");
    assert!(r.panacea.calls().iter().any(|c| matches!(c, super::Recorded::Browser(_))) && r.panacea.calls().iter().any(|c| matches!(c, super::Recorded::BrowserLogin(_))));
    assert!(r.main.calls().iter().all(|c| !matches!(c, super::Recorded::Browser(_) | super::Recorded::BrowserLogin(_))), "and not Mint's");
    assert!(r.switch.can_sign_in());
    r.panacea.set_cannot_sign_in(true);
    assert!(!r.switch.can_sign_in(), "the question goes to the computer in use");
    let error = r.switch.lend_post("/v1/lend/x", &serde_json::json!({})).unwrap_err();
    assert_eq!(error.code, "SANDBOX_PANACEA_BOT_UNSUPPORTED");
    assert!(error.message.contains("Panacea") && error.message.contains("Mint"), "{}", error.message);
    assert!(!r.switch.lend_ready());
    r.switch.screen_speed(true).expect("computer mode is not broken by Panacea");
    r.switch.screen_speed(false).expect("and back");
}

#[test]
fn switching_back_to_mint_stops_panacea_and_starts_mint_when_something_was_up() {
    let r = rig();
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    r.panacea.start().unwrap();
    r.switch.switch_desktop("mint").unwrap();
    assert!(!r.switch.on_panacea());
    assert!(!r.store.panacea_active());
    assert_eq!(state(&r.panacea), State::Stopped, "one at a time");
    assert_eq!(state(&r.main), State::Running);
    assert_eq!(r.switch.active_desktop().as_deref(), Some("mint"));
    r.switch.observe().expect("the bot works again");
    // and to Panacea once more
    r.switch.switch_desktop("panacea").unwrap();
    assert_eq!(state(&r.main), State::Stopped);
    assert_eq!(state(&r.panacea), State::Running);
}

#[test]
fn switching_to_a_computer_that_is_not_installed_is_refused() {
    let r = rig();
    assert_eq!(r.switch.switch_desktop("panacea").unwrap_err().code, "SANDBOX_OS_NOT_INSTALLED");
    assert!(!r.switch.on_panacea());
}

#[test]
fn the_wizard_cannot_set_up_panacea_as_the_first_computer() {
    let r = rig();
    let error = r.switch.install(&InstallOptions::new(SandboxName::panacea(), Desktop::Panacea), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "SANDBOX_BAD_OPTIONS");
}

#[test]
fn a_saved_choice_of_panacea_is_ignored_when_panacea_is_gone() {
    let main = Arc::new(FakeSandbox::new());
    let panacea = Arc::new(FakeSandbox::not_installed());
    let store = Arc::new(Memory::default());
    store.set_panacea_active(true);
    let switch = Switch::new(main, panacea, store);
    assert!(!switch.on_panacea());
}

#[test]
fn remove_sandbox_removes_both_computers_and_forgets_panacea() {
    let r = rig();
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    r.switch.remove().unwrap();
    assert!(!r.switch.on_panacea());
    assert!(!r.store.panacea_active());
    assert_eq!(state(&r.main), State::NotInstalled);
    assert_eq!(state(&r.panacea), State::NotInstalled);
}

#[test]
fn remove_panacea_removes_only_panacea_and_leaves_mint_alone() {
    let r = rig();
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    r.switch.switch_desktop("mint").unwrap();
    r.switch.remove_desktop("panacea").unwrap();
    assert_eq!(state(&r.panacea), State::NotInstalled, "Panacea and its record are gone");
    assert_eq!(state(&r.main), State::Stopped, "Mint is still installed");
    assert_eq!(r.switch.installed_desktops(), vec!["mint".to_string()]);
    assert_eq!(r.switch.active_desktop().as_deref(), Some("mint"));
    r.switch.add_desktop("panacea", &mut |_| {}).expect("Add OS > Panacea works again");
    assert!(r.switch.on_panacea());
}

#[test]
fn removing_the_active_panacea_falls_back_to_mint_and_restarts_it_when_something_was_up() {
    let r = rig();
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    r.switch.start().unwrap();
    assert!(r.switch.on_panacea() && state(&r.panacea) == State::Running);
    let epoch_before = r.switch.screen_target().unwrap().generation;
    r.switch.remove_desktop("panacea").unwrap();
    assert!(!r.switch.on_panacea());
    assert!(!r.store.panacea_active(), "the choice is forgotten");
    assert_eq!(state(&r.panacea), State::NotInstalled);
    assert_eq!(state(&r.main), State::Running, "Mint comes up where Panacea was running");
    assert_ne!(r.switch.screen_target().unwrap().generation, epoch_before, "a link made for Panacea is dead");
    assert_eq!(r.switch.active_desktop().as_deref(), Some("mint"));
}

#[test]
fn remove_panacea_is_refused_while_the_computers_are_being_changed_and_when_it_is_not_there() {
    let r = rig();
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    let guard = r.switch.begin().unwrap();
    assert_eq!(r.switch.remove_desktop("panacea").unwrap_err().code, "SANDBOX_CHANGING");
    drop(guard);
    assert_eq!(state(&r.panacea), State::Stopped, "nothing was removed");
    assert_eq!(r.switch.remove_desktop("mint").unwrap_err().code, "SANDBOX_OS_UNSUPPORTED", "Mint is never removed on its own");
    assert_eq!(state(&r.main), State::Stopped);
    r.switch.remove_desktop("panacea").unwrap();
    assert_eq!(r.switch.remove_desktop("panacea").unwrap_err().code, "SANDBOX_OS_NOT_INSTALLED");
}

#[test]
fn a_started_but_unfinished_panacea_is_not_installed() {
    let r = rig();
    // a set up that was cut off: its distro and options are known (so it is "there") but it is not finished
    r.panacea.install(&InstallOptions::new(SandboxName::panacea(), Desktop::Panacea), &mut |_| {}).unwrap();
    r.panacea.set_unfinished(true);
    assert_eq!(r.switch.installed_desktops(), vec!["mint".to_string()]);
    assert_eq!(r.switch.switch_desktop("panacea").unwrap_err().code, "SANDBOX_OS_NOT_INSTALLED");
    assert!(r.switch.resume_options().is_some(), "Continue setup can reach it");
}

#[test]
fn nothing_starts_while_the_computers_are_being_changed() {
    let r = rig();
    let guard = r.switch.begin().unwrap();
    assert_eq!(r.switch.start().unwrap_err().code, "SANDBOX_CHANGING");
    assert_eq!(r.switch.observe().unwrap_err().code, "SANDBOX_CHANGING");
    assert_eq!(r.switch.shell("true", None, std::time::Duration::from_secs(1)).unwrap_err().code, "SANDBOX_CHANGING");
    assert_eq!(r.switch.switch_desktop("mint").unwrap_err().code, "SANDBOX_CHANGING", "no second switch at the same time");
    drop(guard);
    r.switch.start().expect("free again");
}

#[test]
fn a_link_made_for_one_computer_is_dead_on_the_other() {
    let r = rig();
    r.main.start().unwrap();
    let on_main = r.switch.screen_target().unwrap().generation;
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    r.panacea.start().unwrap();
    let on_panacea = r.switch.screen_target().unwrap().generation;
    assert_ne!(on_main, on_panacea);
    r.switch.switch_desktop("mint").unwrap();
    r.main.start().ok();
    assert_ne!(r.switch.screen_target().unwrap().generation, on_panacea);
}

#[test]
fn turning_the_labs_switch_off_puts_mint_back_and_stops_panacea() {
    let r = rig();
    r.switch.add_desktop("panacea", &mut |_| {}).unwrap();
    r.panacea.start().unwrap();
    r.store.allowed.store(false, Ordering::SeqCst);
    r.switch.fall_back_to_main().unwrap();
    assert!(!r.switch.on_panacea());
    assert_eq!(state(&r.panacea), State::Stopped);
    assert_eq!(state(&r.main), State::Running);
    assert_eq!(r.switch.switch_desktop("panacea").unwrap_err().code, "POTATO_PANACEA_OFF");
    assert_eq!(r.switch.add_desktop("panacea", &mut |_| {}).unwrap_err().code, "POTATO_PANACEA_OFF");
}

#[test]
fn a_saved_panacea_is_not_used_at_start_when_the_labs_switch_is_off() {
    let main = Arc::new(FakeSandbox::new());
    let panacea = Arc::new(FakeSandbox::not_installed());
    panacea.install(&InstallOptions::new(SandboxName::panacea(), Desktop::Panacea), &mut |_| {}).unwrap();
    let store = Arc::new(Memory::default());
    store.set_panacea_active(true);
    store.allowed.store(false, Ordering::SeqCst);
    let switch = Switch::new(main, panacea, store.clone());
    assert!(!switch.on_panacea());
    assert!(!store.panacea_active());
}

#[test]
fn idle_minutes_and_limits_reach_both_computers() {
    let r = rig();
    assert_eq!(r.switch.set_idle_minutes(40), 40);
    assert_eq!(r.main.set_idle_minutes(40), 40);
    assert_eq!(r.panacea.status().unwrap().idle_minutes, 40);
}

/// Panacea set up first, with no Ubuntu computer at all.
fn panacea_only() -> Rig {
    let main = Arc::new(FakeSandbox::not_installed());
    let panacea = Arc::new(FakeSandbox::not_installed());
    let store = Arc::new(Memory::default());
    let switch = Switch::new(main.clone(), panacea.clone(), store.clone());
    switch.install(&InstallOptions::new(SandboxName::panacea(), Desktop::Panacea), &mut |_| {}).unwrap();
    Rig { main, panacea, store, switch }
}

#[test]
fn panacea_can_be_the_only_computer_and_never_touches_the_main_one() {
    let r = panacea_only();
    assert!(r.switch.on_panacea() && r.store.panacea_active());
    assert_eq!(state(&r.main), State::NotInstalled, "no Ubuntu computer was made");
    assert_eq!(r.switch.installed_desktops(), vec!["panacea".to_string()]);
    assert_eq!(r.switch.active_desktop().as_deref(), Some("panacea"));
    r.switch.start().unwrap();
    r.switch.observe().unwrap();
    r.switch.stop().unwrap();
    assert!(r.main.calls().iter().all(|c| !matches!(c, super::Recorded::Start | super::Recorded::Observe)), "the main computer was never started");
}

#[test]
fn panacea_only_needs_the_labs_switch_for_the_first_set_up() {
    let main = Arc::new(FakeSandbox::not_installed());
    let store = Arc::new(Memory::default());
    store.allowed.store(false, Ordering::SeqCst);
    let switch = Switch::new(main, Arc::new(FakeSandbox::not_installed()), store);
    let error = switch.install(&InstallOptions::new(SandboxName::panacea(), Desktop::Panacea), &mut |_| {}).unwrap_err();
    assert_eq!(error.code, "POTATO_PANACEA_OFF");
}

#[test]
fn removing_the_only_panacea_returns_to_the_not_set_up_state() {
    let r = panacea_only();
    r.switch.start().unwrap();
    r.switch.remove_desktop("panacea").unwrap();
    assert!(!r.switch.on_panacea() && !r.store.panacea_active());
    assert_eq!(r.switch.status().unwrap().state, State::NotInstalled, "the wizard shows again");
    assert_eq!(state(&r.main), State::NotInstalled, "nothing was started in its place");
    assert!(r.switch.installed_desktops().is_empty());
}

#[test]
fn remove_sandbox_removes_a_panacea_only_sandbox() {
    let r = panacea_only();
    r.switch.remove().unwrap();
    assert_eq!(state(&r.panacea), State::NotInstalled);
    assert_eq!(r.switch.status().unwrap().state, State::NotInstalled);
}

#[test]
fn adding_mint_beside_the_only_panacea_makes_a_second_computer() {
    let r = panacea_only();
    r.switch.start().unwrap();
    r.switch.add_desktop("mint", &mut |_| {}).unwrap();
    assert_eq!(state(&r.panacea), State::Stopped, "one computer runs at a time");
    assert_eq!(state(&r.main), State::Running, "the one that was up is up again, as Mint");
    assert!(!r.switch.on_panacea());
    assert_eq!(r.switch.installed_desktops(), vec!["mint".to_string(), "panacea".to_string()]);
    assert_eq!(r.switch.active_desktop().as_deref(), Some("mint"));
}

#[test]
fn a_failed_mint_install_beside_the_only_panacea_leaves_panacea_in_use() {
    let r = panacea_only();
    r.switch.start().unwrap();
    r.main.fail_next(super::SandboxError::new("SANDBOX_INSTALL_FAILED", "no network"));
    assert!(r.switch.add_desktop("mint", &mut |_| {}).is_err());
    assert!(r.switch.on_panacea());
    assert_eq!(state(&r.panacea), State::Running);
}

#[test]
fn with_labs_off_the_only_panacea_stays_in_use_instead_of_a_missing_mint() {
    let r = panacea_only();
    r.store.allowed.store(false, Ordering::SeqCst);
    r.switch.fall_back_to_main().unwrap();
    assert!(r.switch.on_panacea() && r.store.panacea_active());
    // and it is still the computer after a restart of the app
    let again = Switch::new(r.main.clone(), r.panacea.clone(), r.store.clone());
    assert!(again.on_panacea());
    assert_eq!(again.switch_desktop("mint").unwrap_err().code, "SANDBOX_OS_NOT_INSTALLED");
}

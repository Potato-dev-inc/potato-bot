//! Computer mode on and off: the computer is started, the person takes and gives back the screen, and the screen speed
//! follows. Uses the fake sandbox (no WSL, no guest).

use std::sync::Arc;

use super::computer_mode::{turn_off, turn_on};
use super::sandbox::manager::{Manager, NoEvents};
use super::sandbox::screen::{ScreenHub, ScreenSource};
use super::sandbox::wsl::SandboxName;
use super::sandbox::{FakeSandbox, Recorded, SandboxError, State};

fn rig() -> (Arc<Manager>, Arc<ScreenHub>, Arc<FakeSandbox>) {
    let fake = Arc::new(FakeSandbox::new());
    let manager = Manager::new(fake.clone(), SandboxName::main(), None, None, Arc::new(NoEvents));
    let hub = Arc::new(ScreenHub::with_clock(Box::new(|| 1_000)));
    hub.set_enabled(true);
    let source: Arc<dyn ScreenSource> = fake.clone();
    hub.set_source(Some(source));
    (manager, hub, fake)
}

#[test]
fn on_starts_the_computer_takes_the_screen_and_makes_it_fast() {
    let (manager, hub, fake) = rig();
    turn_on(&manager, &hub).unwrap();
    assert_eq!(hub.state().phase, "you");
    assert_eq!(manager.sandbox().status().unwrap().state, State::Running);
    assert!(matches!(fake.calls().last(), Some(Recorded::ScreenSpeed(true))));
}

#[test]
fn a_failed_fast_screen_keeps_the_mode_on_with_the_person_holding_the_screen() {
    let (manager, hub, fake) = rig();
    manager.start().unwrap();
    fake.fail_next(SandboxError::new("SANDBOX_REJECTED", "the screen did not change speed"));
    turn_on(&manager, &hub).unwrap();
    assert_eq!(hub.state().phase, "you");
    assert_eq!(manager.sandbox().status().unwrap().state, State::Running);
}

#[test]
fn a_failed_fast_screen_is_tried_once_more_about_three_seconds_later() {
    let (manager, hub, fake) = rig();
    manager.start().unwrap();
    fake.fail_next(SandboxError::new("SANDBOX_REJECTED", "the screen did not change speed"));
    turn_on(&manager, &hub).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(3300));
    let fast = fake.calls().iter().filter(|call| matches!(call, Recorded::ScreenSpeed(true))).count();
    assert_eq!(fast, 2);
}

#[test]
fn off_gives_the_screen_back_and_brings_the_normal_speed_back() {
    let (manager, hub, fake) = rig();
    turn_on(&manager, &hub).unwrap();
    turn_off(&manager, &hub);
    assert_eq!(hub.state().phase, "free");
    assert!(matches!(fake.calls().last(), Some(Recorded::ScreenSpeed(false))));
}

#[test]
fn off_still_hands_the_screen_back_when_the_normal_speed_fails() {
    let (manager, hub, fake) = rig();
    turn_on(&manager, &hub).unwrap();
    fake.fail_next(SandboxError::new("SANDBOX_REJECTED", "the screen did not change speed"));
    turn_off(&manager, &hub);
    assert!(fake.calls().iter().any(|call| matches!(call, Recorded::ScreenSpeed(false))));
    assert_eq!(hub.state().phase, "free");
}

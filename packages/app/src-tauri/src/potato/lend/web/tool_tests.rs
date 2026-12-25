//! One page-tool call on a lent web app against the fake computer: the token goes in, comes back out, and a stopped lend gets nothing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use super::filter::Page;
use super::proxy::*;
use super::tool::run_page_tool;
use crate::potato::sandbox::wsl::{Pipe, WslError};
use crate::potato::sandbox::{FakeSandbox, Recorded, SandboxError};

struct IdlePipe(Receiver<String>);

impl Pipe for IdlePipe {
    fn send(&mut self, _line: &str) -> Result<(), WslError> {
        Ok(())
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        match self.0.recv_timeout(timeout) {
            Ok(l) => Ok(Some(l)),
            Err(RecvTimeoutError::Timeout) => Err(WslError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Ok(None),
        }
    }
    fn alive(&mut self) -> bool {
        true
    }
    fn stop(&mut self) {}
}

struct NoApp;
impl AppLink for NoApp {
    fn connect(&self, _: u16) -> Result<Box<dyn AppSocket>, String> {
        Err("no".into())
    }
    fn pages(&self, _: u16) -> Result<Vec<Page>, String> {
        Ok(vec![])
    }
}

fn hub() -> (Arc<Hub>, Sender<String>) {
    let hub = Arc::new(Hub::new(Arc::new(NoApp), Box::new(|| 1_000)));
    hub.add_lend("L1", LendWeb { app_port: 1, pages: vec![], person_holds: Arc::new(|| false) });
    let (tx, rx) = channel();
    hub.start(Box::new(IdlePipe(rx)));
    (hub, tx)
}

fn fake() -> FakeSandbox {
    FakeSandbox::new()
}

#[test]
fn the_call_gets_a_token_for_its_own_lend_and_gives_it_back() {
    let (hub, _keep) = hub();
    let sandbox = fake();
    sandbox.set_browser_reply(r#"{"ok":true,"tree":"hello"}"#);
    let answer = run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]).unwrap();
    assert_eq!(answer["tree"], "hello");
    let Recorded::BrowserLend(token, args) = sandbox.calls().into_iter().find(|c| matches!(c, Recorded::BrowserLend(..))).unwrap() else { unreachable!() };
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(args, ["snapshot"]);
    assert_eq!(hub.live_tokens(), 0, "the token is taken back when the call ends");
}

#[test]
fn a_failed_call_still_takes_the_token_back() {
    let (hub, _keep) = hub();
    let sandbox = fake();
    sandbox.fail_next(SandboxError::new("SANDBOX_BUSY", "busy"));
    assert!(run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]).is_err());
    assert_eq!(hub.live_tokens(), 0);
}

#[test]
fn a_stopped_or_unknown_lend_gets_no_token_and_the_tool_never_runs() {
    let (hub, _keep) = hub();
    let sandbox = fake();
    hub.stop_lend("L1");
    let e = run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]).unwrap_err();
    assert_eq!(e.code, "APP_NOT_LENT_AS_WEB");
    let e = run_page_tool(&hub, &sandbox, "NOPE", "nimbus", &["snapshot".to_string()]).unwrap_err();
    assert_eq!(e.code, "APP_NOT_LENT_AS_WEB");
    assert!(!sandbox.calls().iter().any(|c| matches!(c, Recorded::BrowserLend(..))));
}

#[test]
fn stop_in_the_middle_of_a_call_leaves_no_token_behind() {
    let (hub, _keep) = hub();
    let sandbox = fake();
    let h = hub.clone();
    let hit = Arc::new(AtomicBool::new(false));
    let seen = hit.clone();
    sandbox.on_lend(move || {
        h.stop_lend("L1");
        seen.store(true, Ordering::SeqCst);
    });
    let _ = run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]);
    assert!(hit.load(Ordering::SeqCst));
    assert_eq!(hub.live_tokens(), 0);
    assert!(hub.mint("L1", "nimbus").is_none());
}

#[test]
fn a_computer_that_cannot_start_the_relay_refuses_the_call() {
    let hub = Arc::new(Hub::new(Arc::new(NoApp), Box::new(|| 1_000)));
    hub.add_lend("L1", LendWeb { app_port: 1, pages: vec![], person_holds: Arc::new(|| false) });
    let sandbox = fake(); // the fake has no relay to start
    let e = run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]).unwrap_err();
    assert_eq!(e.code, "SANDBOX_CDP_UNSUPPORTED");
}

#[test]
fn a_computer_that_reaches_the_apps_door_by_itself_refuses_the_lend_and_nothing_runs() {
    let (hub, _keep) = hub();
    let sandbox = fake();
    sandbox.set_loopback_open(true);
    let e = run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]).unwrap_err();
    assert_eq!(e.code, "APP_DOOR_REACHABLE");
    assert!(!sandbox.calls().iter().any(|c| matches!(c, Recorded::BrowserLend(..))));
    assert!(!hub.has_lend("L1"), "the lend is stopped");
}

#[test]
fn a_shut_door_is_tested_once_per_lend() {
    let (hub, _keep) = hub();
    let sandbox = fake();
    run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]).unwrap();
    sandbox.set_loopback_open(true);
    run_page_tool(&hub, &sandbox, "L1", "nimbus", &["snapshot".to_string()]).unwrap();
}

//! `browser_snapshot` / `browser_act` with an `app`: the gates, the lease and the day's cap, on the fake computer and a fake lend.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::lend::session::{LentView, Mode, Phase};
use super::lend::web::filter::Page;
use super::lend::web::proxy::{AppLink, AppSocket, Hub, LendWeb};
use super::protocol::Trust;
use super::sandbox::wsl::{Pipe, WslError};
use super::sandbox::Recorded;
use super::sandbox_calls::*;
use super::sandbox_calls_tests::Fixture;

struct IdlePipe(Receiver<String>);
impl Pipe for IdlePipe {
    fn send(&mut self, _: &str) -> Result<(), WslError> {
        Ok(())
    }
    fn recv(&mut self, t: Duration) -> Result<Option<String>, WslError> {
        match self.0.recv_timeout(t) {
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

fn view(phase: Phase) -> LentView {
    LentView { id: "l7".into(), hwnd: 1, pid: 2, app_name: "Chatty".into(), title: "Chatty".into(), mode: Mode::Visible, phase, reason: None, picture_live: true }
}

fn web() -> (Hub, std::sync::mpsc::Sender<String>) {
    let hub = Hub::new(Arc::new(NoApp), Box::new(|| 1_000));
    hub.add_lend("l7", LendWeb { app_port: 1, pages: vec![], person_holds: Arc::new(|| false) });
    let (tx, rx) = channel();
    hub.start(Box::new(IdlePipe(rx)));
    (hub, tx)
}

fn request(tool: Tool, args: serde_json::Value) -> Request {
    validate(tool, &args, None, &Default::default()).unwrap()
}

#[test]
fn a_snapshot_goes_through_the_proxy_with_a_token_and_is_not_an_action() {
    let f = Fixture::new("web-snap");
    let (hub, _keep) = web();
    f.fake.set_browser_reply(r#"{"ok":true,"tree":"Press me"}"#);
    let ctx = f.ctx("nimbus");
    let begun = AtomicUsize::new(0);
    let out = f.calls.web_call_for(Some(&f.port), &ctx, &view(Phase::Free), &hub, &request(Tool::BrowserSnapshot, json!({ "app": "Chatty" })), &|| {
        begun.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let out = out.unwrap();
    assert_eq!(out["tree"], "Press me");
    assert_eq!(out["app"], json!({ "id": "l7", "name": "Chatty", "web": true }));
    assert_eq!(begun.load(Ordering::SeqCst), 0, "a read does not take the lease");
    assert_eq!(f.used_today("nimbus"), 1);
    assert!(f.fake.calls().iter().any(|c| matches!(c, Recorded::BrowserLend(_, a) if a == &["snapshot"])));
}

#[test]
fn an_action_takes_the_lease_and_costs_one_action_per_step() {
    let f = Fixture::new("web-act");
    let (hub, _keep) = web();
    f.fake.set_browser_reply(r#"{"ok":true}"#);
    let begun = AtomicBool::new(false);
    let req = request(Tool::BrowserAct, json!({ "app": "Chatty", "actions": [{ "kind": "click", "ref": "e1" }, { "kind": "click", "ref": "e2" }] }));
    f.calls.web_call_for(Some(&f.port), &f.ctx("nimbus"), &view(Phase::Free), &hub, &req, &|| {
        begun.store(true, Ordering::SeqCst);
        Ok(())
    })
    .unwrap();
    assert!(begun.load(Ordering::SeqCst));
    assert_eq!(f.used_today("nimbus"), 2);
}

#[test]
fn the_person_holding_the_app_stops_an_action_before_anything_is_spent_but_not_a_read() {
    let f = Fixture::new("web-lease");
    let (hub, _keep) = web();
    f.fake.set_browser_reply(r#"{"ok":true}"#);
    let act = request(Tool::BrowserAct, json!({ "app": "Chatty", "actions": [{ "kind": "click", "ref": "e1" }] }));
    for (reads_so_far, phase) in [(0, Phase::You), (1, Phase::NeedsYou)] {
        let e = f.calls.web_call_for(Some(&f.port), &f.ctx("nimbus"), &view(phase), &hub, &act, &|| Ok(())).unwrap_err();
        assert_eq!(e.code, "LEASE_HELD_BY_PERSON");
        assert_eq!(f.used_today("nimbus"), reads_so_far);
        assert!(f.calls.web_call_for(Some(&f.port), &f.ctx("nimbus"), &view(phase), &hub, &request(Tool::BrowserSnapshot, json!({ "app": "Chatty" })), &|| Ok(())).is_ok());
    }
    assert!(!f.fake.calls().iter().any(|c| matches!(c, Recorded::BrowserLend(_, a) if a[0] == "act")));
}

#[test]
fn an_app_lent_as_a_picture_is_not_a_web_app() {
    let f = Fixture::new("web-not");
    let hub = Hub::new(Arc::new(NoApp), Box::new(|| 1_000));
    let e = f.calls.web_call_for(Some(&f.port), &f.ctx("nimbus"), &view(Phase::Free), &hub, &request(Tool::BrowserSnapshot, json!({ "app": "Chatty" })), &|| Ok(())).unwrap_err();
    assert_eq!(e.code, "NOT_A_WEB_APP");
    assert_eq!(f.used_today("nimbus"), 0);
}

#[test]
fn only_the_owner_s_private_chat_reaches_a_lent_app_whatever_the_path() {
    let f = Fixture::new("web-chat");
    super::live::apply_settings(&json!({ super::live::LEND_LABS_KEY: true }));
    for conversation in ["app:wf:nimbus:abc", "app:wake:nimbus:tok", "app:room:r0123456789ab", "app:space:s1"] {
        let ctx = Context { conversation: conversation.to_string(), ..f.ctx("nimbus") };
        for (tool, args) in [("browser_snapshot", json!({ "app": "LINE" })), ("app_observe", json!({ "app": "LINE" }))] {
            let e = f.call_as(&ctx, tool, args).unwrap_err();
            assert_eq!(e.code, "TOOL_NOT_ALLOWED", "{conversation} {tool}");
            assert!(e.message.contains("private chat"), "{}", e.message);
        }
    }
    super::live::apply_settings(&json!({ super::live::LEND_LABS_KEY: false }));
}

#[test]
fn the_gates_are_the_lend_gates_and_an_unlent_name_is_refused_before_the_computer_is_touched() {
    let f = Fixture::new("web-gates");
    let args = json!({ "app": "Nothing lent by this name" });
    // Lend an App Labs switch off (its default in a test)
    let e = f.call("browser_snapshot", args.clone()).unwrap_err();
    assert_eq!(e.code, "LEND_OFF");
    super::live::apply_settings(&json!({ super::live::LEND_LABS_KEY: true }));
    // not the owner's chat
    let stranger = Context { trust: Trust::Others, ..f.ctx("nimbus") };
    assert_eq!(f.call_as(&stranger, "browser_snapshot", args.clone()).unwrap_err().code, "TOOL_NOT_ALLOWED");
    // the computer's own switch off
    let off = f.calls.execute(Some(&f.port), Gates { bot_on: true, sandbox_on: false }, &f.ctx("nimbus"), "browser_snapshot", &args).unwrap_err();
    assert_eq!(off.code, "SANDBOX_OFF");
    let off = f.calls.execute(Some(&f.port), Gates { bot_on: false, sandbox_on: true }, &f.ctx("nimbus"), "browser_snapshot", &args).unwrap_err();
    assert_eq!(off.code, "POTATO_OFF");
    // nothing lent by that name
    assert_eq!(f.call("browser_snapshot", args).unwrap_err().code, "NO_SUCH_APP");
    assert_eq!(f.used_today("nimbus"), 0);
    assert!(f.fake.calls().is_empty(), "{:?}", f.fake.calls());
    super::live::apply_settings(&json!({ super::live::LEND_LABS_KEY: false }));
}

#[test]
fn without_an_app_the_page_tools_are_the_sandbox_browser_as_before() {
    let f = Fixture::new("web-plain");
    f.fake.set_browser_reply(r#"{"ok":true,"tree":"shop"}"#);
    let out = f.call("browser_snapshot", json!({})).unwrap();
    assert_eq!(out["tree"], "shop");
    assert_eq!(f.fake.calls().last().unwrap(), &Recorded::Browser(vec!["snapshot".into()]));
    // an empty app is no app
    f.call("browser_snapshot", json!({ "app": "  " })).unwrap();
    assert_eq!(f.fake.calls().last().unwrap(), &Recorded::Browser(vec!["snapshot".into()]));
}

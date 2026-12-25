//! The web lend's proxy against a fake pipe and a fake app: tokens, blocked methods, Stop in the middle of a call, the lease, the journal.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{json, Value};

use super::filter::{Page, PROBE_ID_BASE};
use super::launch::NODE_PROBE;
use super::proxy::*;
use crate::potato::sandbox::wsl::{Pipe, WslError};

struct FakePipe {
    from_guest: Receiver<String>,
    to_guest: Sender<String>,
    stopped: Arc<AtomicBool>,
}

impl Pipe for FakePipe {
    fn send(&mut self, line: &str) -> Result<(), WslError> {
        self.to_guest.send(line.to_string()).map_err(|_| WslError::Start("closed".into()))
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        match self.from_guest.recv_timeout(timeout) {
            Ok(line) => Ok(Some(line)),
            Err(RecvTimeoutError::Timeout) => Err(WslError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Ok(None),
        }
    }
    fn alive(&mut self) -> bool {
        !self.stopped.load(Ordering::SeqCst)
    }
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// The app: answers every call with an empty result (an attach with a session), keeps what it was sent, and can hold its answers back.
#[derive(Default)]
struct AppState {
    seen: Mutex<Vec<String>>,
    /// The exact text each call arrived as.
    raw: Mutex<Vec<String>>,
    hold: AtomicBool,
    held: Mutex<VecDeque<String>>,
    ready: Mutex<VecDeque<String>>,
    connects: AtomicUsize,
    closed: AtomicBool,
    /// What the Node probe answers: true plays a page that reaches Node.
    node: AtomicBool,
    /// Like a real page: turning `Runtime.enable` on announces one script context (id 1) of that session.
    announce: AtomicBool,
}

struct FakeApp(Arc<AppState>);

impl AppSocket for FakeApp {
    fn send(&mut self, text: &str) -> Result<(), String> {
        let m: Value = serde_json::from_str(text).unwrap();
        self.0.seen.lock().push(m["method"].as_str().unwrap().to_string());
        self.0.raw.lock().push(text.to_string());
        let mut answer = json!({ "id": m["id"], "result": {} });
        if m["method"] == "Target.attachToTarget" {
            answer["result"] = json!({ "sessionId": "S1" });
        }
        if m["method"] == "Runtime.enable" && self.0.announce.load(Ordering::SeqCst) && m["id"].as_i64().is_some_and(|i| i >= super::filter::PROBE_ID_BASE) {
            // the proxy's own enable: the page announces its context
            self.0.ready.lock().push_back(json!({ "method": "Runtime.executionContextCreated", "sessionId": m["sessionId"], "params": { "context": { "id": 1 } } }).to_string());
        }
        if m["params"]["expression"] == NODE_PROBE {
            answer["result"] = json!({ "result": { "type": "boolean", "value": self.0.node.load(Ordering::SeqCst) } });
        }
        if let Some(s) = m.get("sessionId") {
            answer["sessionId"] = s.clone();
        }
        if self.0.hold.load(Ordering::SeqCst) {
            self.0.held.lock().push_back(answer.to_string());
        } else {
            self.0.ready.lock().push_back(answer.to_string());
        }
        Ok(())
    }
    fn recv(&mut self, wait: Duration) -> Recv {
        if self.0.closed.load(Ordering::SeqCst) {
            return Recv::Closed;
        }
        if let Some(m) = self.0.ready.lock().pop_front() {
            return Recv::Msg(m);
        }
        std::thread::sleep(wait.min(Duration::from_millis(5)));
        Recv::Idle
    }
}

struct FakeLink(Arc<AppState>);

impl AppLink for FakeLink {
    fn connect(&self, _port: u16) -> Result<Box<dyn AppSocket>, String> {
        self.0.connects.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeApp(self.0.clone())))
    }
    fn pages(&self, _port: u16) -> Result<Vec<Page>, String> {
        Ok(vec![])
    }
}

struct Rig {
    hub: Hub,
    app: Arc<AppState>,
    to_host: Sender<String>,
    answers: Receiver<String>,
    pipe_stopped: Arc<AtomicBool>,
    clock: Arc<AtomicI64>,
    person: Arc<AtomicBool>,
}

fn rig() -> Rig {
    let app = Arc::new(AppState::default());
    let clock = Arc::new(AtomicI64::new(1_000));
    let c = clock.clone();
    let hub = Hub::new(Arc::new(FakeLink(app.clone())), Box::new(move || c.load(Ordering::SeqCst)));
    let person = Arc::new(AtomicBool::new(false));
    let p = person.clone();
    hub.add_lend("L1", LendWeb { app_port: 55555, pages: vec![Page { id: "P1".into(), title: "Main".into(), url: "app://x".into() }], person_holds: Arc::new(move || p.load(Ordering::SeqCst)) });
    let (to_host, from_guest) = channel();
    let (to_guest, answers) = channel();
    let pipe_stopped = Arc::new(AtomicBool::new(false));
    hub.start(Box::new(FakePipe { from_guest, to_guest, stopped: pipe_stopped.clone() }));
    app.announce.store(true, Ordering::SeqCst);
    Rig { hub, app, to_host, answers, pipe_stopped, clock, person }
}

impl Rig {
    fn say(&self, frame: Value) {
        self.to_host.send(frame.to_string()).unwrap();
    }
    fn open(&self, conn: u64, token: &str) {
        self.say(json!({ "t": "open", "conn": conn, "token": token }));
    }
    fn call(&self, conn: u64, id: i64, method: &str, session: Option<&str>, params: Value) {
        let mut m = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            m["sessionId"] = json!(s);
        }
        self.say(json!({ "t": "msg", "conn": conn, "data": m.to_string() }));
    }
    fn hear(&self) -> Value {
        serde_json::from_str(&self.answers.recv_timeout(Duration::from_secs(10)).expect("a frame from the host")).unwrap()
    }
    fn hear_msg(&self) -> Value {
        let f = self.hear();
        assert_eq!(f["t"], "msg", "{f}");
        serde_json::from_str(f["data"].as_str().unwrap()).unwrap()
    }
    fn silent(&self) -> bool {
        matches!(self.answers.recv_timeout(Duration::from_millis(300)), Err(RecvTimeoutError::Timeout))
    }
    /// An open connection with the page attached as session S1.
    fn attached(&self) -> (u64, String) {
        let token = self.hub.mint("L1", "bot").unwrap();
        self.open(1, &token);
        self.call(1, 1, "Target.attachToTarget", None, json!({ "targetId": "P1", "flatten": true }));
        let r = self.hear_msg();
        assert_eq!(r["result"]["sessionId"], "S1");
        // The proxy turns Runtime.enable on by itself; the page announces its context, which is probed and then let through.
        if self.app.announce.load(Ordering::SeqCst) {
            let e = self.hear_msg();
            assert_eq!(e["method"], "Runtime.executionContextCreated", "{e}");
        }
        (1, token)
    }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_call_goes_through_and_its_answer_comes_back() {
    let r = rig();
    let (conn, _) = r.attached();
    r.call(conn, 2, "Runtime.evaluate", Some("S1"), json!({ "expression": "1+1" }));
    let a = r.hear_msg();
    assert_eq!((a["id"].as_i64(), a["sessionId"].as_str()), (Some(2), Some("S1")));
    assert_eq!(r.app.seen.lock().as_slice(), ["Target.attachToTarget", "Runtime.enable", "Runtime.evaluate", "Runtime.evaluate"]);
}

#[test]
fn a_call_made_right_after_a_new_context_waits_for_its_probe_and_then_goes_through() {
    // The page tool makes an isolated world and evaluates in it at once: the call is kept, not refused, and goes when the probe passes.
    let r = rig();
    let (conn, _) = r.attached();
    r.app.hold.store(true, Ordering::SeqCst);
    r.app.ready.lock().push_back(context_event("S1", 8));
    wait_for("the probe was sent", || r.app.raw.lock().len() >= 4);
    r.call(conn, 7, "Runtime.evaluate", Some("S1"), json!({ "contextId": 8, "expression": "document.hasFocus()" }));
    assert!(r.silent(), "the call is kept while the probe is out");
    assert_eq!(r.app.seen.lock().len(), 4, "and has not reached the app");
    // the probe answers: the context is let through to the bot, then the call goes to the app and its answer comes back
    let probe: Value = serde_json::from_str(r.app.raw.lock().last().unwrap()).unwrap();
    r.app.hold.store(false, Ordering::SeqCst);
    r.app.held.lock().clear();
    r.app.ready.lock().push_back(json!({ "id": probe["id"], "sessionId": "S1", "result": { "result": { "value": false } } }).to_string());
    assert_eq!(r.hear_msg()["method"], "Runtime.executionContextCreated");
    let a = r.hear_msg();
    assert_eq!((a["id"].as_i64(), a["sessionId"].as_str()), (Some(7), Some("S1")));
    assert!(r.hub.journal("L1").iter().all(|l| !l.starts_with("blocked")), "{:?}", r.hub.journal("L1"));
}

#[test]
fn get_targets_is_answered_here_and_never_sent_to_the_app() {
    let r = rig();
    let token = r.hub.mint("L1", "bot").unwrap();
    r.open(1, &token);
    r.call(1, 1, "Target.getTargets", None, json!({}));
    let a = r.hear_msg();
    assert_eq!(a["result"]["targetInfos"][0]["targetId"], "P1");
    assert!(r.app.seen.lock().is_empty());
}

#[test]
fn a_wrong_token_closes_the_connection_and_the_app_is_never_asked() {
    let r = rig();
    let _good = r.hub.mint("L1", "bot").unwrap();
    for wrong in ["", "nope", &"0".repeat(64)] {
        r.open(7, wrong);
        let f = r.hear();
        assert_eq!((f["t"].as_str(), f["conn"].as_u64(), f["why"].as_str()), (Some("close"), Some(7), Some("token")));
    }
    // a message on that connection is read by nobody
    r.call(7, 1, "Runtime.evaluate", Some("S1"), json!({}));
    assert!(r.silent());
    assert_eq!(r.app.connects.load(Ordering::SeqCst), 0);
    assert_eq!(r.hub.open_connections(), 0);
}

#[test]
fn a_token_is_good_for_60_seconds_to_open_and_one_connection_outlives_that() {
    let r = rig();
    let (conn, token) = r.attached();
    r.clock.fetch_add(TOKEN_LIFE_MS + 1, Ordering::SeqCst);
    r.call(conn, 2, "Runtime.evaluate", Some("S1"), json!({}));
    assert_eq!(r.hear_msg()["id"], 2, "an open connection lives until the call ends");
    r.open(2, &token);
    assert_eq!(r.hear()["why"], "token", "an old token opens nothing");
    assert_eq!(r.hub.live_tokens(), 0);
}

#[test]
fn a_token_of_another_lend_or_one_that_was_revoked_opens_nothing() {
    let r = rig();
    assert!(r.hub.mint("NOPE", "bot").is_none());
    let token = r.hub.mint("L1", "bot").unwrap();
    r.hub.revoke(&token);
    r.open(1, &token);
    assert_eq!(r.hear()["why"], "token");
}

#[test]
fn revoking_a_token_closes_its_connection() {
    let r = rig();
    let (conn, token) = r.attached();
    r.hub.revoke(&token);
    let f = r.hear();
    assert_eq!((f["t"].as_str(), f["conn"].as_u64()), (Some("close"), Some(conn)));
    wait_for("connection gone", || r.hub.open_connections() == 0);
}

#[test]
fn every_blocked_method_is_refused_journaled_and_never_reaches_the_app() {
    let r = rig();
    let (conn, _) = r.attached();
    let blocked = ["Network.getAllCookies", "Network.getCookies", "Storage.getCookies", "Target.createTarget", "Page.navigate", "Browser.close", "DOM.setFileInputFiles", "Fetch.enable"];
    for (i, m) in blocked.iter().enumerate() {
        r.call(conn, 10 + i as i64, m, Some("S1"), json!({}));
        let a = r.hear_msg();
        assert_eq!(a["id"].as_i64(), Some(10 + i as i64));
        assert!(a["error"]["message"].as_str().unwrap().starts_with("blocked by lend proxy"), "{a}");
    }
    assert_eq!(r.app.seen.lock().as_slice(), ["Target.attachToTarget", "Runtime.enable", "Runtime.evaluate"], "only the proxy's own enable and probe");
    let journal = r.hub.journal("L1");
    assert_eq!(journal.len(), blocked.len());
    assert!(journal[0].starts_with("blocked: Network.getAllCookies"));
}

#[test]
fn stop_in_the_middle_of_a_call_cuts_the_bot_off_and_the_late_answer_goes_nowhere() {
    let r = rig();
    let (conn, token) = r.attached();
    r.app.hold.store(true, Ordering::SeqCst);
    r.call(conn, 2, "Runtime.evaluate", Some("S1"), json!({ "expression": "slow()" }));
    wait_for("the app has the call", || r.app.seen.lock().len() == 4);
    r.hub.stop_lend("L1");
    let f = r.hear();
    assert_eq!((f["t"].as_str(), f["why"].as_str()), (Some("close"), Some("stopped")));
    // the app answers late: nothing is passed on, and a new message of the old connection is ignored
    let late = r.app.held.lock().pop_front().unwrap();
    r.app.ready.lock().push_back(late);
    r.call(conn, 3, "Runtime.evaluate", Some("S1"), json!({}));
    assert!(r.silent());
    assert_eq!(r.app.seen.lock().len(), 4, "nothing new reached the app");
    // no token for this lend, and the old one opens nothing
    assert!(r.hub.mint("L1", "bot").is_none());
    r.open(2, &token);
    assert_eq!(r.hear()["why"], "token");
    assert_eq!(r.hub.open_connections(), 0);
}

#[test]
fn input_is_refused_while_the_person_holds_the_lease_but_reading_works() {
    let r = rig();
    let (conn, _) = r.attached();
    r.person.store(true, Ordering::SeqCst);
    r.call(conn, 2, "Input.dispatchMouseEvent", Some("S1"), json!({ "type": "mousePressed", "x": 1, "y": 2 }));
    let a = r.hear_msg();
    assert!(a["error"]["message"].as_str().unwrap().contains("LEASE_HELD_BY_PERSON"), "{a}");
    r.call(conn, 3, "Runtime.evaluate", Some("S1"), json!({}));
    assert_eq!(r.hear_msg()["id"], 3);
    r.person.store(false, Ordering::SeqCst);
    r.call(conn, 4, "Input.dispatchMouseEvent", Some("S1"), json!({ "type": "mousePressed", "x": 1, "y": 2 }));
    assert_eq!(r.hear_msg()["id"], 4);
}

#[test]
fn the_journal_lists_actions_not_reads_and_never_what_was_typed() {
    let r = rig();
    let (conn, token) = r.attached();
    r.call(conn, 2, "Runtime.evaluate", Some("S1"), json!({ "expression": "document.title" }));
    r.call(conn, 3, "Input.dispatchMouseEvent", Some("S1"), json!({ "type": "mousePressed", "x": 10.4, "y": 20.6 }));
    r.call(conn, 4, "Input.dispatchMouseEvent", Some("S1"), json!({ "type": "mouseReleased", "x": 10, "y": 20 }));
    r.call(conn, 5, "Input.insertText", Some("S1"), json!({ "text": "hunter2-secret" }));
    r.call(conn, 6, "Input.dispatchKeyEvent", Some("S1"), json!({ "type": "keyDown", "key": "p", "text": "p" }));
    for _ in 0..5 {
        r.hear_msg();
    }
    let journal = r.hub.journal("L1");
    assert_eq!(journal, ["clicked at 10, 21", "typed 14 characters", "pressed a key"]);
    assert!(!journal.join("|").contains("hunter2") && !journal.join("|").contains(&token));
}

#[test]
fn the_journal_keeps_the_last_200_lines() {
    let r = rig();
    let (conn, _) = r.attached();
    for i in 0..(MAX_JOURNAL as i64 + 20) {
        r.call(conn, 100 + i, "Page.navigate", Some("S1"), json!({}));
        r.hear_msg();
    }
    assert_eq!(r.hub.journal("L1").len(), MAX_JOURNAL);
}

#[test]
fn the_app_going_away_closes_the_connection() {
    let r = rig();
    let (conn, _) = r.attached();
    r.app.closed.store(true, Ordering::SeqCst);
    let f = r.hear();
    assert_eq!((f["t"].as_str(), f["conn"].as_u64(), f["why"].as_str()), (Some("close"), Some(conn), Some("app closed")));
}

#[test]
fn an_app_message_nobody_asked_for_is_not_passed_on() {
    let r = rig();
    let (conn, _) = r.attached();
    r.app.ready.lock().push_back(json!({ "method": "Browser.downloadWillBegin", "params": {} }).to_string());
    r.app.ready.lock().push_back(json!({ "id": 999, "result": {} }).to_string());
    r.app.ready.lock().push_back(json!({ "method": "Page.lifecycleEvent", "sessionId": "S1", "params": {} }).to_string());
    let a = r.hear_msg();
    assert_eq!(a["method"], "Page.lifecycleEvent");
    assert!(r.silent());
    let _ = conn;
}

fn context_event(session: &str, id: i64) -> String {
    json!({ "method": "Runtime.executionContextCreated", "sessionId": session, "params": { "context": { "id": id } } }).to_string()
}

#[test]
fn a_new_script_context_is_asked_about_node_before_the_bot_hears_of_it() {
    let r = rig();
    r.attached();
    r.app.ready.lock().push_back(context_event("S1", 7));
    let a = r.hear_msg();
    assert_eq!((a["method"].as_str(), a["params"]["context"]["id"].as_i64()), (Some("Runtime.executionContextCreated"), Some(7)));
    let probe: Value = serde_json::from_str(r.app.raw.lock().last().unwrap()).unwrap();
    assert_eq!((probe["method"].as_str(), probe["params"]["contextId"].as_i64(), probe["sessionId"].as_str()), (Some("Runtime.evaluate"), Some(7), Some("S1")));
    assert_eq!(probe["params"]["expression"], NODE_PROBE);
    assert!(r.silent(), "the answer to the probe is not the bot's");
}

#[test]
fn a_context_that_reaches_node_ends_the_connection_and_the_bot_never_hears_of_it() {
    let r = rig();
    r.attached();
    r.app.node.store(true, Ordering::SeqCst);
    r.app.ready.lock().push_back(context_event("S1", 8));
    let f = r.hear();
    assert_eq!((f["t"].as_str(), f["why"].as_str()), (Some("close"), Some("node")), "{f}");
    assert_eq!(r.hub.open_connections(), 0);
    assert!(r.hub.journal("L1").iter().any(|l| l.contains("reaches Node")));
}

#[test]
fn a_context_that_is_gone_before_the_probe_is_dropped_quietly() {
    let r = rig();
    r.attached();
    r.app.ready.lock().push_back(context_event("S1", 9));
    // the app answers its own way once: no such context
    r.app.hold.store(true, Ordering::SeqCst);
    wait_for("the probe was sent", || r.app.raw.lock().len() >= 4);
    let id = serde_json::from_str::<Value>(r.app.raw.lock().last().unwrap()).unwrap()["id"].clone();
    r.app.held.lock().clear();
    r.app.ready.lock().push_back(json!({ "id": id, "sessionId": "S1", "error": { "code": -32000, "message": "Cannot find context with specified id" } }).to_string());
    assert!(r.silent());
    assert_eq!(r.hub.open_connections(), 1);
}

#[test]
fn a_bot_message_with_one_of_the_proxy_s_own_ids_is_refused_and_never_reaches_the_app() {
    let r = rig();
    let (conn, _) = r.attached();
    r.call(conn, PROBE_ID_BASE + 5, "Runtime.evaluate", Some("S1"), json!({}));
    let a = r.hear_msg();
    assert!(a["error"]["message"].as_str().unwrap().contains("reserved id"), "{a}");
    assert_eq!(r.app.seen.lock().as_slice(), ["Target.attachToTarget", "Runtime.enable", "Runtime.evaluate"], "only the proxy's own enable and probe");
}

#[test]
fn a_forged_probe_answer_is_ignored_and_only_the_answer_in_the_right_session_counts() {
    let r = rig();
    r.attached();
    r.app.node.store(true, Ordering::SeqCst);
    r.app.hold.store(true, Ordering::SeqCst);
    r.app.ready.lock().push_back(context_event("S1", 11));
    wait_for("the probe was sent", || r.app.raw.lock().len() >= 4);
    let id = serde_json::from_str::<Value>(r.app.raw.lock().last().unwrap()).unwrap()["id"].as_i64().unwrap();
    assert!(id >= PROBE_ID_BASE);
    // right id, wrong (and no) session: a plain "no Node" that nothing asked for
    for answer in [json!({ "id": id, "sessionId": "S9", "result": { "result": { "value": false } } }), json!({ "id": id, "result": { "result": { "value": false } } })] {
        r.app.ready.lock().push_back(answer.to_string());
    }
    // a guess at the id
    r.app.ready.lock().push_back(json!({ "id": id + 1, "sessionId": "S1", "result": { "result": { "value": false } } }).to_string());
    assert!(r.silent(), "the bot hears of nothing");
    assert_eq!(r.hub.open_connections(), 1);
    // the real answer says Node: the connection ends
    r.app.ready.lock().push_back(json!({ "id": id, "sessionId": "S1", "result": { "result": { "value": true } } }).to_string());
    let f = r.hear();
    assert_eq!(f["why"].as_str(), Some("node"), "{f}");
}

#[test]
fn the_pipe_ending_stops_everything() {
    let r = rig();
    let (_, _) = r.attached();
    drop(r.to_host.clone());
    r.hub.shutdown();
    assert!(!r.hub.alive());
    assert!(r.pipe_stopped.load(Ordering::SeqCst), "the program's stdin is closed");
    assert_eq!(r.hub.open_connections(), 0);
}

#[test]
fn this_file_logs_nothing() {
    let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/potato/lend/web/proxy.rs")).unwrap();
    for bad in ["println!", "eprintln!", "log::", "tracing::", "dbg!"] {
        assert!(!src.contains(bad), "{bad}");
    }
}

#[test]
fn the_app_gets_the_parsed_message_so_a_duplicate_key_cannot_ride_along_and_a_gesture_is_never_asked_for() {
    let r = rig();
    let (conn, _) = r.attached();
    // two ids, and a gesture: the app sees one of each, and no gesture
    let raw = r#"{"id":2,"id":3,"method":"Runtime.evaluate","sessionId":"S1","params":{"expression":"1","userGesture":true}}"#;
    r.say(json!({ "t": "msg", "conn": conn, "data": raw }));
    let _ = r.hear_msg();
    let sent = r.app.raw.lock().last().cloned().unwrap();
    assert_eq!(sent.matches("\"id\"").count(), 1, "{sent}");
    let parsed: Value = serde_json::from_str(&sent).unwrap();
    assert_eq!(parsed["params"]["userGesture"], json!(false));
}

#[test]
fn only_the_events_the_page_tool_reads_reach_the_computer_and_the_network_ones_are_cut_down() {
    let r = rig();
    let (conn, _) = r.attached();
    let _ = conn;
    for e in [
        json!({ "method": "Network.requestWillBeSentExtraInfo", "sessionId": "S1", "params": { "requestId": "r", "headers": { "Cookie": "sid=SECRET" }, "associatedCookies": [] } }),
        json!({ "method": "Network.responseReceivedExtraInfo", "sessionId": "S1", "params": { "headers": { "Set-Cookie": "sid=SECRET" } } }),
        json!({ "method": "Network.requestWillBeSent", "sessionId": "S1", "params": { "requestId": "r1", "type": "XHR", "request": { "headers": { "Authorization": "Bearer SECRET" }, "postData": "password=SECRET" } } }),
        json!({ "method": "Runtime.consoleAPICalled", "sessionId": "S1", "params": { "args": [] } }),
    ] {
        r.app.ready.lock().push_back(e.to_string());
    }
    let heard = r.hear_msg();
    assert_eq!(heard["method"], "Network.requestWillBeSent");
    assert_eq!(heard["params"], json!({ "requestId": "r1", "type": "XHR" }));
    assert!(r.silent(), "the other events were dropped");
}

#[test]
fn a_token_opens_one_connection_and_is_then_used_up_and_it_remembers_its_bot() {
    let r = rig();
    let token = r.hub.mint("L1", "fish").unwrap();
    r.open(1, &token);
    r.call(1, 1, "Target.attachToTarget", None, json!({ "targetId": "P1", "flatten": true }));
    let _ = r.hear_msg();
    let _ = r.hear_msg(); // the page's context, once probed
    assert_eq!(r.hub.connection_bots(), vec!["fish".to_string()]);
    assert_eq!(r.hub.live_tokens(), 0, "the grant went when the connection opened");
    // a second client with the same token is refused, and the first one is not disturbed
    r.open(2, &token);
    let f = r.hear();
    assert_eq!((f["t"].as_str(), f["conn"].as_u64(), f["why"].as_str()), (Some("close"), Some(2), Some("token")));
    assert_eq!(r.hub.open_connections(), 1);
    // each call mints its own token, so the next call still works
    let next = r.hub.mint("L1", "fish").unwrap();
    assert_ne!(next, token);
    r.open(3, &next);
    r.call(3, 1, "Target.getTargets", None, json!({}));
    assert_eq!(r.hear_msg()["result"]["targetInfos"][0]["targetId"], "P1");
}

#[test]
fn a_journal_line_is_cut_to_80_characters() {
    let r = rig();
    let (conn, _) = r.attached();
    r.call(conn, 2, &"Made.Up".repeat(40), Some("S1"), json!({}));
    let _ = r.hear_msg();
    let line = r.hub.journal("L1").pop().unwrap();
    assert!(line.chars().count() <= 80, "{line}");
}

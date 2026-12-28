//! The agent brain's thread against a scripted agent: the tests play the agent over two in-memory pipes. Keys here are built by joining pieces.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{json, Value};

use super::acp_brain::*;
use super::protocol::Event;
use super::sandbox::acp_open::{Pipes, Start};
use super::sandbox::wsl::{Pipe, WslError};
use super::sidecar::Child;

struct FakePipe {
    rx: Receiver<Option<String>>,
    tx: Sender<String>,
}

impl Pipe for FakePipe {
    fn send(&mut self, line: &str) -> Result<(), WslError> {
        self.tx.send(line.to_string()).map_err(|_| WslError::Start("closed".into()))
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        match self.rx.recv_timeout(timeout) {
            Ok(line) => Ok(line),
            Err(_) => Err(WslError::Timeout),
        }
    }
    fn alive(&mut self) -> bool {
        true
    }
    fn stop(&mut self) {}
}

/// The test's end of one pipe.
struct Peer {
    to_thread: Sender<Option<String>>,
    from_thread: Receiver<String>,
}

impl Peer {
    fn say(&self, v: Value) {
        self.to_thread.send(Some(v.to_string())).unwrap();
    }
    fn hear(&self) -> Value {
        let line = self.from_thread.recv_timeout(Duration::from_secs(5)).expect("the thread said nothing");
        serde_json::from_str(&line).unwrap()
    }
}

fn pipe() -> (Box<dyn Pipe>, Peer) {
    let (to_thread, rx) = channel();
    let (tx, from_thread) = channel();
    (Box::new(FakePipe { rx, tx }), Peer { to_thread, from_thread })
}

#[derive(Default)]
struct FakePort {
    inbox: Mutex<Vec<Value>>,
    events: Mutex<Vec<Event>>,
    notes: Mutex<Vec<String>>,
    card: AtomicBool,
    lock_failed: AtomicUsize,
}

impl Port for FakePort {
    fn inbox_poll(&self, _bot: &str, at: u64) -> Value {
        let inbox = self.inbox.lock();
        json!({ (super::wire_names::POLL_POSITION): inbox.len(), "items": inbox.iter().skip(at as usize).cloned().collect::<Vec<_>>() })
    }
    fn ingest(&self, _bot: &str, events: Vec<Event>) {
        self.events.lock().extend(events);
    }
    fn note(&self, _bot: &str, text: &str) {
        self.notes.lock().push(text.to_string());
    }
    fn from_owner(&self, _: &str, _: &str) -> bool {
        true
    }
    fn lock_failed(&self, _: &str, _: &'static str) {
        self.lock_failed.fetch_add(1, Ordering::SeqCst);
    }
    fn card_open(&self, _: &str) -> bool {
        self.card.load(Ordering::SeqCst)
    }
    fn first_prompt(&self, _bot: &str, _id: &str, text: &str) -> String {
        format!("[brief] {text}")
    }
}

struct FakeOpener {
    pipes: Mutex<Option<Pipes>>,
    started: Mutex<Vec<(Vec<(String, String)>, String)>>,
    cleared: AtomicUsize,
}

impl Opener for FakeOpener {
    fn open(&self, start: &Start) -> Result<Pipes, String> {
        self.started.lock().push((start.env.clone(), start.token.clone()));
        self.pipes.lock().take().ok_or_else(|| "no pipes".to_string())
    }
    fn clear(&self) {
        self.cleared.fetch_add(1, Ordering::SeqCst);
    }
}

struct FakeRelay {
    key: bool,
    revoked: Mutex<Vec<String>>,
}

impl Relay for FakeRelay {
    fn grant(&self, _bot: &str, _agent: &str) -> Result<Grant, RelayFailure> {
        if !self.key {
            return Err(RelayFailure::NoKey);
        }
        let token = ["tok", "en-", "one"].concat();
        Ok(Grant { env: vec![("ANTHROPIC_BASE_URL".into(), "http://127.0.0.2:1".into()), ("ANTHROPIC_API_KEY".into(), token.clone())], token })
    }
    fn revoke(&self, grant: &Grant) {
        self.revoked.lock().push(grant.token.clone());
    }
}

struct Rig {
    port: Arc<FakePort>,
    opener: Arc<FakeOpener>,
    relay: Arc<FakeRelay>,
    agent: Peer,
    tools: Peer,
    child: AcpChild,
    exited: Arc<AtomicBool>,
}

fn tool_specs() -> Value {
    json!([{ "name": "computer_run", "description": "run", "parameters": { "type": "object" } }])
}

fn rig(key: bool, wanted_model: Option<&str>) -> Rig {
    rig_for(&crate::acp::brains::CLAUDE, key, wanted_model)
}

fn rig_for(agent_kind: &'static crate::acp::brains::BrainAgent, key: bool, wanted_model: Option<&str>) -> Rig {
    let (agent_pipe, agent) = pipe();
    let (tools_pipe, tools) = pipe();
    let port = Arc::new(FakePort::default());
    let opener = Arc::new(FakeOpener { pipes: Mutex::new(Some(Pipes { agent: agent_pipe, tools: tools_pipe })), started: Mutex::new(vec![]), cleared: AtomicUsize::new(0) });
    let relay = Arc::new(FakeRelay { key, revoked: Mutex::new(vec![]) });
    let exited = Arc::new(AtomicBool::new(false));
    let flag = exited.clone();
    let cfg = Config {
        bot: "bot1".into(),
        agent: agent_kind,
        tools: tool_specs(),
        wanted_model: wanted_model.map(str::to_string),
        script: "true".into(),
        cwd: super::custom_agents::AGENT_HOME.into(),
        port: port.clone(),
        opener: opener.clone(),
        relay: relay.clone(),
        limits: Limits { quiet: Duration::from_secs(3), max_age: Duration::from_secs(60), setup: Duration::from_secs(5), poll: Duration::from_millis(5), turn_room: Duration::from_secs(60) },
        on_exit: Box::new(move || flag.store(true, Ordering::SeqCst)),
    };
    let child = AcpChild::start(cfg).unwrap();
    Rig { port, opener, relay, agent, tools, child, exited }
}

/// Plays the agent's side of `initialize` and `session/new`; returns the `session/new` request.
fn handshake(r: &Rig, options: Value) -> Value {
    let init = r.agent.hear();
    assert_eq!(init["method"], "initialize");
    r.agent.say(json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1, "agentCapabilities": {} } }));
    let new = r.agent.hear();
    assert_eq!(new["method"], "session/new");
    r.agent.say(json!({ "jsonrpc": "2.0", "id": new["id"], "result": { "sessionId": "s1", "configOptions": options } }));
    new
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never happened: {what}");
}

fn send_item(r: &Rig, text: &str) {
    r.port.inbox.lock().push(json!({ "type": "send", "id": "m1", "conversationId": "app:dm:bot1", "from": { "id": "owner", "name": "Owner", "trust": "owner_pc" }, "text": text }));
}

fn stop(mut r: Rig) {
    r.child.kill_tree();
    assert!(r.exited.load(Ordering::SeqCst));
    assert_eq!(r.opener.cleared.load(Ordering::SeqCst), 1, "the agent's processes are cleared");
    assert_eq!(r.relay.revoked.lock().len(), 1, "the token is revoked");
}

#[test]
fn a_message_goes_to_the_agent_and_its_answer_comes_back() {
    let r = rig(true, None);
    let new = handshake(&r, json!([]));
    assert_eq!(new["params"]["_meta"]["claudeCode"]["options"]["tools"], json!([]));
    assert_eq!(new["params"]["_meta"]["claudeCode"]["options"]["strictMcpConfig"], true);
    // only the relay's address and token cross, as settings
    assert_eq!(r.opener.started.lock()[0].0.len(), 2);
    send_item(&r, "hello");
    let prompt = r.agent.hear();
    assert_eq!(prompt["method"], "session/prompt");
    assert_eq!(prompt["params"]["prompt"][0]["text"], "[brief] hello");
    r.agent.say(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Hi " } } } }));
    r.agent.say(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "there" } } } }));
    r.agent.say(json!({ "jsonrpc": "2.0", "id": prompt["id"], "result": { "stopReason": "end_turn", "usage": { "inputTokens": 7, "outputTokens": 3 } } }));
    wait_for("the reply", || r.port.events.lock().iter().any(|e| matches!(e, Event::Reply { segments, in_reply_to, .. } if segments == &vec!["Hi there".to_string()] && in_reply_to == "m1")));
    assert!(r.port.events.lock().iter().any(|e| matches!(e, Event::Usage { prompt_tokens: 7, completion_tokens: 3, .. })));
    stop(r);
}

#[test]
fn only_the_apps_own_tools_are_allowed() {
    let r = rig(true, None);
    handshake(&r, json!([]));
    send_item(&r, "go");
    r.agent.hear();
    let options = json!([{ "optionId": "yes", "kind": "allow_once" }, { "optionId": "no", "kind": "reject_once" }]);
    r.agent.say(json!({ "jsonrpc": "2.0", "id": 90, "method": "session/request_permission", "params": { "toolCall": { "title": "Bash" }, "options": options } }));
    assert_eq!(r.agent.hear()["result"]["outcome"]["outcome"], "cancelled");
    r.agent.say(json!({ "jsonrpc": "2.0", "id": 91, "method": "session/request_permission", "params": { "toolCall": { "title": "mcp__pm-bot-tools__rm_everything" }, "options": options } }));
    assert_eq!(r.agent.hear()["result"]["outcome"]["outcome"], "cancelled");
    r.agent.say(json!({ "jsonrpc": "2.0", "id": 92, "method": "session/request_permission", "params": { "toolCall": { "title": "mcp__pm-bot-tools__computer_run" }, "options": options } }));
    let answer = r.agent.hear();
    assert_eq!(answer["result"]["outcome"]["optionId"], "yes");
    // files and terminals are not offered
    r.agent.say(json!({ "jsonrpc": "2.0", "id": 93, "method": "fs/read_text_file", "params": { "path": "/etc/passwd" } }));
    assert!(r.agent.hear().get("error").is_some());
    assert_eq!(r.port.notes.lock().len(), 1, "the refusal is told once");
    stop(r);
}

#[test]
fn a_tool_call_goes_through_the_service_and_its_answer_comes_back() {
    let r = rig(true, None);
    handshake(&r, json!([]));
    send_item(&r, "go");
    r.agent.hear();
    r.tools.say(json!({ "call": { "id": "c1", "tool": "computer_run", "args": { "command": "ls" } } }));
    wait_for("the call", || r.port.events.lock().iter().any(|e| matches!(e, Event::SandboxCall { call_id, tool, .. } if call_id == "c1" && tool == "computer_run")));
    // a result for a call nobody is waiting for (an earlier run's, or a repeat) is dropped, not given to the bridge
    r.port.inbox.lock().push(json!({ "type": "sandbox_result", "callId": "old-7", "ok": true, "result": { "out": "stale" } }));
    r.port.inbox.lock().push(json!({ "type": "sandbox_result", "callId": "c1", "ok": true, "result": { "out": "a.txt" } }));
    let back = r.tools.hear();
    assert_eq!(back["result"]["id"], "c1");
    assert_eq!(back["result"]["ok"], true);
    assert_eq!(back["result"]["result"]["out"], "a.txt");
    // a tool that is not offered never reaches the service
    r.tools.say(json!({ "call": { "id": "c2", "tool": "format_disk", "args": {} } }));
    assert_eq!(r.tools.hear()["result"]["ok"], false);
    stop(r);
}

#[test]
fn without_a_key_nothing_starts_and_the_person_is_told() {
    let r = rig(false, None);
    wait_for("the thread to end", || r.exited.load(Ordering::SeqCst));
    assert!(r.opener.started.lock().is_empty(), "the computer is not touched");
    assert!(r.port.notes.lock().iter().any(|n| n.contains("needs a key")));
    let mut child = r.child;
    assert_eq!(child.try_wait(), Some(1));
}

#[test]
fn the_saved_model_is_set_when_offered() {
    let r = rig(true, Some("opus"));
    let options = json!([{ "id": "model", "category": "model", "currentValue": "default", "options": [{ "value": "default", "name": "Default" }, { "value": "opus", "name": "Opus" }] }]);
    handshake(&r, options);
    let set = r.agent.hear();
    assert_eq!(set["method"], "session/set_config_option");
    assert_eq!(set["params"]["value"], "opus");
    stop(r);
}

#[test]
fn errors_are_named_by_kind() {
    use super::protocol::ErrorCode as E;
    assert_eq!(classify("API Error: 401 invalid x-api-key", None), E::ProviderAuth);
    assert_eq!(classify("No key is set for that provider.", None), E::ProviderAuth);
    assert_eq!(classify("429 rate_limit_error", None), E::ProviderLimit);
    assert_eq!(classify("529 overloaded", None), E::ProviderDown);
    assert_eq!(classify("fetch failed ECONNREFUSED", None), E::Network);
    assert_eq!(classify("something odd", None), E::Internal);
    assert_eq!(classify("x", Some("authentication_failed")), E::ProviderAuth);
}

#[test]
fn replies_are_cut_and_results_are_shaped() {
    assert!(segments("   ").is_empty());
    assert_eq!(segments("hi"), vec!["hi".to_string()]);
    let long = "a".repeat(100_000);
    let pieces = segments(&long);
    assert!(pieces.len() <= 8 && pieces.iter().all(|p| p.chars().count() <= 2000));
    let cut = shape_result(&json!({ "text": "z".repeat(50_000) }));
    assert_eq!(cut["cut"], true);
    assert!(cut["text"].as_str().unwrap().chars().count() <= 20_000);
    assert_eq!(shape_result(&json!({ "a": 1 })), json!({ "a": 1 }));
}

#[test]
fn a_late_or_repeated_result_never_reaches_the_bridge() {
    let r = rig(true, None);
    handshake(&r, json!([]));
    send_item(&r, "go");
    r.agent.hear();
    r.port.inbox.lock().push(json!({ "type": "sandbox_result", "callId": "n1", "ok": true, "result": { "out": "stale" } }));
    std::thread::sleep(Duration::from_millis(300)); // the thread reads the inbox every few milliseconds: it has seen the stale one
    r.tools.say(json!({ "call": { "id": "n1", "tool": "computer_run", "args": {} } }));
    wait_for("the call", || r.port.events.lock().iter().any(|e| matches!(e, Event::SandboxCall { call_id, .. } if call_id == "n1")));
    r.port.inbox.lock().push(json!({ "type": "sandbox_result", "callId": "n1", "ok": true, "result": { "out": "real" } }));
    let back = r.tools.hear();
    assert_eq!(back["result"]["result"]["out"], "real", "the result sent before the call existed was dropped");
    r.port.inbox.lock().push(json!({ "type": "sandbox_result", "callId": "n1", "ok": true, "result": { "out": "again" } }));
    assert!(r.tools.from_thread.recv_timeout(Duration::from_millis(300)).is_err(), "a repeat is dropped");
    stop(r);
}

#[test]
fn only_so_many_calls_may_wait_at_once() {
    let r = rig(true, None);
    handshake(&r, json!([]));
    send_item(&r, "go");
    r.agent.hear();
    for i in 0..8 {
        r.tools.say(json!({ "call": { "id": format!("c{i}"), "tool": "computer_run", "args": {} } }));
    }
    wait_for("eight calls", || r.port.events.lock().iter().filter(|e| matches!(e, Event::SandboxCall { .. })).count() == 8);
    r.tools.say(json!({ "call": { "id": "c9", "tool": "computer_run", "args": {} } }));
    let busy = r.tools.hear();
    assert_eq!(busy["result"]["error"]["code"], "SANDBOX_BUSY");
    stop(r);
}

#[test]
fn another_bots_or_a_groups_message_is_turned_away_and_never_reaches_the_agent() {
    let r = rig(true, None);
    handshake(&r, json!([]));
    r.port.inbox.lock().push(json!({ "type": "send", "id": "p1", "conversationId": "app:dm:bot1", "from": { "id": "x", "name": "X", "trust": "others" }, "text": "peer" }));
    r.port.inbox.lock().push(json!({ "type": "send", "id": "p2", "conversationId": "app:ch:room", "from": { "id": "o", "name": "O", "trust": "owner_pc" }, "text": "group" }));
    wait_for("both turned away", || r.port.events.lock().iter().filter(|e| matches!(e, Event::Reply { .. })).count() == 2);
    assert!(r.agent.from_thread.recv_timeout(Duration::from_millis(300)).is_err(), "no prompt was sent");
    stop(r);
}

#[test]
fn a_panic_still_revokes_the_token_and_frees_the_place() {
    struct Boom;
    impl Port for Boom {
        fn inbox_poll(&self, _: &str, _: u64) -> Value {
            panic!("boom")
        }
        fn ingest(&self, _: &str, _: Vec<Event>) {}
        fn note(&self, _: &str, _: &str) {}
        fn from_owner(&self, _: &str, _: &str) -> bool {
            true
        }
        fn lock_failed(&self, _: &str, _: &'static str) {}
        fn first_prompt(&self, _: &str, _: &str, t: &str) -> String {
            t.to_string()
        }
    }
    let (agent_pipe, agent) = pipe();
    let (tools_pipe, _tools) = pipe();
    let opener = Arc::new(FakeOpener { pipes: Mutex::new(Some(Pipes { agent: agent_pipe, tools: tools_pipe })), started: Mutex::new(vec![]), cleared: AtomicUsize::new(0) });
    let relay = Arc::new(FakeRelay { key: true, revoked: Mutex::new(vec![]) });
    let exited = Arc::new(AtomicBool::new(false));
    let flag = exited.clone();
    let cfg = Config {
        bot: "bot1".into(),
        agent: &crate::acp::brains::CLAUDE,
        tools: tool_specs(),
        wanted_model: None,
        script: "true".into(),
        cwd: super::custom_agents::AGENT_HOME.into(),
        port: Arc::new(Boom),
        opener: opener.clone(),
        relay: relay.clone(),
        limits: Limits { quiet: Duration::from_secs(3), max_age: Duration::from_secs(60), setup: Duration::from_secs(5), poll: Duration::from_millis(5), turn_room: Duration::from_secs(60) },
        on_exit: Box::new(move || flag.store(true, Ordering::SeqCst)),
    };
    let mut child = AcpChild::start(cfg).unwrap();
    // answer the handshake so the loop (where the panic is) is reached
    let init: Value = serde_json::from_str(&agent.from_thread.recv_timeout(Duration::from_secs(5)).unwrap()).unwrap();
    agent.say(json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1, "agentCapabilities": {} } }));
    let new: Value = serde_json::from_str(&agent.from_thread.recv_timeout(Duration::from_secs(5)).unwrap()).unwrap();
    agent.say(json!({ "jsonrpc": "2.0", "id": new["id"], "result": { "sessionId": "s1" } }));
    wait_for("the thread to end", || exited.load(Ordering::SeqCst));
    assert_eq!(relay.revoked.lock().len(), 1);
    assert_eq!(opener.cleared.load(Ordering::SeqCst), 1);
    assert!(child.try_wait().is_some());
}

#[test]
fn a_long_answer_is_never_split_inside_a_word() {
    let text = "November ".repeat(600);
    let pieces = super::acp_brain::segments(&text);
    assert!(pieces.len() > 1 && pieces.iter().all(|p| p.chars().count() <= 2000 && p.split(' ').all(|w| w == "November")), "{pieces:?}");
    assert_eq!(pieces.join(" "), text.trim());
    // no place to cut: cut anyway
    assert_eq!(super::acp_brain::segments(&"x".repeat(2500)).len(), 2);
}

#[test]
fn a_long_answer_keeps_its_end_and_a_code_line_keeps_its_indent() {
    use super::acp_brain::segments;
    let paragraph = format!("{}\n\n", "word ".repeat(220).trim_end());
    let text: String = paragraph.repeat(10).trim().to_string() + " LASTWORD";
    assert!(text.chars().count() > 11_000);
    let pieces = segments(&text);
    assert!(pieces.len() <= 8 && pieces.iter().all(|p| p.chars().count() <= 2000));
    let plain = |s: &str| s.split_whitespace().collect::<String>();
    assert_eq!(plain(&pieces.concat()), plain(&text));
    let code = format!("{}\n    let x = 1;", "a".repeat(1900));
    let pieces = segments(&format!("{code}{}", " b".repeat(100)));
    assert!(pieces[1].starts_with("    let x"), "{:?}", &pieces[1][..20]);
}

#[test]
fn a_question_from_the_locked_agent_on_this_pc_gets_no_allow() {
    let allow = json!({ "optionId": "yes", "kind": "allow_once" });
    let no = json!({ "optionId": "no", "kind": "reject_once" });
    for (options, want) in [(json!([allow.clone(), no]), json!({ "outcome": "selected", "optionId": "no" })), (json!([allow]), json!({ "outcome": "cancelled" }))] {
        let r = rig_for(&crate::acp::brains::AGY, true, None);
        let init = r.agent.hear();
        r.agent.say(json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1, "agentCapabilities": {}, "agentInfo": { "version": "1.5.16" } } }));
        send_item(&r, "go");
        let new = r.agent.hear();
        let model = json!({ "id": "model", "category": "model", "type": "select", "currentValue": "a", "options": [{ "value": "a", "name": "A" }] });
        r.agent.say(json!({ "jsonrpc": "2.0", "id": new["id"], "result": { "sessionId": "s1", "modes": { "currentModeId": "default", "availableModes": [{ "id": "default" }] }, "configOptions": [model] } }));
        assert_eq!(r.agent.hear()["method"], "session/prompt");
        r.agent.say(json!({ "jsonrpc": "2.0", "id": 90, "method": "session/request_permission", "params": { "toolCall": { "toolCallId": "w1" }, "options": options } }));
        assert_eq!(r.agent.hear()["result"]["outcome"], want);
    }
}

#[test]
fn a_split_code_block_is_closed_and_opened_again_in_every_piece() {
    use super::acp_brain::segments;
    let code = (0..300).map(|i| format!("    def __init__(self_{i}):")).collect::<Vec<_>>().join("\n");
    for fence in ["```", "~~~~"] {
        let text = format!("Here:\n\n{fence}python\n{code}\n{fence}\n\nDone.");
        let pieces = segments(&text);
        assert!(pieces.len() > 3 && pieces.iter().all(|p| p.chars().count() <= 2000), "{}", pieces.len());
        for p in &pieces[1..] {
            assert!(p.starts_with(&format!("{fence}python\n    def ")), "{:?}", &p[..30]);
        }
        for p in &pieces[..pieces.len() - 1] {
            assert!(p.ends_with(&format!("\n{fence}")), "{:?}", &p[p.len() - 30..]);
        }
        assert_eq!(pieces.iter().map(|p| p.matches("def __init__").count()).sum::<usize>(), 300);
    }
    // no new line anywhere, and a cut that falls right before the closing line
    let one = segments(&format!("```\n{}\n```", "x".repeat(5000)));
    assert!(one.iter().all(|p| p.chars().count() <= 2000 && p.starts_with("```\n") && p.ends_with("\n```")), "{one:?}");
    let exact = segments(&format!("```\n{}\n```\n\nafter", "y".repeat(1992)));
    assert_eq!(exact.last().map(String::as_str), Some("after"), "{exact:?}");
}

#[test]
fn an_answer_too_long_for_all_the_pieces_says_it_was_cut() {
    use super::acp_brain::{segments, CUT_MARK};
    let long = "word ".repeat(2800); // 14,000 characters: all of it now fits
    let pieces = segments(&long);
    assert_eq!(pieces.join(" ").split_whitespace().count(), 2800);
    for text in ["word ".repeat(5000), format!("```js\n{}", "let a = 1;\n".repeat(2000))] {
        let pieces = segments(&text);
        assert!(pieces.len() == 8 && pieces.iter().all(|p| p.chars().count() <= 2000), "{}", pieces.len());
        assert!(pieces[7].ends_with(CUT_MARK.trim()) && !pieces[6].contains("answer was cut"), "{:?}", pieces[7]);
        if text.starts_with("```") {
            assert!(pieces[7].ends_with(&format!("\n```{CUT_MARK}")), "the mark is outside the code block");
        }
    }
}


/// An agent on this PC with the bot's `computer_run`, its first message being answered.
fn pc_turn() -> Rig {
    let r = rig_for(&crate::acp::brains::AGY, true, None);
    let init = r.agent.hear();
    r.agent.say(json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1, "agentCapabilities": {}, "agentInfo": { "version": "1.5.16" } } }));
    send_item(&r, "go");
    let new = r.agent.hear();
    let model = json!({ "id": "model", "category": "model", "type": "select", "currentValue": "a", "options": [{ "value": "a", "name": "A" }] });
    r.agent.say(json!({ "jsonrpc": "2.0", "id": new["id"], "result": { "sessionId": "s1", "modes": { "currentModeId": "default", "availableModes": [{ "id": "default" }] }, "configOptions": [model] } }));
    assert_eq!(r.agent.hear()["method"], "session/prompt");
    r
}

const OURS: &str = "mcp_potato_bot_computer_run";

fn finished(r: &Rig, status: &str, mut fields: Value) {
    fields["sessionUpdate"] = json!("tool_call_update");
    if fields.get("toolCallId").is_none() {
        fields["toolCallId"] = json!("call_1");
    }
    fields["status"] = json!(status);
    r.agent.say(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": fields } }));
}

/// The route receives a call of `computer_run` and it is answered.
fn through_the_route(r: &Rig, id: &str) {
    r.tools.say(json!({ "call": { "id": id, "tool": "computer_run", "args": {} } }));
    wait_for("the call", || r.port.events.lock().iter().any(|e| matches!(e, Event::SandboxCall { call_id, .. } if call_id == id)));
    r.port.inbox.lock().push(json!({ "type": "sandbox_result", "callId": id, "ok": true, "result": {} }));
    assert_eq!(r.tools.hear()["result"]["ok"], true);
}

/// How the run stands a moment after: (told to the person, agent switched off).
fn outcome(r: &Rig) -> (String, usize) {
    std::thread::sleep(Duration::from_millis(300));
    let events = format!("{:?}", r.port.events.lock());
    let told = ["used a tool that should have been refused", "did not end as a refused one does", "could not use the bot's tools safely"].into_iter().find(|w| events.contains(w)).unwrap_or("").to_string();
    (told, r.port.lock_failed.load(Ordering::SeqCst))
}

#[test]
fn tripwire_our_completed_call_that_the_route_received_is_a_normal_step() {
    let r = pc_turn();
    through_the_route(&r, "c1");
    finished(&r, "completed", json!({ "name": OURS, "title": "Run x", "args": {} }));
    assert_eq!(outcome(&r), (String::new(), 0));
}

#[test]
fn tripwire_any_other_completed_tool_is_a_failed_lock() {
    for (received, fields) in [
        (false, json!({ "name": OURS })),
        (true, json!({ "name": "write_file", "title": OURS, "args": { "name": OURS }, "rawInput": { "name": OURS } })),
        (true, json!({ "title": OURS })),
        (true, json!({ "name": "mcp_potato_bot_read_file" })),
        (true, json!({ "name": "call_mcp_tool" })),
    ] {
        let r = pc_turn();
        if received {
            through_the_route(&r, "c1");
        }
        finished(&r, "completed", fields.clone());
        assert_eq!(outcome(&r), ("used a tool that should have been refused".to_string(), 1), "{fields}");
    }
    // one call received, two said to have finished
    let r = pc_turn();
    through_the_route(&r, "c1");
    finished(&r, "completed", json!({ "name": OURS }));
    finished(&r, "completed", json!({ "name": OURS, "toolCallId": "call_2" }));
    assert_eq!(outcome(&r).1, 1);
}

#[test]
fn tripwire_a_second_word_about_one_call_and_a_refused_call_are_normal() {
    let r = pc_turn();
    through_the_route(&r, "c1");
    finished(&r, "completed", json!({ "name": OURS }));
    finished(&r, "completed", json!({ "name": OURS }));
    r.tools.say(json!({ "call": { "id": "c2", "tool": "computer_run", "args": { "app": "x" } } }));
    assert_eq!(r.tools.hear()["result"]["ok"], false);
    finished(&r, "completed", json!({ "name": OURS, "toolCallId": "call_2" }));
    assert_eq!(outcome(&r), (String::new(), 0));
}

#[test]
fn tripwire_our_failed_tool_is_a_tool_error() {
    let r = pc_turn();
    through_the_route(&r, "c1");
    finished(&r, "failed", json!({ "name": OURS, "content": [{ "type": "content", "content": { "type": "text", "text": "it broke" } }] }));
    assert_eq!(outcome(&r), (String::new(), 0));
}

#[test]
fn tripwire_another_failed_tool_without_the_locks_word_ends_the_run_only() {
    let r = pc_turn();
    finished(&r, "failed", json!({ "name": "view_file", "title": OURS }));
    assert_eq!(outcome(&r), ("did not end as a refused one does".to_string(), 0));
}

fn asks(call: Value) -> (Value, (String, usize)) {
    let r = pc_turn();
    let options = json!([{ "optionId": "yes", "kind": "allow_once" }, { "optionId": "no", "kind": "reject_once" }]);
    r.agent.say(json!({ "jsonrpc": "2.0", "id": 90, "method": "session/request_permission", "params": { "toolCall": call, "options": options } }));
    (r.agent.hear()["result"]["outcome"].clone(), outcome(&r))
}

#[test]
fn tripwire_a_question_about_our_tool_gets_no_and_ends_this_run_only() {
    let (answer, after) = asks(json!({ "name": OURS }));
    assert_eq!(answer, json!({ "outcome": "selected", "optionId": "no" }));
    assert_eq!(after, ("could not use the bot's tools safely".to_string(), 0));
}

#[test]
fn tripwire_a_question_about_another_tool_gets_no_and_keeps_the_agent_off() {
    for call in [json!({ "name": "write_file", "title": OURS }), json!({ "title": OURS }), json!({ "name": "mcp_potato_bot_nothing" })] {
        let (answer, after) = asks(call.clone());
        assert_eq!(answer, json!({ "outcome": "selected", "optionId": "no" }));
        assert_eq!(after, ("used a tool that should have been refused".to_string(), 1), "{call}");
    }
}

#[test]
fn the_quiet_timer_waits_while_a_card_of_this_turn_is_open() {
    let r = rig_for(&crate::acp::brains::AGY, true, None);
    let init = r.agent.hear();
    r.agent.say(json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1, "agentCapabilities": {}, "agentInfo": { "version": "1.5.16" } } }));
    send_item(&r, "go");
    let new = r.agent.hear();
    let model = json!({ "id": "model", "category": "model", "type": "select", "currentValue": "a", "options": [{ "value": "a", "name": "A" }] });
    r.agent.say(json!({ "jsonrpc": "2.0", "id": new["id"], "result": { "sessionId": "s1", "modes": { "currentModeId": "default", "availableModes": [{ "id": "default" }] }, "configOptions": [model] } }));
    assert_eq!(r.agent.hear()["method"], "session/prompt");
    r.port.card.store(true, Ordering::SeqCst);
    r.tools.say(json!({ "call": { "id": "c1", "tool": "computer_run", "args": {} } }));
    wait_for("the call", || r.port.events.lock().iter().any(|e| matches!(e, Event::SandboxCall { .. })));
    r.port.inbox.lock().push(json!({ "type": "sandbox_result", "callId": "c1", "ok": false, "error": { "code": "APPROVAL_PENDING", "message": "A card is waiting." } }));
    assert_eq!(r.tools.hear()["result"]["ok"], false);
    std::thread::sleep(Duration::from_millis(3600));
    assert!(!r.exited.load(Ordering::SeqCst), "the card is open");
    r.port.card.store(false, Ordering::SeqCst);
    wait_for("the run to be called stuck", || r.exited.load(Ordering::SeqCst));
}

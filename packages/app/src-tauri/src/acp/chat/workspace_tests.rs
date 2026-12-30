//! A4: a chat session is a saved conversation (restart, hand-over to a terminal and back), its settings, and what an
//! agent can do to it through the agent tools. Fake agent, real processes and pipes; no real agent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{json, Value};

use super::start::start;
use super::surface::{self, intercept};
use super::{get, on_pane_closed, AcpChat, AgentAnswerError, QuietHost, SendError, StartDeps, StartRequest};
use crate::acp::config::{AgentConfig, HostEnv};
use crate::acp::conversations::{AgentSource, Conversations};
use crate::acp::fake_agent;
use crate::acp::handover::{PaneActivity, PaneHost, TerminalStart};
use crate::acp::record::{LastState, RecordStore};
use crate::acp::supervisor::{Supervisor, SupervisorConfig};
use crate::audit::Who;
use crate::pty::PaneRegistry;
use crate::session_chat::PushedSource;

struct Env {
    root: PathBuf,
}

impl HostEnv for Env {
    fn var(&self, name: &str) -> Option<std::ffi::OsString> {
        std::env::var_os(name)
    }
    fn which(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn adapters_dir(&self) -> PathBuf {
        self.root.join("adapters")
    }
    fn homes_dir(&self) -> PathBuf {
        self.root.join("homes")
    }
}

struct Agents(BTreeMap<String, Arc<AgentConfig>>);

impl AgentSource for Agents {
    fn config(&self, agent: &str) -> Option<Arc<AgentConfig>> {
        self.0.get(agent).cloned()
    }
}

/// Terminal panes that exist only as a table.
#[derive(Default)]
struct Panes {
    state: Mutex<BTreeMap<String, PaneActivity>>,
    started: Mutex<Vec<TerminalStart>>,
}

impl PaneHost for Panes {
    fn start(&self, start: &TerminalStart) -> Result<String, String> {
        let mut state = self.state.lock();
        let id = format!("term-{}", state.len() + 1);
        state.insert(id.clone(), PaneActivity::Idle);
        self.started.lock().push(start.clone());
        Ok(id)
    }
    fn activity(&self, pane_id: &str) -> PaneActivity {
        self.state.lock().get(pane_id).copied().unwrap_or(PaneActivity::Gone)
    }
    fn stop(&self, pane_id: &str) -> Result<(), String> {
        self.state.lock().insert(pane_id.to_string(), PaneActivity::Gone);
        Ok(())
    }
}

struct Rig {
    dir: PathBuf,
    opts: String,
    conversations: Conversations,
    deps: StartDeps,
    chat: Arc<AcpChat>,
    panes: Panes,
}

fn agents(opts: &str, dir: &Path) -> Arc<Agents> {
    let mut cfg = fake_agent::agent_config(opts, &dir.join("agent-sessions"));
    cfg.resume_command = vec!["resume".into(), "{session}".into()];
    // the shipped Claude table's own lists
    let claude = crate::acp::config::find_builtin("claude").expect("shipped");
    cfg.refused_bot_modes = claude.refused_bot_modes.clone();
    cfg.refused_bot_options = claude.refused_bot_options.clone();
    cfg.asking_mode = claude.asking_mode.clone();
    Arc::new(Agents(BTreeMap::from([("fake".to_string(), Arc::new(cfg))])))
}

fn conversations_in(dir: &Path, opts: &str) -> Conversations {
    let env: Arc<dyn HostEnv> = Arc::new(Env { root: dir.to_path_buf() });
    Conversations::new(RecordStore::at(dir.join("conversations.json")), Arc::new(Supervisor::new(SupervisorConfig::default())), env, agents(opts, dir))
}

fn deps_for(dir: &Path, conversations: &Conversations) -> StartDeps {
    StartDeps { registry: Arc::new(Mutex::new(PaneRegistry::new())), host: Arc::new(QuietHost), env: Arc::new(Env { root: dir.to_path_buf() }), conversations: Some(conversations.clone()) }
}

impl Rig {
    fn new(opts: &str) -> Rig {
        let dir = std::env::temp_dir().join(format!("pm-acp-ws-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let conversations = conversations_in(&dir, opts);
        let deps = deps_for(&dir, &conversations);
        let cfg = agents(opts, &dir).0["fake"].as_ref().clone();
        let chat = start(&deps, cfg, StartRequest { agent_id: "fake".into(), folder: dir.clone(), explicit: true }).expect("the fake agent starts");
        Rig { dir, opts: opts.to_string(), conversations, deps, chat, panes: Panes::default() }
    }

    fn id(&self) -> String {
        self.chat.pane_id().to_string()
    }

    fn say(&self, text: &str) {
        self.chat.send(text).unwrap_or_else(|e| panic!("send {text:?}: {e:?}"));
        let turn = self.chat.session().snapshot().turn;
        assert!(wait_until(30, || self.chat.items().iter().any(|i| serde_json::to_value(i).unwrap()["id"] == format!("end:{turn}"))), "the turn did not end: {:#?}", self.ids());
    }

    fn ids(&self) -> Vec<String> {
        self.chat.items().iter().map(|i| i.id().to_string()).collect()
    }

    fn texts(&self) -> Vec<String> {
        self.chat.items().iter().filter_map(|i| serde_json::to_value(i).unwrap().get("text").and_then(Value::as_str).map(str::to_string)).collect()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // Not `on_pane_closed`: that would mark the record closed; the registry entry is gone with the test.
        self.chat.retire();
        let _ = self.opts.len();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait_until(secs: u64, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    condition()
}

fn wait_for_ask(chat: &AcpChat) -> (String, Vec<String>) {
    assert!(wait_until(30, || !chat.state()["permissions"].as_array().unwrap().is_empty()), "no permission question appeared");
    let state = chat.state();
    let first = &state["permissions"][0];
    let options = first["options"].as_array().unwrap().iter().map(|o| o["id"].as_str().unwrap().to_string()).collect();
    (first["questionId"].as_str().unwrap().to_string(), options)
}

#[test]
fn a_state_that_shows_a_permission_question_always_carries_its_card() {
    // The session knows about the question a moment before the chat has raised its card. A state read in between
    // showed the question with no card id and no options (the agents/followup route then handed out the ask id,
    // which cannot be answered).
    let dir = std::env::temp_dir().join(format!("pm-acp-ws-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let conversations = conversations_in(&dir, "");
    let deps = deps_for(&dir, &conversations);
    let cfg = agents("", &dir).0["fake"].as_ref().clone();
    let chat = start(&deps, cfg, StartRequest { agent_id: "fake".into(), folder: dir.clone(), explicit: true }).expect("the fake agent starts");
    chat.send("perm").expect("the turn starts");
    // A viewer reading as fast as it can sees the same thing.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let state = chat.state();
        if let Some(first) = state["permissions"].as_array().and_then(|p| p.first()) {
            assert!(first["questionId"].is_string() && first["options"].is_array(), "a read showed the question without its card: {state}");
            break;
        }
        assert!(Instant::now() < deadline, "no permission question appeared");
        std::hint::spin_loop();
    }
    chat.retire();
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the conversation behind the pane ---------------------------------------------------------------------------

#[test]
fn a_chat_session_is_a_saved_conversation_with_the_panes_id() {
    let rig = Rig::new("");
    let id = rig.id();
    let record = rig.conversations.record(&id).expect("the conversation is saved");
    assert_eq!((record.agent.as_str(), record.last_known_state), ("fake", LastState::Live));
    let state = rig.chat.state();
    assert_eq!(state["conversation"], json!(id));
    assert_eq!(state["inTerminal"], Value::Null);
    assert_eq!(state["agentAnswering"], json!(false), "people answer by default");
    assert!(rig.deps.registry.lock().get(&id).is_some(), "the pane is in the registry under the conversation's id");
    rig.say("stream 2");
    assert!(rig.conversations.record(&id).unwrap().session_id.is_some());
}

#[test]
fn closing_the_pane_ends_the_conversation_but_keeps_its_record() {
    let rig = Rig::new("");
    let id = rig.id();
    on_pane_closed(&id);
    assert!(get(&id).is_none());
    assert_eq!(rig.conversations.record(&id).unwrap().last_known_state, LastState::Closed);
    assert!(rig.conversations.open_ids().is_empty(), "a closed conversation is not brought back");
}

#[test]
fn a_failed_first_start_leaves_no_conversation_behind() {
    let dir = std::env::temp_dir().join(format!("pm-acp-ws-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let conversations = conversations_in(&dir, "auth=1");
    let deps = deps_for(&dir, &conversations);
    let cfg = agents("auth=1", &dir).0["fake"].as_ref().clone();
    let failed = start(&deps, cfg, StartRequest { agent_id: "fake".into(), folder: dir.clone(), explicit: true });
    assert!(failed.is_err());
    assert!(conversations.list().is_empty(), "{:?}", conversations.list());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- hand-over -------------------------------------------------------------------------------------------------

#[test]
fn open_in_terminal_pauses_the_chat_and_back_to_chat_rebuilds_it_from_the_agents_own_history() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.say("stream 2");
    assert!(rig.ids().iter().any(|i| i == "u1"), "{:?}", rig.ids());

    let handed = rig.conversations.open_in_terminal(&id, false, &rig.panes).expect("opens in a terminal");
    let state = rig.chat.state();
    assert_eq!(state["inTerminal"]["paneId"], json!(handed.pane_id));
    assert_eq!(rig.panes.started.lock()[0].extra_args, vec!["resume".to_string(), rig.conversations.record(&id).unwrap().session_id.unwrap()]);
    match rig.chat.send("hello") {
        Err(SendError::Refused(why)) => assert!(why.contains("terminal"), "{why}"),
        other => panic!("a chat that is open in a terminal takes no message: {other:?}"),
    }
    // The terminal's pane knows the conversation it holds.
    assert_eq!(rig.conversations.of_terminal(&handed.pane_id).map(|v| v.id), Some(id.clone()));

    let back = rig.conversations.back_to_chat(&id, false, &rig.panes).expect("back to chat");
    assert_eq!(back.how, "loaded");
    // The chat started over from the replay: the agent's history is in, the first live items are not (they came back as history).
    assert!(wait_until(30, || rig.texts().iter().any(|t| t == "earlier question")), "{:?}", rig.texts());
    assert!(!rig.ids().iter().any(|i| i == "u1"), "the old live items were dropped: {:?}", rig.ids());
    assert_eq!(rig.chat.state()["inTerminal"], Value::Null);
    rig.say("stream 1");
    assert!(rig.of_texts_contain("w0"));
}

impl Rig {
    fn of_texts_contain(&self, needle: &str) -> bool {
        self.texts().iter().any(|t| t.contains(needle))
    }
}

// ---- restart ----------------------------------------------------------------------------------------------------

#[test]
fn after_a_restart_reading_the_chat_starts_nothing_and_continue_loads_it() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.say("stream 2");
    assert!(rig.conversations.record(&id).unwrap().session_id.is_some());
    // The app ends: its sessions go; the records and the agent's own session files stay.
    rig.chat.retire();
    rig.conversations.forget_session(&id);
    // A chat saved by an older build has no journal: it is rebuilt from the agent's own session, as before.
    let _ = std::fs::remove_file(rig.conversations.journal_path(&id));

    let app = conversations_in(&rig.dir, &rig.opts);
    let report = app.restore_lazily(&rig.panes);
    assert_eq!(report.restored, vec![id.clone()]);
    let deps = deps_for(&rig.dir, &app);
    let panes = super::restore_panes(&deps);
    assert_eq!(panes, vec![id.clone()]);
    assert!(deps.registry.lock().get(&id).is_some(), "the chat is listed as a pane");

    let chat = get(&id).expect("the chat is back");
    assert!(chat.items().is_empty());
    assert!(!chat.session().is_live(), "nothing starts by itself");
    // A viewer reads it: nothing starts.
    for _ in 0..3 {
        let _ = chat.changes(None);
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!chat.session().is_live(), "reading starts nothing");
    assert_eq!(chat.state()["notStarted"], true, "the chat offers Continue");
    // Continue is the person's press: the adapter starts and loads the conversation.
    chat.restart().expect("continue");
    assert!(
        wait_until(30, || chat.items().iter().any(|i| matches!(i, crate::session_chat::ChatItem::User { text, .. } if text == "earlier question"))),
        "the history was not replayed into the chat"
    );
    // And the conversation goes on in the same session.
    chat.send("stream 1").expect("a message goes in");
    assert!(wait_until(30, || chat.items().iter().any(|i| serde_json::to_value(i).unwrap()["text"].as_str().is_some_and(|t| t.contains("w0")))));
    chat.retire();
    app.forget_session(&id);
}

#[test]
fn a_restored_chat_that_shows_its_history_does_not_get_it_again_from_the_agent() {
    let rig = Rig::new("");
    rig.say("stream 2");
    rig.chat.retire();
    let (app, chat) = next_run(&rig, "");
    let before: Vec<String> = chat.items().iter().map(|i| i.id().to_string()).collect();
    assert!(!before.is_empty());
    // an agent that replays its session as it restores it
    chat.session().replay_on_next_start();
    chat.restart().expect("continue");
    std::thread::sleep(Duration::from_millis(300));
    let after: Vec<String> = chat.items().iter().map(|i| i.id().to_string()).collect();
    assert!(!after.iter().any(|id| id.starts_with('h')), "the replayed copy was shown: {after:?}");
    chat.retire();
    app.forget_session(&rig.id());
}

#[test]
fn a_turn_that_fails_signed_out_gets_the_sign_in_card() {
    let rig = Rig::new("");
    rig.say("stream 1");
    rig.chat.send("expired").expect("the turn starts");
    assert!(wait_until(30, || rig.chat.sign_in_needed()), "no card: {:?}", rig.texts());
    assert_eq!(rig.chat.state()["signIn"]["needed"], true);
}

#[test]
fn potato_bot_off_stops_a_bot_chat_that_runs_and_leaves_a_stopped_one() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.say("stream 1");
    assert!(!rig.chat.is_running_bot_chat(), "a chat that is no bot's is left alone");
    rig.conversations.set_bot(&id, "nimbus");
    assert!(rig.chat.is_running_bot_chat());
    rig.chat.retire();
    let (app, chat) = next_run(&rig, "");
    assert!(!chat.is_running_bot_chat(), "restored and never started");
    chat.restart().expect("continue");
    assert!(chat.is_running_bot_chat());
    chat.retire();
    app.forget_session(&id);
}

#[test]
fn after_a_restart_a_message_sent_before_anyone_reads_the_chat_is_not_doubled_or_lost() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.say("stream 2");
    rig.chat.retire();
    rig.conversations.forget_session(&id);

    let app = conversations_in(&rig.dir, &rig.opts);
    app.restore_lazily(&rig.panes);
    let deps = deps_for(&rig.dir, &app);
    super::restore_panes(&deps);
    let chat = get(&id).expect("the chat is back");
    // The person types at once: the adapter starts for the message, loading the earlier conversation on the way.
    chat.send("stream 1").expect("a message goes in");
    assert!(wait_until(30, || chat.items().iter().any(|i| serde_json::to_value(i).unwrap()["kind"] == "turnEnd")));
    let users: Vec<String> = chat.items().iter().filter_map(|i| match i {
        crate::session_chat::ChatItem::User { text, .. } => Some(text.clone()),
        _ => None,
    }).collect();
    assert_eq!(users.iter().filter(|t| t.as_str() == "stream 1").count(), 1, "the new message shows once: {users:?}");
    assert!(users.iter().filter(|t| t.as_str() == "earlier question").count() <= 1, "the earlier message is never shown twice: {users:?}");
    let ids: Vec<String> = chat.items().iter().map(|i| i.id().to_string()).collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "ids stay unique: {ids:?}");
    chat.retire();
    app.forget_session(&id);
}

// ---- settings and slash commands --------------------------------------------------------------------------------

#[test]
fn a_setting_is_changed_through_the_agent_not_typed_into_the_chat() {
    let rig = Rig::new("");
    let offered = rig.chat.state()["configOptions"].clone();
    assert_eq!(offered[0]["id"], "model");
    rig.chat.set_config("model", "b").expect("the agent takes it");
    assert_eq!(rig.chat.state()["configOptions"][0]["currentValue"], "b");
    assert!(rig.chat.set_config("model", "nope").is_err(), "a value the agent does not list is refused");
    assert!(rig.chat.set_config("colour", "b").is_err(), "so is an option it does not have");
    assert!(rig.chat.items().iter().all(|i| !matches!(i, crate::session_chat::ChatItem::User { .. })), "nothing was typed into the chat");
    // Not while a turn runs.
    rig.chat.send("slow").unwrap();
    assert!(wait_until(10, || rig.chat.state()["turnInFlight"] == json!(true)));
    assert_eq!(rig.chat.set_config("model", "a"), Err(crate::acp::error::AcpError::Busy));
    rig.chat.cancel().unwrap();
    assert!(wait_until(30, || rig.chat.state()["turnInFlight"] == json!(false)));
}

#[test]
fn the_agents_slash_commands_are_in_the_state() {
    let rig = Rig::new("");
    assert!(wait_until(10, || !rig.chat.state()["commands"].as_array().unwrap().is_empty()));
    assert_eq!(rig.chat.state()["commands"][0]["name"], "review");
}

// ---- answering questions: the person's switch ---------------------------------------------------------------------

#[test]
fn an_agent_cannot_answer_a_permission_question_unless_the_person_allowed_it() {
    let rig = Rig::new("");
    rig.chat.send("perm").unwrap();
    let (question, options) = wait_for_ask(&rig.chat);
    assert!(options.contains(&"reject_once".to_string()));
    assert_eq!(rig.chat.answer_for_agent(&question, "allow_once", Who::Local), Err(AgentAnswerError::NotAllowed));
    assert!(rig.chat.state()["permissions"].as_array().is_some_and(|p| p.len() == 1), "the question is still open");

    rig.chat.set_agent_answering(true);
    assert_eq!(rig.chat.state()["agentAnswering"], json!(true));
    assert_eq!(rig.chat.answer_for_agent("no-such-question", "reject_once", Who::Local), Err(AgentAnswerError::NoSuchQuestion));
    assert!(matches!(rig.chat.answer_for_agent(&question, "yes please", Who::Local), Err(AgentAnswerError::BadChoice(offered)) if offered.len() == 3));
    let name = rig.chat.answer_for_agent(&question, "reject_once", Who::Agent("session-1".into())).expect("allowed now");
    assert_eq!(name, "Reject");
    assert!(wait_until(30, || rig.of_texts_contain("chose:reject_once")), "the choice reached the agent: {:?}", rig.texts());
    // The question is closed; answering twice is not possible.
    assert_eq!(rig.chat.answer_for_agent(&question, "reject_once", Who::Local), Err(AgentAnswerError::NoSuchQuestion));
}

// ---- the agent tools ----------------------------------------------------------------------------------------------

fn call(rig: &Rig, method: &str, path: &str, body: Value, session: Option<&str>) -> Option<Result<Value, crate::operations::OperationError>> {
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    intercept(method, &segments, "", body.to_string().as_bytes(), &rig.deps, session)
}

#[test]
fn the_agent_tools_see_a_chat_by_its_handle_and_read_the_chat_not_a_screen() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.say("stream 3");
    let inspected = call(&rig, "GET", &format!("agents/{id}"), Value::Null, None).expect("a chat handle is ours").unwrap();
    assert_eq!(inspected["status"], "completed");
    assert_eq!(inspected["lane"], "acp");
    assert_eq!(inspected["pane_id"], json!(id));
    assert_eq!(inspected["result"], "w0 w1 w2 ");
    assert_eq!(inspected["capabilities"]["terminal_screen"], json!(false));
    assert!(inspected["recent"].as_array().unwrap().iter().any(|r| r["kind"] == "assistant"));
    // Not ours: an ordinary handle falls through to the terminal runs.
    assert!(call(&rig, "GET", "agents/run-123", Value::Null, None).is_none());
    assert!(call(&rig, "POST", "agents/wait", json!({ "handles": ["run-123"] }), None).is_none());

    let waited = call(&rig, "POST", "agents/wait", json!({ "handles": [id], "wait_ms": 2000 }), None).unwrap().unwrap();
    assert_eq!(waited["reason"], "status");
    assert_eq!(waited["agents"][0]["status"], "completed");
    let mixed = call(&rig, "POST", "agents/wait", json!({ "handles": [id, "run-123"] }), None).unwrap();
    assert_eq!(mixed.unwrap_err().code, "MIXED_HANDLES");

    let transcript = call(&rig, "GET", &format!("agents/{id}/transcript"), Value::Null, None).unwrap().unwrap();
    assert!(transcript["items"].as_array().unwrap().iter().any(|i| i["kind"] == "user" && i["text"] == "stream 3"));
}

#[test]
fn followup_runs_the_next_turn_and_answer_prompt_needs_the_switch() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.chat.set_started_by(Some("session-A"));
    let done = call(&rig, "POST", "agents/followup", json!({ "handle": id, "task": "stream 2", "wait_ms": 20000 }), Some("session-A")).unwrap().unwrap();
    assert_eq!(done["status"], "completed");
    assert_eq!(done["result"], "w0 w1 ");

    // A permission question: visible to the caller as a prompt with option ids, but not answerable.
    let asked = call(&rig, "POST", "agents/followup", json!({ "handle": id, "task": "perm", "wait_ms": 20000 }), Some("session-A")).unwrap().unwrap();
    assert_eq!(asked["status"], "waiting_input");
    assert_eq!(asked["prompt"]["answerable_by_agent"], json!(false));
    let prompt = asked["prompt"]["prompt_id"].as_str().unwrap().to_string();
    let refused = call(&rig, "POST", "agents/answer", json!({ "handle": id, "prompt_id": prompt, "choice": "allow_once" }), Some("session-A")).unwrap();
    assert_eq!(refused.unwrap_err().code, "AGENT_ANSWER_NOT_ALLOWED");

    // The person flips the switch (the Settings window's command; no agent route does).
    rig.chat.set_agent_answering(true);
    let answered = call(&rig, "POST", "agents/answer", json!({ "handle": id, "prompt_id": prompt, "choice": "reject_once" }), Some("session-A")).unwrap().unwrap();
    assert_eq!(answered["answered"]["name"], "Reject");
    let finished = call(&rig, "POST", "agents/wait", json!({ "handles": [id], "wait_ms": 20000 }), Some("session-A")).unwrap().unwrap();
    assert_eq!(finished["agents"][0]["status"], "completed");
}

#[test]
fn an_agent_may_steer_only_a_chat_it_started() {
    let rig = Rig::new("");
    let id = rig.id();
    // Started by the person: another agent reads it but cannot change it.
    for (path, body) in [
        ("agents/followup", json!({ "handle": id, "task": "stream 1" })),
        ("agents/send", json!({ "handle": id, "message": "hi" })),
        ("agents/interrupt", json!({ "handle": id })),
        ("agents/close", json!({ "handle": id })),
        ("agents/answer", json!({ "handle": id, "prompt_id": "x", "choice": "y" })),
    ] {
        let result = call(&rig, "POST", path, body, Some("session-B")).unwrap();
        assert_eq!(result.unwrap_err().code, "NOT_YOUR_CHAT", "{path}");
    }
    assert!(call(&rig, "GET", &format!("agents/{id}"), Value::Null, Some("session-B")).unwrap().is_ok(), "reading is open");
    // Its own chat: allowed.
    rig.chat.set_started_by(Some("session-B"));
    assert!(call(&rig, "POST", "agents/interrupt", json!({ "handle": id }), Some("session-B")).unwrap().is_ok());
}

#[test]
fn the_lane_word_and_the_saved_choice_pick_the_way() {
    use crate::acp::lane::RunLane;
    assert_eq!(surface::wants(Some("acp"), RunLane::Terminal, true), Ok(surface::Want::Chat { fallback: false }));
    assert_eq!(surface::wants(None, RunLane::Acp, true), Ok(surface::Want::Chat { fallback: true }));
}

// ---- P-29: never lose a word --------------------------------------------------------------------------------------

fn journal_of(rig: &Rig) -> PathBuf {
    rig.conversations.journal_path(&rig.id())
}

/// The app starts again on the same data folder; the old run is gone (its adapter stopped). Returns the new chat.
fn next_run(rig: &Rig, opts: &str) -> (Conversations, Arc<AcpChat>) {
    rig.conversations.forget_session(&rig.id());
    let app = conversations_in(&rig.dir, opts);
    app.restore_lazily(&rig.panes);
    let deps = deps_for(&rig.dir, &app);
    super::restore_panes(&deps);
    let chat = get(&rig.id()).expect("the chat is back");
    (app, chat)
}

#[test]
fn a_kill_in_the_middle_of_a_turn_loses_nothing_and_offers_continue() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.say("stream 2");
    // A long turn; kill the app once some of it is on screen.
    rig.chat.send("slow").expect("the turn starts");
    assert!(wait_until(30, || rig.texts().iter().any(|t| t.contains("s12 "))), "the turn did not get going");
    std::thread::sleep(Duration::from_millis(400));
    // What the disk holds at this moment is all a killed process leaves.
    let on_disk = std::fs::read(journal_of(&rig)).unwrap();
    let seen_before_kill = crate::acp::journal::load(&journal_of(&rig));
    rig.chat.retire();
    // The kill also cut the last line in half.
    let mut cut = on_disk.clone();
    cut.extend_from_slice(br#"{"v":1,"at":1,"item":{"kind":"assistant","id":"a2.1","te"#);
    std::fs::write(journal_of(&rig), cut).unwrap();

    let (app, chat) = next_run(&rig, "");
    let items = chat.items();
    // Every item the disk had is back, in order, before anything started.
    assert!(!chat.session().is_live(), "restoring starts nothing");
    let ids: Vec<String> = items.iter().map(|i| i.id().to_string()).collect();
    for item in &seen_before_kill.items {
        assert!(ids.contains(&item.id().to_string()), "{} is missing after the kill: {ids:?}", item.id());
    }
    let texts: Vec<String> = items.iter().filter_map(|i| serde_json::to_value(i).unwrap().get("text").and_then(Value::as_str).map(str::to_string)).collect();
    assert!(texts.contains(&"stream 2".to_string()) && texts.contains(&"slow".to_string()));
    assert!(texts.iter().any(|t| t.contains("s12 ")), "the words of the turn that was running are there: {texts:?}");
    // The turn is closed and says why.
    assert!(texts.contains(&crate::acp::chat::INTERRUPTED.to_string()), "{texts:?}");
    assert!(items.iter().any(|i| matches!(i, crate::session_chat::ChatItem::TurnEnd { id, outcome: crate::session_chat::TurnOutcome::Interrupted, .. } if id == "end:2")), "{ids:?}");
    assert_eq!(chat.state()["interruptedTurn"], true);

    // "Continue" is the person's click: a normal message. The new turn is numbered after the old ones.
    chat.send("Continue where you left off.").expect("a message goes in");
    assert!(wait_until(30, || chat.items().iter().any(|i| i.id() == "end:3")), "{:?}", chat.items().iter().map(|i| i.id().to_string()).collect::<Vec<_>>());
    assert_eq!(chat.state()["interruptedTurn"], false);
    let after: Vec<String> = chat.items().iter().map(|i| i.id().to_string()).collect();
    for id in &ids {
        assert!(after.contains(id), "{id} was replaced by the new turn: {after:?}");
    }
    chat.retire();
    app.forget_session(&id);
}

#[test]
fn closing_a_chat_mid_turn_does_not_rewrite_its_journal_with_a_failed_ending() {
    // Closing the pane stops the adapter, and the dying session reports the turn as failed a moment later. That is
    // teardown, not something the person saw: the journal must stay as the running turn left it, or the next start
    // finds a finished turn and never offers "Continue".
    let rig = Rig::new("");
    rig.chat.send("slow").expect("the turn starts");
    assert!(wait_until(30, || rig.texts().iter().any(|t| t.contains("s5 "))));
    rig.chat.retire();
    std::thread::sleep(Duration::from_millis(1500));
    let ids: Vec<String> = crate::acp::journal::load(&journal_of(&rig)).items.iter().map(|i| i.id().to_string()).collect();
    assert!(!ids.iter().any(|id| id.starts_with("end:") || id.starts_with("n:ending")), "closing the chat wrote an ending into its journal: {ids:?}");
}

#[test]
fn a_second_restart_keeps_the_interruption_and_the_continue_offer() {
    let rig = Rig::new("");
    rig.chat.send("slow").expect("the turn starts");
    assert!(wait_until(30, || rig.texts().iter().any(|t| t.contains("s5 "))));
    std::thread::sleep(Duration::from_millis(300));
    let on_disk = std::fs::read(journal_of(&rig)).unwrap();
    rig.chat.retire();
    std::fs::write(journal_of(&rig), on_disk).unwrap();
    let (app, first) = next_run(&rig, "");
    assert_eq!(first.state()["interruptedTurn"], true);
    let n = first.items().len();
    first.retire();
    app.forget_session(&rig.id());
    let (app2, second) = next_run(&rig, "");
    assert_eq!(second.items().len(), n, "no interruption notice is added twice");
    assert_eq!(second.state()["interruptedTurn"], true);
    second.retire();
    app2.forget_session(&rig.id());
}

#[test]
fn a_failed_restart_keeps_the_history_the_record_and_the_journal() {
    let rig = Rig::new("");
    let id = rig.id();
    rig.say("stream 2");
    rig.chat.retire();
    let before_file = std::fs::read(journal_of(&rig)).unwrap();
    let record_before = rig.conversations.record(&id).unwrap();

    // The next run cannot start the agent at all.
    rig.conversations.forget_session(&id);
    let dir = rig.dir.clone();
    let mut cfg = agents("", &dir).0["fake"].as_ref().clone();
    cfg.command = "this-program-does-not-exist-p29".into();
    let broken: Arc<dyn AgentSource> = Arc::new(Agents(BTreeMap::from([("fake".to_string(), Arc::new(cfg))])));
    let env: Arc<dyn HostEnv> = Arc::new(Env { root: dir.clone() });
    let app = Conversations::new(RecordStore::at(dir.join("conversations.json")), Arc::new(Supervisor::new(SupervisorConfig::default())), env, broken);
    app.restore_lazily(&rig.panes);
    let deps = deps_for(&dir, &app);
    super::restore_panes(&deps);
    let chat = get(&id).expect("the chat is back");
    let shown = chat.items();
    assert!(!shown.is_empty(), "the history shows although the agent cannot start");

    for _ in 0..2 {
        let error = chat.restart().expect_err("the agent cannot start");
        assert!(!error.to_string().is_empty(), "the error is something the person can read");
        assert!(chat.items().starts_with(&shown), "a failed restart takes nothing out of the chat (it may add its error)");
    }
    assert!(std::fs::read(journal_of(&rig)).unwrap().starts_with(&before_file), "the journal only grew: nothing before the failure was changed or cut");
    let record_after = app.record(&id).unwrap();
    assert_eq!(record_after.session_id, record_before.session_id);
    assert_eq!(record_after.last_known_state, LastState::Live);
    chat.retire();
}

#[test]
fn when_the_agent_cannot_bring_the_conversation_back_the_words_stay_and_a_note_says_so() {
    let rig = Rig::new("");
    rig.say("stream 2");
    rig.chat.retire();
    let (app, chat) = next_run(&rig, "lose=1");
    let before = chat.items();
    assert!(before.iter().any(|i| matches!(i, crate::session_chat::ChatItem::User { text, .. } if text == "stream 2")));
    chat.send("stream 1").expect("a message goes in");
    assert!(wait_until(30, || chat.items().iter().any(|i| i.id() == "end:2")), "{:?}", chat.items().iter().map(|i| i.id().to_string()).collect::<Vec<_>>());
    let after = chat.items();
    for item in &before {
        if !matches!(item, crate::session_chat::ChatItem::Session { .. }) {
            assert!(after.contains(item) || after.iter().any(|a| a.id() == item.id()), "{} was lost", item.id());
        }
    }
    assert!(after.iter().any(|i| matches!(i, crate::session_chat::ChatItem::Notice { text, .. } if text.contains("could not be brought back"))));
    chat.retire();
    app.forget_session(&rig.id());
}

#[test]
fn a_bots_chat_has_no_mode_that_runs_tools_without_asking() {
    let mode = |rig: &Rig| rig.chat.state()["configOptions"].as_array().unwrap().iter().find(|o| o["id"] == "mode").unwrap().clone();
    let values = |rig: &Rig| mode(rig)["options"].as_array().unwrap().iter().map(|v| v["value"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    for found in ["auto", "bypassPermissions"] {
        let rig = Rig::new(&format!("mode_option={found}"));
        // a chat of the person's own keeps every mode
        assert_eq!(values(&rig).len(), 5);
        rig.conversations.set_bot(&rig.id(), "nimbus");
        assert_eq!(values(&rig), ["default", "acceptEdits", "plan"]);
        assert!(rig.chat.set_config("mode", found).is_err(), "refused in the backend too");
        // found in such a mode: back to the asking one before anything is sent
        rig.say("stream 1");
        assert_eq!(mode(&rig)["currentValue"], "default");
    }
}

#[test]
fn a_bots_plan_question_offers_no_answer_that_stops_the_asking() {
    // the option ids of the installed Claude adapter's "leave plan mode" question (0.74.0)
    let ids = "exit-plan-clear-auto,exit-plan-clear-bypass,exit-plan-auto,exit-plan-bypass,exit-plan-accept-edits,exit-plan-default,reject";
    let rig = Rig::new(&format!("perm_ids={ids}"));
    rig.conversations.set_bot(&rig.id(), "nimbus");
    rig.chat.send("perm").expect("the turn starts");
    let (_, offered) = wait_for_ask(&rig.chat);
    assert_eq!(offered, ["exit-plan-accept-edits", "exit-plan-default", "reject"]);
    // nor can the answer be sent past the card
    let ask = rig.chat.state()["permissions"][0]["askId"].as_u64().unwrap();
    assert!(rig.chat.session.answer_permission(ask, "exit-plan-auto").is_err());
    assert!(rig.chat.session.answer_permission(ask, "exit-plan-default").is_ok());
}

#[test]
fn a_chat_that_was_in_a_terminal_when_the_app_closed_shows_what_was_said_there() {
    let rig = Rig::new("");
    rig.say("stream 1");
    rig.conversations.open_in_terminal(&rig.id(), false, &rig.panes).expect("handed over");
    rig.chat.retire();
    rig.panes.state.lock().clear(); // the app closed, and the terminal with it
    let (_app, chat) = next_run(&rig, "");
    chat.send("stream 2").expect("the turn starts");
    let texts = || chat.items().iter().map(|i| serde_json::to_value(i).unwrap()["text"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>();
    assert!(wait_until(30, || texts().iter().any(|t| t.starts_with("w0 w1"))), "no answer: {:?}", texts());
    let shown = texts();
    let times = |needle: &str| shown.iter().filter(|t| t.contains(needle)).count();
    // the agent's own history (the fake's stands for what was said in the terminal), once, and the new message
    assert_eq!((times("earlier question"), times("earlier answer"), times("stream 2")), (1, 1, 1), "{shown:?}");
}

#[test]
fn a_chat_that_is_put_away_stops_its_program_even_mid_turn_and_keeps_the_talk() {
    let rig = Rig::new("");
    rig.say("stream 1");
    rig.chat.send("slow").expect("the turn starts");
    rig.chat.put_away();
    assert_eq!(rig.chat.session.snapshot().phase, crate::acp::state::Phase::Dormant);
    assert!(rig.texts().iter().any(|t| t.starts_with("w0")), "what was said stays");
    rig.say("stream 1"); // and it comes back on the next message
}

/// How often each needle is in the chat.
fn times<const N: usize>(chat: &AcpChat, needles: [&str; N]) -> [usize; N] {
    let shown: Vec<String> = chat.items().iter().filter_map(|i| serde_json::to_value(i).unwrap().get("text").and_then(Value::as_str).map(str::to_string)).collect();
    needles.map(|needle| shown.iter().filter(|t| t.contains(needle)).count())
}

fn answered(chat: &AcpChat) {
    let turn = chat.session().snapshot().turn;
    assert!(wait_until(30, || chat.items().iter().any(|i| i.id() == format!("end:{turn}"))), "the turn did not end");
}

#[test]
fn a_new_session_after_a_lost_one_never_replaces_the_earlier_chat() {
    let rig = Rig::new("");
    rig.say("stream 1");
    rig.conversations.open_in_terminal(&rig.id(), false, &rig.panes).expect("handed over");
    rig.chat.retire();
    rig.panes.state.lock().clear();
    let (app, chat) = next_run(&rig, "lose=1");
    chat.send("stream 2").expect("a new session starts");
    answered(&chat);
    assert!(app.record(&rig.id()).unwrap().history_lost);
    chat.retire();
    app.forget_session(&rig.id());
    let (_app, chat) = next_run(&rig, "");
    chat.send("stream 3").expect("the new session is restored");
    answered(&chat);
    assert_eq!(times(&chat, ["stream 1", "stream 2", "stream 3"]), [1, 1, 1]);
    // Nor does a later visit to the terminal.
    assert!(wait_until(30, || _app.open_in_terminal(&rig.id(), false, &rig.panes).is_ok()), "not handed over");
    let pane = _app.record(&rig.id()).unwrap().terminal_pane.expect("a terminal pane");
    _app.terminal_closed(&pane).expect("the chat has it again");
    chat.send("stream 4").expect("loaded again");
    answered(&chat);
    assert_eq!(times(&chat, ["stream 1", "stream 3", "stream 4"]), [1, 1, 1]);
}

#[test]
fn a_replay_that_dies_half_way_keeps_the_old_lines_and_is_asked_for_again() {
    let rig = Rig::new("");
    rig.say("stream 1");
    rig.conversations.open_in_terminal(&rig.id(), false, &rig.panes).expect("handed over");
    rig.chat.retire();
    rig.panes.state.lock().clear();
    let (_app, chat) = next_run(&rig, "load_dies_once=1");
    assert!(chat.send("stream 2").is_err(), "the adapter dies in the load");
    assert_eq!(times(&chat, ["stream 1", "earlier question"]), [1, 0]);
    chat.send("stream 2").expect("the second load works");
    answered(&chat);
    assert_eq!(times(&chat, ["earlier question", "earlier answer", "stream 2"]), [1, 1, 1]);
}

#[test]
fn a_failed_load_after_the_terminal_closed_keeps_the_old_lines_and_loads_again() {
    let auth = std::env::temp_dir().join(format!("pm-acp-signed-out-{}", uuid::Uuid::new_v4()));
    let rig = Rig::new(&format!("auth_file={}", auth.display()));
    rig.say("stream 1");
    rig.conversations.open_in_terminal(&rig.id(), false, &rig.panes).expect("handed over");
    let pane = rig.conversations.record(&rig.id()).unwrap().terminal_pane.expect("a terminal pane");
    rig.conversations.terminal_closed(&pane).expect("the chat has it again");
    std::fs::write(&auth, "x").unwrap();
    assert!(rig.chat.send("stream 2").is_err(), "signed out");
    assert_eq!(times(&rig.chat, ["stream 1", "earlier question"]), [1, 0]);
    std::fs::remove_file(&auth).unwrap();
    rig.chat.send("stream 2").expect("signed in again");
    answered(&rig.chat);
    assert_eq!(times(&rig.chat, ["earlier question", "earlier answer", "stream 2"]), [1, 1, 1]);
}

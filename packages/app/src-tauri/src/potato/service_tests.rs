//! The engine on fakes: a clock that is a number, a launcher that starts no process, a host that holds
//! the key in a map. What it shows: a send is saved redacted and queued; the brain starts lazily; what
//! the brain posts is saved, priced and judged; a crash is handled; the kill switch kills; and a brain
//! can only write into its own bot's thread.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{json, Value};

use super::auth::Brains;
use super::env::HostEnv;
use super::protocol::{parse_event, Event};
use super::service::*;
use super::sidecar::{Child, Launcher, LineSink, NodeState, SpawnSpec};
use super::store::{self, BrainKind, FromKind, Message, MsgKind, Settings};

pub(super) const KEY: &str = "sk-test-deepseek-key-1234567890";
const RUNNING: i32 = i32::MIN;

pub(super) struct FakeHost {
    pub now: AtomicI64,
    pub secrets: Mutex<HashMap<String, String>>,
    pub changes: Mutex<Vec<String>>,
    pub resources: Mutex<Option<PathBuf>>,
    pub url: Mutex<Option<String>>,
}

/// A forwarder that answers nothing (the fake sandbox never calls it).
struct NoForward;

impl super::sandbox::relay_pipe::Forward for NoForward {
    fn forward(&self, _r: super::sandbox::relay_pipe::Request, _b: Vec<u8>, _reply: &mut dyn FnMut(super::sandbox::relay_pipe::Reply) -> bool) {}
}

impl Host for FakeHost {
    fn close_chats(&self) {
        self.changes.lock().push("(chats closed)".into());
    }
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
    /// One "day" is 24 hours of the fake clock.
    fn local_day(&self, ms: i64) -> String {
        format!("2026-11-{:02}", 1 + ms / 86_400_000)
    }
    fn local_minute(&self, ms: i64) -> u32 {
        (ms / 60_000 % 1_440) as u32
    }
    fn bridge_url(&self) -> Option<String> {
        self.url.lock().clone()
    }
    fn profile(&self, bot: &str) -> Option<BotProfile> {
        match bot {
            // A name the engine asked the host to give (`rename:nimbus:<name>`, newest last) is the name from then on.
            "nimbus" => Some(BotProfile { name: self.changes.lock().iter().rev().find_map(|c| c.strip_prefix("rename:nimbus:").map(str::to_string)).unwrap_or_else(|| "Nimbus".into()), folder: Some("C:\\Users\\someone\\PuppetMaster\\companions\\nimbus".into()) }),
            "mochi" => Some(BotProfile { name: "Mochi".into(), folder: None }),
            _ => None,
        }
    }
    fn plan_program(&self) -> Option<PathBuf> {
        self.secrets.lock().get("__plan_program").map(PathBuf::from)
    }
    fn go_key(&self) -> Option<String> {
        self.secrets.lock().get("__go_signin").cloned()
    }
    fn go_app_installed(&self) -> bool {
        self.secrets.lock().contains_key("__go_app")
    }
    fn host_env(&self) -> HostEnv {
        let mut values = vec![("PATH".into(), "C:\\bin".into()), ("SystemRoot".into(), "C:\\Windows".into()), ("ANTHROPIC_API_KEY".into(), "sk-ant-never".into())];
        // A real brain program in a test is pointed at a local stand-in, as a debug build allows.
        values.extend(std::env::var("FISHD_DEEPSEEK_BASE_URL").ok().map(|v| ("FISHD_DEEPSEEK_BASE_URL".into(), v)));
        HostEnv { values }
    }
    fn secret(&self, name: &str) -> Option<String> {
        self.secrets.lock().get(name).cloned()
    }
    fn delete_secret(&self, name: &str) {
        self.secrets.lock().remove(name);
    }
    // The key relay, recorded in the changes: `relay_mint:<bot>:<agent>:<provider>:<token>` and `relay_revoke:<token>`.
    fn relay_forward(&self) -> Option<Arc<dyn super::sandbox::relay_pipe::Forward>> {
        Some(Arc::new(NoForward))
    }
    fn relay_token_mint(&self, bot: &str, agent: &str, provider: &str) -> Option<String> {
        let mut changes = self.changes.lock();
        let token = format!("{}{}", "fake-relay-token-", changes.len());
        changes.push(format!("relay_mint:{bot}:{agent}:{provider}:{token}"));
        Some(token)
    }
    fn relay_token_revoke(&self, token: &str) {
        self.changes.lock().push(format!("relay_revoke:{token}"));
    }
    fn resources(&self) -> Option<PathBuf> {
        self.resources.lock().clone()
    }
    fn changed(&self, bot: &str) {
        self.changes.lock().push(bot.to_string());
    }
    fn handoff_changed(&self) {
        self.changes.lock().push("handoff_changed".to_string()); // handoff:
    }
    // Kept with the changes like `rename:`: `reply_pushed:<bot>:<on>` and `routine_ended:<bot>:<routine>:<ok>:<on>`.
    fn reply_pushed(&self, bot: &str, _name: &str, _text: &str, on: bool) {
        self.changes.lock().push(format!("reply_pushed:{bot}:{on}"));
    }
    fn routine_ended(&self, bot: &str, _name: &str, routine: &str, ok: bool, on: bool) {
        self.changes.lock().push(format!("routine_ended:{bot}:{routine}:{ok}:{on}"));
    }
    fn rename(&self, bot: &str, name: &str) -> Result<(), String> {
        // Kept with the changes, so no other test rig has to know about it: `rename:<bot>:<name>`.
        self.changes.lock().push(format!("rename:{bot}:{name}"));
        Ok(())
    }
}

pub(super) struct ChildState {
    pub pid: u32,
    pub exit: AtomicI32,
    pub killed: AtomicBool,
}

impl ChildState {
    pub fn exit_with(&self, code: i32) {
        self.exit.store(code, Ordering::SeqCst);
    }
    pub fn running(&self) -> bool {
        self.exit.load(Ordering::SeqCst) == RUNNING
    }
}

struct FakeChild(Arc<ChildState>);

impl Child for FakeChild {
    fn pid(&self) -> u32 {
        self.0.pid
    }
    fn try_wait(&mut self) -> Option<i32> {
        let code = self.0.exit.load(Ordering::SeqCst);
        (code != RUNNING).then_some(code)
    }
    fn kill_tree(&mut self) {
        self.0.killed.store(true, Ordering::SeqCst);
        self.0.exit.store(-1, Ordering::SeqCst);
    }
}

pub(super) struct Spawned {
    pub child: Arc<ChildState>,
    pub env_names: Vec<String>,
    pub token: String,
    pub pack: String,
    pub provider: String,
    pub cwd: PathBuf,
    pub script: PathBuf,
    pub has_key: bool,
    pub go_key: Option<String>,
    pub model: Option<String>,
    pub sink: LineSink,
}

pub(super) struct FakeLauncher {
    pub node: Mutex<NodeState>,
    pub spawned: Mutex<Vec<Spawned>>,
    pub fail_spawn: AtomicBool,
    next_pid: AtomicU32,
}

impl Launcher for FakeLauncher {
    fn node(&self) -> NodeState {
        self.node.lock().clone()
    }
    fn spawn(&self, spec: &SpawnSpec, sink: LineSink) -> Result<Box<dyn Child>, String> {
        if self.fail_spawn.load(Ordering::SeqCst) {
            return Err("could not start the brain: no".into());
        }
        let child = Arc::new(ChildState { pid: self.next_pid.fetch_add(1, Ordering::SeqCst), exit: AtomicI32::new(RUNNING), killed: AtomicBool::new(false) });
        self.spawned.lock().push(Spawned {
            child: child.clone(),
            env_names: spec.env.names().iter().map(|s| s.to_string()).collect(),
            token: spec.env.get("PM_POTATO_TOKEN").unwrap_or("").to_string(),
            pack: spec.env.get("FISHD_PACK").unwrap_or("").to_string(),
            provider: spec.env.get("FISHD_PROVIDER").unwrap_or("").to_string(),
            cwd: spec.cwd.clone(),
            script: spec.script.clone(),
            has_key: spec.env.get("DEEPSEEK_API_KEY").is_some(),
            go_key: spec.env.get("OPENCODE_API_KEY").map(str::to_string),
            model: spec.env.get("FISHD_MODEL").map(str::to_string),
            sink,
        });
        Ok(Box::new(FakeChild(child)))
    }
}

pub(super) struct Rig {
    pub svc: Arc<Service>,
    pub host: Arc<FakeHost>,
    pub launcher: Arc<FakeLauncher>,
    pub brains: Arc<Brains>,
    pub root: PathBuf,
}

impl Rig {
    pub fn new(name: &str) -> Rig {
        let root = std::env::temp_dir().join(format!("pm-potato-svc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let resources = root.join("resources");
        std::fs::create_dir_all(resources.join("persona")).unwrap();
        std::fs::write(resources.join("brain.mjs"), "// the brain").unwrap();
        std::fs::write(resources.join("persona").join("core.md"), "persona text").unwrap();
        let host = Arc::new(FakeHost {
            now: AtomicI64::new(1_000),
            secrets: Mutex::new(HashMap::from([(SECRET_DEEPSEEK.to_string(), KEY.to_string())])),
            changes: Mutex::new(Vec::new()),
            resources: Mutex::new(Some(resources)),
            url: Mutex::new(Some("http://127.0.0.1:17999".into())),
        });
        let launcher = Arc::new(FakeLauncher {
            node: Mutex::new(NodeState::Ready { path: PathBuf::from("node"), major: 22 }),
            spawned: Mutex::new(Vec::new()),
            fail_spawn: AtomicBool::new(false),
            next_pid: AtomicU32::new(40_000),
        });
        let brains = Arc::new(Brains::new());
        brains.set_enabled(true);
        let data = root.join("potato");
        let svc = Service::new(data.clone(), host.clone(), launcher.clone(), brains.clone());
        store::add_bot(&data, "nimbus", "fish", 1).unwrap();
        // The older tests count on a 50 cent day; the shipped default is higher.
        store::save_settings(&data, &Settings { daily_limit_cents: 50, ..Settings::default() }).unwrap();
        Rig { svc, host, launcher, brains, root: data }
    }

    pub fn advance(&self, ms: i64) {
        self.host.now.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn spawned(&self) -> usize {
        self.launcher.spawned.lock().len()
    }

    pub fn child(&self, n: usize) -> Arc<ChildState> {
        self.launcher.spawned.lock()[n].child.clone()
    }

    /// What the brain would fetch next, without waiting.
    pub fn inbox(&self, cursor: u64) -> (Vec<Value>, u64) {
        let body = self.svc.inbox_poll("nimbus", cursor, 0);
        (body["items"].as_array().cloned().unwrap_or_default(), body["cursor"].as_u64().unwrap())
    }

    /// The brain posts events.
    pub fn post(&self, events: Vec<Value>) {
        let parsed: Vec<Event> = events.iter().filter_map(parse_event).collect();
        assert_eq!(parsed.len(), events.len(), "every event in the test must parse");
        self.svc.ingest("nimbus", parsed);
    }

    /// The brain answers every message of the person that is still waiting.
    pub fn answer_all(&self) {
        let waiting: Vec<String> = self.thread().into_iter().filter(|m| m.from.kind == FromKind::You).map(|m| m.id).collect();
        for id in waiting {
            self.post(vec![reply("app:dm:nimbus", &id, &["ok"])]);
        }
    }

    pub fn hello(&self) {
        self.post(vec![json!({"v":1,"type":"hello","protocol":1,"version":"t","provider":"deepseek","packs":["fish","potato"],"surfaces":["app"]})]);
    }

    pub fn thread(&self) -> Vec<store::Message> {
        self.svc.messages("nimbus", 500).unwrap()
    }

    pub fn notes(&self) -> Vec<String> {
        self.thread().into_iter().filter(|m| m.kind == MsgKind::Note).map(|m| m.text).collect()
    }

    pub fn state(&self) -> BrainState {
        self.svc.state().unwrap().bots.iter().find(|b| b.id == "nimbus").unwrap().brain_state
    }

    /// A running, ready brain with one answered message behind it.
    pub fn ready(name: &str) -> Rig {
        let rig = Rig::new(name);
        rig.svc.send("nimbus", "hello").unwrap();
        rig.hello();
        rig
    }
}

/// A mid-turn note (message_user): the turn is still running, so the screen and the in-flight turn stay held.
#[test]
fn a_mid_turn_note_keeps_the_turn_running() {
    let rig = Rig::ready("mid_turn_note");
    let sent = rig.svc.send("nimbus", "long job please").unwrap();
    rig.post(vec![json!({"v":1,"type":"typing","conversationId":"app:dm:nimbus","on":true})]);
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":"app:dm:nimbus","inReplyTo":sent.id,"segments":["step one done"],"note":true})]);
    let thread = rig.thread();
    let bot_lines: Vec<_> = thread.iter().filter(|m| m.from.kind == FromKind::Bot).collect();
    assert_eq!(bot_lines.len(), 1, "the note is saved to the conversation");
    assert_eq!(bot_lines[0].text, "step one done");
    let view = &rig.svc.state().unwrap().bots[0];
    assert!(view.typing, "a note does not turn the typing indicator off");
}

fn reply(conversation: &str, in_reply_to: &str, segments: &[&str]) -> Value {
    json!({"v":1,"type":"reply","conversationId":conversation,"inReplyTo":in_reply_to,"segments":segments})
}

fn usage(completion: u64) -> Value {
    json!({"v":1,"type":"usage","model":"deepseek-flash","promptTokens":0,"completionTokens":completion,"cacheHitTokens":0,"cacheMissTokens":0})
}

#[test]
fn a_send_is_saved_starts_the_brain_and_waits_in_its_inbox() {
    let rig = Rig::new("send");
    assert_eq!(rig.spawned(), 0, "nothing starts until a message asks");
    let out = rig.svc.send("nimbus", "  hello there  ").unwrap();
    assert!(out.delivered);
    assert_eq!(rig.spawned(), 1, "lazy start on the first message");
    assert_eq!(out.state, BrainState::Starting);
    // saved as the person's own line
    let thread = rig.thread();
    assert_eq!(thread.len(), 1);
    assert_eq!((thread[0].from.kind, thread[0].kind, thread[0].text.as_str()), (FromKind::You, MsgKind::Text, "hello there"));
    assert_eq!(thread[0].id, out.id);
    // the inbox has the send, with the id the reply will name
    let (items, cursor) = rig.inbox(0);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["type"], "send");
    assert_eq!(items[0]["id"], out.id.as_str());
    assert_eq!(items[0]["conversationId"], "app:dm:nimbus");
    assert_eq!(items[0]["surface"], "app");
    assert_eq!(items[0]["from"]["trust"], "owner_pc");
    assert_eq!(items[0]["tools"], "full");
    assert_eq!(items[0]["text"], "hello there");
    assert_eq!(cursor, 1);
    // asked again from the new cursor: nothing new
    assert!(rig.inbox(cursor).0.is_empty());
    // the window was told
    assert!(rig.host.changes.lock().contains(&"nimbus".to_string()));
}

#[test]
fn the_text_is_redacted_on_its_way_to_the_store_and_to_the_brain() {
    let rig = Rig::new("redact");
    let secret = "sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghij";
    let home = "C:\\Users\\someone\\PuppetMaster\\companions\\nimbus";
    rig.svc.send("nimbus", &format!("use {secret} in {home}")).unwrap();
    let (items, _) = rig.inbox(0);
    let sent = items[0]["text"].as_str().unwrap();
    assert!(!sent.contains(secret) && !sent.contains("someone"), "{sent}");
    let saved = &rig.thread()[0].text;
    assert!(!saved.contains(secret) && !saved.contains("someone"), "{saved}");
}

#[test]
fn hello_makes_the_brain_ready_and_the_token_is_new_for_every_start() {
    let rig = Rig::ready("hello");
    assert_eq!(rig.state(), BrainState::Ready);
    // the brain has a token for this start, in the registry as a hash; and a fresh one next time
    let first_token = rig.launcher.spawned.lock()[0].token.clone();
    assert_eq!(first_token.len(), 64);
    rig.svc.stop_all(Duration::ZERO);
    assert_eq!(rig.brains.any_running(), false);
    rig.svc.send("nimbus", "again").unwrap();
    assert_eq!(rig.spawned(), 2);
    let second_token = rig.launcher.spawned.lock()[1].token.clone();
    assert_ne!(first_token, second_token);
}

#[test]
fn the_brain_gets_its_own_folder_the_persona_and_the_allowlisted_environment() {
    let rig = Rig::ready("spawn");
    let spawned = rig.launcher.spawned.lock();
    let s = &spawned[0];
    assert_eq!(s.cwd, rig.root.join("brain").join("nimbus"));
    assert!(s.script.ends_with("brain.mjs"));
    assert_eq!((s.pack.as_str(), s.provider.as_str(), s.has_key), ("fish", "deepseek", true));
    assert!(!s.env_names.iter().any(|n| n == "ANTHROPIC_API_KEY"), "{:?}", s.env_names);
    assert!(s.env_names.iter().any(|n| n == "PM_POTATO_TOKEN"));
    // the persona was seeded into the bot's own folder
    let seeded = std::fs::read_to_string(rig.root.join("brain").join("nimbus").join("persona").join("core.md")).unwrap();
    assert_eq!(seeded, "persona text");
}

#[test]
fn a_reply_is_saved_redacted_one_bubble_per_segment_with_the_mood() {
    let rig = Rig::ready("reply");
    let secret = "sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghij";
    let sent = rig.svc.send("nimbus", "work please").unwrap();
    rig.post(vec![
        json!({"v":1,"type":"typing","conversationId":"app:dm:nimbus","on":true}),
        json!({"v":1,"type":"mood","mood":"genki","intensity":2,"energy":60,"hunger":30}),
    ]);
    assert!(rig.svc.state().unwrap().bots[0].typing);
    rig.post(vec![
        json!({"v":1,"type":"reply","conversationId":"app:dm:nimbus","inReplyTo":sent.id,"segments":["first", format!("second {secret}")],"kaomoji":"(^_^)"}),
        json!({"v":1,"type":"typing","conversationId":"app:dm:nimbus","on":false}),
    ]);
    let thread = rig.thread();
    let bot_lines: Vec<_> = thread.iter().filter(|m| m.from.kind == FromKind::Bot).collect();
    assert_eq!(bot_lines.len(), 2, "each segment is its own bubble");
    assert_eq!(bot_lines[0].text, "first");
    assert!(bot_lines[1].text.starts_with("second ") && bot_lines[1].text.ends_with("(^_^)"));
    assert!(!bot_lines[1].text.contains(secret));
    assert_eq!(bot_lines[1].mood.as_deref(), Some("genki"));
    assert_eq!(bot_lines[0].from.name.as_deref(), Some("Nimbus"));
    let view = &rig.svc.state().unwrap().bots[0];
    assert!(!view.typing);
    assert_eq!(view.mood.as_ref().map(|m| (m.mood.as_str(), m.energy)), Some(("genki", 60)));
    assert_eq!(view.unread, 2);
    rig.svc.mark_read("nimbus").unwrap();
    assert_eq!(rig.svc.state().unwrap().bots[0].unread, 0);
}

#[test]
fn a_brain_can_only_write_into_its_own_bots_thread() {
    let rig = Rig::ready("scope");
    store::add_bot(&rig.root, "mochi", "potato", 2).unwrap();
    rig.post(vec![
        reply("app:dm:mochi", "x", &["into another bot"]),
        reply("outer:dm:nimbus:42", "x", &["into another surface"]),
        reply("app:dm:../../etc", "x", &["traversal"]),
        reply("nonsense", "x", &["no surface"]),
        json!({"v":1,"type":"typing","conversationId":"app:dm:mochi","on":true}),
        json!({"v":1,"type":"helper_request","requestId":"h-9","conversationId":"app:dm:mochi","task":"do it"}),
    ]);
    assert!(rig.svc.messages("mochi", 50).unwrap().is_empty());
    assert!(rig.thread().iter().all(|m| m.from.kind != FromKind::Bot));
    assert!(!rig.svc.state().unwrap().bots.iter().any(|b| b.typing));
    assert!(!rig.root.join("conversations").join("outer").exists());
}

#[test]
fn a_bot_speaks_in_a_group_only_when_it_is_a_member() {
    let rig = Rig::ready("groups");
    store::add_bot(&rig.root, "mochi", "potato", 2).unwrap();
    let room = "r0123456789ab";
    let group = store::app_room_conversation(room);
    super::rooms::store::save_rooms(
        &rig.root,
        &[super::rooms::store::Room { id: room.into(), name: "Pair".into(), bot_ids: vec!["nimbus".into()], created_ms: 1, last_ms: 1, unread: 0, ..Default::default() }],
    )
    .unwrap();
    let typing = json!({"v":1,"type":"typing","conversationId":group,"on":true});
    let is_typing = |bot: &str| rig.svc.state().unwrap().bots.iter().find(|b| b.id == bot).unwrap().typing;

    // mochi is not in the group: refused, and it does not show as typing there.
    rig.svc.ingest("mochi", vec![parse_event(&typing).unwrap()]);
    assert!(!is_typing("mochi"), "a bot outside the group is refused");

    // nimbus is a member: accepted.
    rig.post(vec![typing.clone()]);
    assert!(is_typing("nimbus"), "a member bot is accepted");
}

#[test]
fn a_group_that_does_not_exist_is_refused_for_every_bot() {
    let rig = Rig::ready("nogroup");
    let unknown = json!({"v":1,"type":"typing","conversationId":store::app_room_conversation("r9999999999ab"),"on":true});
    rig.post(vec![unknown]);
    assert!(!rig.svc.state().unwrap().bots.iter().any(|b| b.typing));
}

#[test]
fn an_event_from_a_bot_that_is_not_a_bot_is_dropped() {
    let rig = Rig::ready("ghost");
    rig.svc.ingest("ghost", vec![parse_event(&reply("app:dm:ghost", "x", &["boo"])).unwrap()]);
    assert!(!rig.root.join("conversations").join("app").join("app%3Adm%3Aghost.jsonl").exists());
}

#[test]
fn usage_is_priced_by_puppet_master_warned_at_80_and_paused_at_100() {
    let rig = Rig::ready("limit");
    // the limit is 50 cents: 450_000 tokens of output at 1100 nano a token = 49.5 cents... so go in steps
    rig.post(vec![usage(300_000)]); // 33 cents
    assert!(rig.notes().is_empty(), "{:?}", rig.notes());
    rig.post(vec![usage(100_000)]); // 44 cents: 88% of 50
    assert_eq!(rig.notes().len(), 1);
    assert!(rig.notes()[0].contains("80%"), "{:?}", rig.notes());
    rig.post(vec![usage(100_000)]); // 55 cents: over
    let notes = rig.notes();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1], "Nimbus has used today's limit ($0.50). Raise it in Settings or wait until tomorrow.");
    // the brain is told to pause
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["type"] == "pause" && i["reason"] == "daily_limit"), "{items:?}");
    assert_eq!(rig.state(), BrainState::DailyLimit);
    // a send is refused, saved with a note, until local midnight
    let out = rig.svc.send("nimbus", "are you there").unwrap();
    assert!(!out.delivered);
    assert_eq!(out.state, BrainState::DailyLimit);
    let (items, _) = rig.inbox(0);
    assert!(!items.iter().any(|i| i["type"] == "send" && i["text"] == "are you there"));
    // the limit is per day: the next morning it is lifted and the brain gets `resume`
    rig.advance(86_400_000);
    rig.svc.tick();
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["type"] == "resume"), "{items:?}");
    let out = rig.svc.send("nimbus", "good morning").unwrap();
    assert!(out.delivered);
}

#[test]
fn raising_the_limit_lifts_the_pause_at_once() {
    let rig = Rig::ready("raise");
    rig.post(vec![usage(500_000)]);
    assert_eq!(rig.state(), BrainState::DailyLimit);
    rig.svc.set_settings(Settings { daily_limit_cents: 2_000, ..Settings::default() }).unwrap();
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["type"] == "resume"), "{items:?}");
    assert_eq!(rig.state(), BrainState::Ready);
}

#[test]
fn an_unknown_model_is_charged_at_the_highest_price() {
    let rig = Rig::ready("unknown-model");
    rig.post(vec![json!({"v":1,"type":"usage","model":"brand-new-model","promptTokens":0,"completionTokens":1_000_000,"cacheHitTokens":0,"cacheMissTokens":0})]);
    let used = rig.svc.state().unwrap().bots[0].used_today_nano;
    assert_eq!(used, 1_000_000 * super::cost::highest_price().output);
    // the free test model costs nothing
    let free = Rig::ready("free-model");
    free.post(vec![json!({"v":1,"type":"usage","model":"fake","promptTokens":10,"completionTokens":5,"cacheHitTokens":0,"cacheMissTokens":10})]);
    assert_eq!(free.svc.state().unwrap().bots[0].used_today_nano, 0);
}

#[test]
fn a_provider_error_becomes_a_plain_sentence_in_the_thread() {
    let rig = Rig::ready("error");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_AUTH","conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
    assert_eq!(rig.notes().last().unwrap(), "Nimbus could not use the model key. Check it in Settings.");
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error.as_deref(), Some("PROVIDER_AUTH"));
    // a good reply clears it
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["ok now"])]);
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error, None);
}

#[test]
fn a_new_message_from_the_owner_clears_the_last_error_at_once() {
    let rig = Rig::ready("error-new-turn");
    let first = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_AUTH","conversationId":"app:dm:nimbus","inReplyTo":first.id})]);
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error.as_deref(), Some("PROVIDER_AUTH"));
    rig.svc.send("nimbus", "again").unwrap();
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error, None);
}

#[test]
fn a_plan_that_is_used_up_or_signed_out_has_its_own_code_and_line() {
    for (name, sent_code, code, line) in [
        ("plan-limit", "PROVIDER_LIMIT", "plan_limit", super::anthropic_cli::LIMIT_NOTE),
        ("plan-out", "PROVIDER_AUTH", "plan_signed_out", super::anthropic_cli::SIGNED_OUT_NOTE),
    ] {
        let rig = Rig::new(name);
        rig.host.secrets.lock().insert("__plan_program".into(), "C:\\bin\\plan.exe".into());
        rig.svc.set_settings(Settings { brain: BrainKind::AnthropicPlan, ..Settings::default() }).unwrap();
        let sent = rig.svc.send("nimbus", "hi").unwrap();
        rig.post(vec![json!({"v":1,"type":"error","code":sent_code,"conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
        assert_eq!(rig.svc.state().unwrap().bots[0].last_error.as_deref(), Some(code));
        assert_eq!(rig.notes().last().unwrap(), line);
    }
}

fn thread_of_mine(rig: &Rig) -> Vec<(String, String)> {
    rig.thread().into_iter().filter(|m| m.from.kind == FromKind::You).map(|m| (m.id, m.text)).collect()
}

fn sends_to_brain(rig: &Rig) -> Vec<Value> {
    rig.inbox(0).0.into_iter().filter(|i| i["type"] == "send").collect()
}

fn fail(rig: &Rig, id: &str) {
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_AUTH","conversationId":"app:dm:nimbus","inReplyTo":id})]);
}

#[test]
fn try_again_sends_the_owners_unanswered_line_once_without_saving_it_twice() {
    let rig = Rig::new("retry");
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_NOTHING_TO_RETRY");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_BUSY", "its turn is running");
    fail(&rig, &sent.id);
    let out = rig.svc.retry("nimbus").unwrap();
    assert_eq!((out.id.as_str(), out.delivered), (sent.id.as_str(), true));
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_BUSY", "a double press sends once");
    assert_eq!(thread_of_mine(&rig), vec![(sent.id.clone(), "hi".to_string())]);
    let items = sends_to_brain(&rig);
    assert_eq!(items.len(), 2);
    assert_eq!((&items[1]["id"], &items[1]["text"], &items[1]["trust"]), (&items[0]["id"], &items[0]["text"], &items[0]["trust"]));
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error, None);
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["hello"])]);
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_NOTHING_TO_RETRY", "the bot answered it");
}

#[test]
fn try_again_never_takes_a_line_from_another_chat_or_one_the_owner_did_not_write() {
    let rig = Rig::new("retry-other");
    let other = |conversation: &str, kind: FromKind, by: Option<&str>| {
        store::append_message(&rig.root, conversation, Message::new(2_000, kind, by, MsgKind::Text, "not the owner's app line"), None).unwrap();
    };
    other("discord:dm:42", FromKind::You, None);
    other("app:room:team", FromKind::You, None);
    other("app:dm:nimbus", FromKind::Note, Some("peer"));
    other("app:dm:nimbus", FromKind::Note, Some("routine"));
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_NOTHING_TO_RETRY");
    assert!(sends_to_brain(&rig).is_empty());
}

#[test]
fn try_again_takes_the_attached_files_along_as_the_first_time() {
    use base64::Engine;
    let rig = Rig::new("retry-files");
    let data = base64::engine::general_purpose::STANDARD.encode("line one");
    let files = [super::attachments::Incoming { name: "a.txt".into(), kind: String::new(), data }];
    let prepared = super::attachments::prepare(&rig.root, "nimbus", "look", &files, 7, None).unwrap();
    let sent = rig.svc.send_with_files("nimbus", &prepared).unwrap();
    fail(&rig, &sent.id);
    rig.svc.retry("nimbus").unwrap();
    let items = sends_to_brain(&rig);
    assert_eq!(items[1]["text"], items[0]["text"]);
    assert_eq!(items[1]["images"], items[0]["images"]);
    fail(&rig, &sent.id);
    super::attachments::forget(&rig.root, "nimbus", &prepared.saved);
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_ATTACHMENT");
}

#[test]
fn try_again_has_the_checks_of_a_normal_send() {
    let rig = Rig::new("retry-checks");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    fail(&rig, &sent.id);
    super::hold::save(&rig.root, &super::hold::Hold { held: true, ..Default::default() }).unwrap();
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_PAUSED");
    super::hold::resume(&rig.root).unwrap();
    rig.brains.set_enabled(false);
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_OFF");
    rig.brains.set_enabled(true);
    // no key any more: the same stop as a send
    rig.host.secrets.lock().remove(SECRET_DEEPSEEK);
    let out = rig.svc.retry("nimbus").unwrap();
    assert!(!out.delivered);
    assert_eq!(out.state, BrainState::NeedsKey);
    assert_eq!(thread_of_mine(&rig).len(), 1);
}

#[test]
fn switching_the_brain_clears_the_old_brains_last_error() {
    let rig = Rig::ready("error-brain-switch");
    let first = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_AUTH","conversationId":"app:dm:nimbus","inReplyTo":first.id})]);
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error.as_deref(), Some("PROVIDER_AUTH"));
    rig.svc.set_talk_brain("nimbus", Some(BrainKind::AnthropicPlan)).unwrap();
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error, None);
}

#[test]
fn the_brain_text_in_a_log_line_never_shows_a_key() {
    let rig = Rig::ready("log");
    let sink = rig.launcher.spawned.lock()[0].sink.clone();
    sink(&format!("trouble with {KEY} and sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghij"));
    sink(&"y".repeat(1000));
    let token = rig.launcher.spawned.lock()[0].token.clone();
    sink(&format!("token is {token}"));
    let lines = rig.svc.log_lines("nimbus");
    assert_eq!(lines.len(), 3);
    for line in &lines {
        assert!(!line.contains(KEY) && !line.contains(&token) && !line.contains("sk-ant-api03"), "{line}");
        assert!(line.chars().count() <= 300);
    }
    assert!(lines[0].contains("[hidden]"));
}

#[test]
fn without_a_key_the_message_is_saved_with_a_note_and_nothing_starts() {
    let rig = Rig::new("nokey");
    rig.host.secrets.lock().clear();
    let out = rig.svc.send("nimbus", "hi").unwrap();
    assert!(!out.delivered);
    assert_eq!(out.state, BrainState::NeedsKey);
    assert_eq!(rig.spawned(), 0);
    assert_eq!(rig.notes(), ["Nimbus has no model to think with yet."]);
    assert_eq!(rig.thread().len(), 2, "the person's line is still there");
    assert_eq!(rig.state(), BrainState::NeedsKey);
}

#[test]
fn without_node_the_card_says_so_and_nothing_starts() {
    let rig = Rig::new("nonode");
    *rig.launcher.node.lock() = NodeState::Missing;
    let out = rig.svc.send("nimbus", "hi").unwrap();
    assert_eq!((out.delivered, out.state), (false, BrainState::NeedsNode));
    assert_eq!(rig.notes(), ["Potato Bot needs Node.js 20 or newer."]);
    assert_eq!(rig.spawned(), 0);
    *rig.launcher.node.lock() = NodeState::TooOld { found: "v18.0.0".into() };
    assert_eq!(rig.svc.send("nimbus", "hi again").unwrap().state, BrainState::NeedsNode);
    let state = rig.svc.state().unwrap();
    assert!(!state.node.ready);
    assert_eq!(state.node.found.as_deref(), Some("v18.0.0"));
    // Node arrives: the next message starts the brain
    *rig.launcher.node.lock() = NodeState::Ready { path: PathBuf::from("node"), major: 22 };
    assert!(rig.svc.send("nimbus", "now?").unwrap().delivered);
    assert_eq!(rig.spawned(), 1);
}

#[test]
fn a_missing_program_or_bridge_is_reported_not_retried() {
    let rig = Rig::new("noprogram");
    *rig.host.resources.lock() = None;
    assert_eq!(rig.svc.send("nimbus", "hi").unwrap().state, BrainState::MissingProgram);
    assert_eq!(rig.spawned(), 0);
}

#[test]
fn an_agent_brain_that_is_not_set_up_is_needs_agent_not_a_broken_install() {
    let rig = Rig::new("needsagent");
    rig.svc.set_settings(Settings { brain: BrainKind::Acp, ..Settings::default() }).unwrap();
    assert_eq!(rig.svc.send("nimbus", "hi").unwrap().state, BrainState::NeedsAgent);
}

#[test]
fn while_potato_bot_is_off_a_send_is_refused_and_the_routes_do_not_exist() {
    let rig = Rig::new("off");
    rig.svc.set_enabled(false);
    assert!(rig.host.changes.lock().iter().any(|c| c == "(chats closed)"), "the bots' agent chats stop with it");
    let err = rig.svc.send("nimbus", "hi").unwrap_err();
    assert_eq!(err.code, "POTATO_OFF");
    assert!(rig.thread().is_empty(), "nothing is saved while it is off");
    assert_eq!(rig.spawned(), 0);
    assert_eq!(rig.svc.state().unwrap().bots[0].brain_state, BrainState::Off);
    assert!(!rig.svc.state().unwrap().enabled);
}

#[test]
fn the_kill_switch_kills_every_brain_forgets_the_tokens_and_withdraws_the_cards() {
    let rig = Rig::ready("kill");
    let sent = rig.svc.send("nimbus", "work: add a readme").unwrap();
    rig.post(vec![json!({"v":1,"type":"helper_request","requestId":"h-1","conversationId":"app:dm:nimbus","task":"add a readme","project":"demo-a"})]);
    let _ = sent;
    assert_eq!(rig.svc.state().unwrap().bots[0].open_cards, 1);
    assert!(rig.brains.any_running());
    rig.svc.set_enabled(false);
    assert!(!rig.child(0).running(), "the process is gone");
    assert!(rig.child(0).killed.load(Ordering::SeqCst), "it did not leave by itself, so it was killed");
    assert!(!rig.brains.any_running(), "its token is forgotten");
    assert!(!rig.brains.enabled());
    assert_eq!(rig.svc.state().unwrap().bots[0].open_cards, 0, "the card is withdrawn");
    assert!(rig.thread().iter().any(|m| m.kind == MsgKind::HelperResult && m.text.contains("Withdrawn")));
    // turned on again: it works again, with a new token
    rig.svc.set_enabled(true);
    assert!(rig.svc.send("nimbus", "back").unwrap().delivered);
    assert_eq!(rig.spawned(), 2);
}

#[test]
fn stop_asks_the_brain_to_leave_and_the_next_message_starts_it_again() {
    let rig = Rig::ready("stop");
    rig.answer_all();
    rig.svc.stop_bot("nimbus");
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["type"] == "shutdown"), "{items:?}");
    // it leaves by itself
    rig.child(0).exit_with(0);
    rig.svc.tick();
    assert!(!rig.brains.any_running());
    assert_eq!(rig.state(), BrainState::Idle);
    assert!(!rig.child(0).killed.load(Ordering::SeqCst));
    assert!(rig.notes().is_empty(), "a stop the person asked for is not an error");
    assert!(rig.svc.send("nimbus", "back").unwrap().delivered);
    assert_eq!(rig.spawned(), 2);
}

#[test]
fn a_brain_that_ignores_shutdown_is_killed_after_two_seconds() {
    let rig = Rig::ready("grace");
    rig.svc.stop_bot("nimbus");
    rig.advance(1_900);
    rig.svc.tick();
    assert!(rig.child(0).running());
    rig.advance(200);
    rig.svc.tick();
    assert!(rig.child(0).killed.load(Ordering::SeqCst));
    assert!(!rig.brains.any_running());
    assert_eq!(rig.state(), BrainState::Idle);
}

#[test]
fn thirty_idle_minutes_stop_the_brain_without_an_error() {
    let rig = Rig::ready("idle");
    rig.answer_all();
    rig.advance(30 * 60 * 1000 + 10);
    rig.svc.tick();
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["type"] == "shutdown"));
    rig.child(0).exit_with(0);
    rig.svc.tick();
    assert_eq!(rig.state(), BrainState::Idle);
    assert!(rig.notes().is_empty());
    assert!(rig.svc.send("nimbus", "morning").unwrap().delivered);
    assert_eq!(rig.spawned(), 2);
}

#[test]
fn a_crash_is_restarted_after_a_wait_and_what_was_never_fetched_goes_to_the_next_brain() {
    let rig = Rig::ready("crash");
    // fetched and answered... then a new message that the brain never fetched
    let (_, cursor) = rig.inbox(0);
    let waiting = rig.svc.send("nimbus", "second").unwrap();
    // the brain dies without fetching it
    rig.child(0).exit_with(1);
    rig.advance(100);
    rig.svc.tick();
    assert_eq!(rig.state(), BrainState::Restarting);
    assert!(!rig.brains.any_running());
    assert_eq!(rig.spawned(), 1, "it waits before it starts again");
    rig.advance(1_000);
    rig.svc.tick();
    assert_eq!(rig.spawned(), 2);
    let (items, _) = rig.inbox(0);
    let sends: Vec<_> = items.iter().filter(|i| i["type"] == "send").collect();
    assert!(sends.iter().any(|i| i["id"] == waiting.id.as_str()), "the unfetched message is delivered to the new brain: {items:?} {cursor}");
}

#[test]
fn a_message_the_brain_had_fetched_but_not_answered_is_reported_not_repeated() {
    let rig = Rig::ready("lost");
    let lost = rig.svc.send("nimbus", "crash").unwrap();
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["id"] == lost.id.as_str()), "the brain fetched it");
    rig.child(0).exit_with(1);
    rig.svc.tick();
    assert!(rig.notes().iter().any(|n| n == "Nimbus stopped before it answered."), "{:?}", rig.notes());
    rig.advance(2_000);
    rig.svc.tick();
    let (items, _) = rig.inbox(0);
    assert!(!items.iter().any(|i| i["id"] == lost.id.as_str()), "a message that may have crashed it is not sent again");
}

#[test]
fn five_crashes_stop_it_for_good_until_start_again() {
    let rig = Rig::new("stopped");
    rig.svc.send("nimbus", "go").unwrap();
    for n in 0..5 {
        rig.hello();
        rig.child(n).exit_with(1);
        rig.advance(100);
        rig.svc.tick();
        rig.advance(10_000);
        rig.svc.tick();
    }
    assert_eq!(rig.state(), BrainState::Stopped);
    assert_eq!(rig.spawned(), 5);
    assert!(rig.notes().iter().any(|n| n == "Nimbus stopped: the brain exited with code 1. Press Start again."), "{:?}", rig.notes());
    // a message does not start it; the person's "Start again" does
    let out = rig.svc.send("nimbus", "still there?").unwrap();
    assert_eq!((out.delivered, out.state), (false, BrainState::Stopped));
    assert_eq!(rig.spawned(), 5);
    rig.svc.start_bot("nimbus").unwrap();
    assert_eq!(rig.spawned(), 6);
}

#[test]
fn the_stopped_note_says_why_from_what_the_brain_printed() {
    let rig = Rig::new("why");
    rig.svc.send("nimbus", "go").unwrap();
    for n in 0..5 {
        let sink = rig.launcher.spawned.lock()[n].sink.clone();
        for line in ["node:fs:2744", "Error: EISDIR: illegal operation on a directory, lstat 'C:'", "    at Object.realpathSync (node:fs:2744:25)", "", "Node.js v22.20.0"] {
            sink(line);
        }
        rig.child(n).exit_with(1);
        rig.advance(100);
        rig.svc.tick();
        rig.advance(10_000);
        rig.svc.tick();
    }
    assert_eq!(rig.state(), BrainState::Stopped);
    let want = "Nimbus stopped: Error: EISDIR: illegal operation on a directory, lstat 'C:'. Press Start again.";
    assert!(rig.notes().iter().any(|n| n == want), "{:?}", rig.notes());
    // a message to a stopped brain says the same, not the bare sentence
    rig.svc.send("nimbus", "still there?").unwrap();
    assert_eq!(rig.notes().iter().filter(|n| n.as_str() == want).count(), 2, "{:?}", rig.notes());
}

#[test]
fn a_brain_that_cannot_be_started_says_so_in_the_note() {
    let rig = Rig::new("nostart");
    rig.launcher.fail_spawn.store(true, Ordering::SeqCst);
    rig.svc.send("nimbus", "go").unwrap();
    for _ in 0..8 {
        rig.advance(10_000);
        rig.svc.tick();
    }
    assert_eq!(rig.state(), BrainState::Stopped);
    assert!(rig.notes().iter().any(|n| n == "Nimbus stopped: could not start the brain: no. Press Start again."), "{:?}", rig.notes());
}

#[test]
fn a_brain_that_never_says_hello_is_killed_after_ten_seconds() {
    let rig = Rig::new("nohello");
    rig.svc.send("nimbus", "hi").unwrap();
    rig.advance(9_000);
    rig.svc.tick();
    assert!(rig.child(0).running());
    rig.advance(1_500);
    rig.svc.tick();
    assert!(rig.child(0).killed.load(Ordering::SeqCst));
    assert_eq!(rig.state(), BrainState::Restarting);
}

#[test]
fn a_start_that_fails_is_a_crash_with_a_wait_not_a_loop() {
    let rig = Rig::new("spawnfail");
    rig.launcher.fail_spawn.store(true, Ordering::SeqCst);
    rig.svc.send("nimbus", "hi").unwrap();
    assert_eq!(rig.state(), BrainState::Restarting);
    assert!(!rig.brains.any_running(), "no token is left behind");
    rig.svc.tick();
    assert_eq!(rig.spawned(), 0);
}

#[test]
fn twenty_sends_a_minute_is_the_limit() {
    let rig = Rig::ready("rate");
    for n in 0..19 {
        rig.svc.send("nimbus", &format!("m{n}")).unwrap();
    }
    // 20 in the minute counting "hello"
    assert_eq!(rig.svc.send("nimbus", "one too many").unwrap_err().code, "POTATO_RATE");
    rig.advance(61_000);
    assert!(rig.svc.send("nimbus", "later").is_ok());
}

#[test]
fn an_empty_message_is_refused_and_an_unknown_bot_is_not_found() {
    let rig = Rig::new("empty");
    assert_eq!(rig.svc.send("nimbus", "   ").unwrap_err().code, "POTATO_EMPTY");
    assert_eq!(rig.svc.send("ghost", "hi").unwrap_err().code, "POTATO_BOT_NOT_FOUND");
    assert_eq!(rig.svc.messages("ghost", 5).unwrap_err().code, "POTATO_BOT_NOT_FOUND");
}

#[test]
fn a_helper_request_from_the_owner_becomes_a_card_with_the_folder_name_only() {
    let rig = Rig::ready("helper");
    rig.svc.send("nimbus", "work: add a readme to demo-a").unwrap();
    rig.post(vec![json!({"v":1,"type":"helper_request","requestId":"h-1","conversationId":"app:dm:nimbus","task":"add a readme","project":"C:\\Users\\someone\\demo-a"})]);
    let card = rig.thread().into_iter().find(|m| m.kind == MsgKind::HelperCard).expect("a card");
    assert_eq!(card.request_id.as_deref(), Some("h-1"));
    assert_eq!(card.text, "add a readme");
    assert_eq!(card.from.kind, FromKind::Bot);
    assert_eq!(card.project.as_deref(), Some("demo-a"), "a name only, never the path the bot wrote");
    assert_eq!(rig.svc.state().unwrap().bots[0].open_cards, 1);
    // no helper was started: nothing here can start one
    assert_eq!(rig.spawned(), 1);
}

#[test]
fn a_helper_request_from_a_turn_nobody_trusted_is_refused_with_no_card() {
    let rig = Rig::new("others");
    // The brain is running but no send from the owner came in this conversation, so no trusted turn is behind the request.
    rig.svc.start_bot("nimbus").unwrap();
    rig.hello();
    rig.post(vec![json!({"v":1,"type":"helper_request","requestId":"h-x","conversationId":"app:dm:nimbus","task":"delete everything"})]);
    assert!(rig.thread().iter().all(|m| m.kind != MsgKind::HelperCard));
    let (items, _) = rig.inbox(0);
    let update = items.iter().find(|i| i["type"] == "helper_update").expect("a helper_update");
    assert_eq!((update["requestId"].as_str(), update["status"].as_str()), (Some("h-x"), Some("refused")));
}

#[test]
fn at_most_three_helper_cards_are_open_per_bot() {
    let rig = Rig::ready("cards");
    rig.svc.send("nimbus", "work").unwrap();
    for n in 0..4 {
        rig.post(vec![json!({"v":1,"type":"helper_request","requestId":format!("h-{n}"),"conversationId":"app:dm:nimbus","task":format!("job {n}")})]);
    }
    assert_eq!(rig.svc.state().unwrap().bots[0].open_cards, 3);
    let (items, _) = rig.inbox(0);
    let update = items.iter().find(|i| i["type"] == "helper_update" && i["requestId"] == "h-3").expect("the fourth is declined");
    assert_eq!(update["status"], "declined");
}

#[test]
fn switching_the_persona_keeps_the_thread_adds_a_note_and_restarts_the_brain_with_the_new_pack() {
    let rig = Rig::ready("persona");
    rig.svc.set_persona("nimbus", "potato").unwrap();
    assert!(rig.notes().contains(&"Now talking as Potato.".to_string()));
    assert!(rig.thread().iter().any(|m| m.text == "hello"), "the thread stays");
    assert_eq!(store::load_bots(&rig.root).unwrap()[0].talk_persona, "potato");
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["type"] == "shutdown"), "the brain restarts: its persona prefix is fixed at start");
    rig.child(0).exit_with(0);
    rig.svc.tick();
    rig.svc.send("nimbus", "hi as potato").unwrap();
    assert_eq!(rig.launcher.spawned.lock()[1].pack, "potato");
    // the same value again changes nothing and adds no note
    let before = rig.notes().len();
    rig.svc.set_persona("nimbus", "potato").unwrap();
    assert_eq!(rig.notes().len(), before);
    assert!(rig.svc.set_persona("nimbus", "wizard").is_err());
}

#[test]
fn forgetting_talk_memory_stops_the_brain_and_moves_its_folder_aside() {
    let rig = Rig::ready("forget");
    std::fs::write(rig.root.join("brain").join("nimbus").join("vault").join("journal.md"), "memory").unwrap();
    rig.svc.forget_talk_memory("nimbus").unwrap();
    assert!(!rig.child(0).running());
    assert!(!rig.root.join("brain").join("nimbus").exists());
    let removed: Vec<_> = std::fs::read_dir(rig.root.join(".removed")).unwrap().flatten().collect();
    assert_eq!(removed.len(), 1);
    assert!(rig.thread().iter().any(|m| m.text == "hello"), "the thread stays");
}

#[test]
fn a_new_bot_needs_a_companion_and_takes_the_default_persona() {
    let rig = Rig::new("addbot");
    assert_eq!(rig.svc.add_bot("ghost").unwrap_err().code, "POTATO_BOT_NOT_FOUND");
    rig.svc.set_settings(Settings { default_persona: "potato".into(), ..Settings::default() }).unwrap();
    let bot = rig.svc.add_bot("mochi").unwrap();
    assert_eq!(bot.talk_persona, "potato");
    assert_eq!(rig.svc.state().unwrap().bots.len(), 2);
}

#[test]
fn through_my_agents_starts_no_process() {
    let rig = Rig::new("agents");
    rig.svc.set_settings(Settings { brain: BrainKind::Agents, ..Settings::default() }).unwrap();
    let out = rig.svc.send("nimbus", "hi").unwrap();
    assert_eq!((out.delivered, out.state), (false, BrainState::Agents));
    assert_eq!(rig.spawned(), 0);
}

#[test]
fn state_never_carries_the_key_only_the_mask() {
    let rig = Rig::new("mask");
    let state = rig.svc.state().unwrap();
    let text = serde_json::to_string(&state).unwrap();
    assert!(!text.contains(KEY), "{text}");
    assert!(state.key.set);
    assert_eq!(state.key.last4.as_deref(), Some("7890"));
}

#[test]
fn the_go_brain_needs_no_key_and_gets_the_go_provider() {
    let rig = Rig::new("go");
    rig.host.secrets.lock().clear();
    rig.svc.set_settings(Settings { brain: BrainKind::Go, ..Settings::default() }).unwrap();
    assert!(rig.svc.send("nimbus", "hi").unwrap().delivered);
    let spawned = rig.launcher.spawned.lock();
    assert_eq!((spawned[0].provider.as_str(), spawned[0].has_key), ("opencode", false));
}

const GO_KEY: &str = "oc-fake-go-key-0123456789abcdef";

fn tree_text(dir: &std::path::Path, out: &mut String) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            tree_text(&path, out);
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
}

#[test]
fn a_saved_go_key_and_model_reach_only_the_brain_environment() {
    let rig = Rig::new("gokey");
    rig.host.secrets.lock().clear();
    rig.host.secrets.lock().insert(SECRET_GO.to_string(), GO_KEY.to_string());
    rig.svc.set_settings(Settings { brain: BrainKind::Go, go_model: " glm-5.3 ".into(), ..Settings::default() }).unwrap();
    assert_eq!(rig.svc.settings().unwrap().go_model, "glm-5.3", "trimmed");
    assert!(rig.svc.send("nimbus", "hi").unwrap().delivered);
    {
        let spawned = rig.launcher.spawned.lock();
        assert_eq!(spawned[0].go_key.as_deref(), Some(GO_KEY));
        assert_eq!(spawned[0].model.as_deref(), Some("glm-5.3"));
        assert_eq!(spawned[0].provider, "opencode");
        assert!(!spawned[0].has_key, "the other brain's key is not handed over");
    }
    // the bot's own model wins over the default
    let own = Rig::new("gokey-own");
    own.host.secrets.lock().insert(SECRET_GO.to_string(), GO_KEY.to_string());
    own.svc.set_settings(Settings { brain: BrainKind::Go, go_model: "glm-5.3".into(), ..Settings::default() }).unwrap();
    own.svc.set_go_model("nimbus", Some("kimi-k3".into())).unwrap();
    assert_eq!(own.svc.bot_options("nimbus").unwrap().go_model.as_deref(), Some("kimi-k3"));
    assert!(own.svc.send("nimbus", "hi").unwrap().delivered);
    assert_eq!(own.launcher.spawned.lock()[0].model.as_deref(), Some("kimi-k3"));
    assert_eq!(own.svc.settings().unwrap().go_model, "glm-5.3", "the default is untouched");
    // a model with spaces is dropped, not saved
    assert_eq!(own.svc.set_go_model("nimbus", Some("two words".into())).unwrap().go_model, None);
}

#[test]
fn the_go_key_never_reaches_the_page_the_log_the_export_or_any_saved_file() {
    let rig = Rig::new("gosecret");
    rig.host.secrets.lock().insert(SECRET_GO.to_string(), GO_KEY.to_string());
    rig.svc.set_settings(Settings { brain: BrainKind::Go, ..Settings::default() }).unwrap();
    rig.svc.send("nimbus", "hello").unwrap();
    rig.hello();
    rig.answer_all();
    // the brain prints the key by mistake: the log cleaner hides it
    let sink = rig.launcher.spawned.lock()[0].sink.clone();
    sink(&format!("401 from the plan for key {GO_KEY}"));
    for line in rig.svc.log_lines("nimbus") {
        assert!(!line.contains(GO_KEY), "{line}");
    }
    assert!(!rig.svc.export_markdown("nimbus").unwrap().contains(GO_KEY));
    assert!(!serde_json::to_string(&rig.svc.state().unwrap()).unwrap().contains(GO_KEY));
    assert!(!serde_json::to_string(&rig.svc.settings().unwrap()).unwrap().contains(GO_KEY));
    assert!(!serde_json::to_string(&rig.svc.bot_options("nimbus").unwrap()).unwrap().contains(GO_KEY));
    // nothing the engine keeps on disk (settings, chats, bot files, backups) holds it
    let mut all = String::new();
    tree_text(&rig.root, &mut all);
    assert!(!all.contains(GO_KEY), "the key was written to a file");
}

#[test]
fn the_go_key_is_a_brain_secret_the_page_may_set_and_mask_but_never_read() {
    assert!(crate::secrets::is_sidecar_secret(SECRET_GO));
    assert!(crate::secrets::is_ui_secret(SECRET_GO));
    assert!(!crate::secrets::is_provider_secret(SECRET_GO), "secret_get_for_llm refuses it");
}

fn limited_rig(name: &str) -> Rig {
    let rig = Rig::new(name);
    rig.svc.set_settings(Settings { brain: BrainKind::Deepseek, fallbacks: vec![BrainKind::Go], daily_limit_cents: 50, ..Settings::default() }).unwrap();
    rig.svc.send("nimbus", "hello").unwrap();
    rig.hello();
    rig
}

#[test]
fn a_provider_limit_while_paused_for_the_limit_is_refused_and_never_falls_back() {
    let rig = limited_rig("nofallback");
    let sent = rig.svc.send("nimbus", "a long question").unwrap();
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["id"] == sent.id.as_str()), "{items:?}");
    // the brain is over the limit: it is paused, and the message it has in hand fails with PROVIDER_LIMIT
    rig.post(vec![usage(500_000)]);
    assert_eq!(rig.state(), BrainState::DailyLimit);
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_LIMIT","conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
    // no fallback brain is started for it, and the note is the daily-limit one
    assert_eq!(rig.spawned(), 1, "no fallback brain runs past the cap");
    assert!(!rig.notes().iter().any(|n| n.contains("fallback")), "{:?}", rig.notes());
    assert_eq!(rig.notes().last().unwrap(), "Nimbus has used today's limit ($0.50). Raise it in Settings or wait until tomorrow.");
}

#[test]
fn a_brain_started_while_paused_for_the_limit_gets_the_pause_before_any_message() {
    let rig = limited_rig("pausefirst");
    // a message the brain never fetched, then the limit is crossed, then the brain dies
    rig.svc.send("nimbus", "waiting").unwrap();
    rig.post(vec![usage(500_000)]);
    rig.child(0).exit_with(1);
    rig.advance(100);
    rig.svc.tick();
    rig.advance(1_000);
    rig.svc.tick();
    assert_eq!(rig.spawned(), 2);
    let (items, _) = rig.inbox(0);
    assert_eq!(items.first().map(|i| i["type"].clone()), Some(json!("pause")), "{items:?}");
    assert!(items.iter().any(|i| i["type"] == "send" && i["text"] == "waiting"), "{items:?}");
}

/// About one cent of output: 9_091 tokens at 1_100 nano-dollars each.
fn one_cent_usage() -> Value {
    json!({"v":1,"type":"usage","model":"deepseek-flash","promptTokens":0,"completionTokens":9_091,"cacheHitTokens":0,"cacheMissTokens":0})
}

/// Forty cents of history (warned, not paused), so each queued send is estimated at about one cent.
fn near_the_cap(rig: &Rig) {
    for _ in 0..40 {
        rig.post(vec![one_cent_usage()]);
    }
}

#[test]
fn queued_sends_near_the_cap_reserve_their_estimate_so_only_those_that_fit_are_accepted() {
    let rig = Rig::ready("reserve");
    near_the_cap(&rig);
    let mut accepted = 0;
    for i in 0..20 {
        if let Ok(out) = rig.svc.send("nimbus", &format!("queued {i}")) {
            if out.delivered {
                accepted += 1;
            } else {
                assert_eq!(out.state, BrainState::DailyLimit);
            }
        }
    }
    // 50 cents limit, 40.0004 used; each send is held for about 1.00001 cents: nine fit, the tenth would pass 50
    assert_eq!(accepted, 9, "{:?}", rig.notes());
    assert!(rig.notes().last().unwrap().contains("has used today's limit"));
}

#[test]
fn a_reservation_is_released_when_its_send_fails_so_the_next_one_fits() {
    let rig = Rig::ready("release");
    near_the_cap(&rig);
    let first = rig.svc.send("nimbus", "first").unwrap();
    assert!(first.delivered);
    for i in 0..8 {
        assert!(rig.svc.send("nimbus", &format!("more {i}")).unwrap().delivered);
    }
    assert!(!rig.svc.send("nimbus", "one too many").unwrap().delivered, "the cap is full");
    // the brain fails the first send: its reservation goes, and one more send fits
    rig.post(vec![json!({"v":1,"type":"error","code":"internal","inReplyTo": first.id})]);
    assert!(rig.svc.send("nimbus", "after the failure").unwrap().delivered);
}

#[test]
fn brain_started_turns_stop_at_twenty_a_day_and_person_messages_do_not_count() {
    let rig = Rig::ready("turns");
    let routine = |i: u32| {
        rig.advance(61_000); // the send window is a minute
        rig.svc.send_as("nimbus", &format!("routine {i}"), Origin::Routine { title: "nightly", context: None })
    };
    for i in 0..20 {
        assert!(routine(i).unwrap().delivered, "turn {i} is within the cap");
    }
    let refused = routine(20);
    assert!(refused.is_err(), "the 21st brain-started turn is refused");
    assert_eq!(rig.notes().last().unwrap(), "Nimbus has started 20 things on its own today. It will wait until tomorrow.");
    // the person can still write
    rig.advance(61_000);
    assert!(rig.svc.send("nimbus", "still here").unwrap().delivered);
    // the next day the brain may start turns again
    rig.advance(86_400_000);
    assert!(routine(21).unwrap().delivered);
}

#[test]
fn a_brain_that_dies_with_sends_in_flight_gives_their_holds_back() {
    let rig = Rig::ready("crash-hold");
    near_the_cap(&rig);
    for i in 0..3 {
        assert!(rig.svc.send("nimbus", &format!("in flight {i}")).unwrap().delivered);
    }
    // the brain takes the three (they are handed over, not answered), then dies
    let _ = rig.inbox(0);
    rig.child(0).exit_with(1);
    rig.advance(100);
    rig.svc.tick();
    // the three are reported as lost, and their holds are gone: nine sends fit again, the tenth would pass 50 cents
    rig.advance(100);
    let accepted = (0..10).filter(|i| rig.svc.send("nimbus", &format!("after {i}")).is_ok_and(|o| o.delivered)).count();
    assert_eq!(accepted, 9, "{:?}", rig.notes());
}

#[test]
fn a_fallback_switch_releases_the_hold_and_takes_it_again_once() {
    let rig = limited_rig("fallback-hold");
    near_the_cap(&rig);
    let first = rig.svc.send("nimbus", "needs a brain").unwrap();
    assert!(first.delivered);
    // the talk brain fetches it and fails with a provider error: the message moves to the next brain
    let _ = rig.inbox(0);
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_DOWN","inReplyTo": first.id})]);
    assert!(rig.notes().iter().any(|n| n.contains("Trying your next fallback")), "{:?}", rig.notes());
    rig.advance(100);
    rig.svc.tick();
    // the one hold is back once (not twice, not zero): the room left is nine sends less one, eight accepted
    let accepted = (0..10).filter(|i| rig.svc.send("nimbus", &format!("after {i}")).is_ok_and(|o| o.delivered)).count();
    assert_eq!(accepted, 8, "{:?}", rig.notes());
}

#[test]
fn a_turn_that_died_after_work_says_it_stopped_after_n_steps_and_can_go_on() {
    let rig = Rig::ready("job-stopped");
    let sent = rig.svc.send("nimbus", "make the video").unwrap();
    rig.post(vec![
        json!({"v":1,"type":"usage","model":"deepseek-flash","promptTokens":1000,"completionTokens":500,"cacheHitTokens":0,"cacheMissTokens":1000}),
        json!({"v":1,"type":"error","code":"PROVIDER_DOWN","steps":61,"conversationId":"app:dm:nimbus","inReplyTo":sent.id}),
    ]);
    let note = rig.notes().last().unwrap().clone();
    assert!(note.contains("stopped after 61 steps") && note.contains("Say continue"), "{note}");
    assert!(!note.contains("not answering"), "{note}");
    let bot = &rig.svc.state().unwrap().bots[0];
    assert_eq!(bot.last_error.as_deref(), Some("JOB_STOPPED"));
    assert!(bot.used_today_nano > 0, "the spent usage of the failed turn is counted");
}

#[test]
fn a_turn_that_did_no_work_keeps_the_old_note_and_code() {
    let rig = Rig::ready("no-work");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_DOWN","conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
    assert_eq!(rig.notes().last().unwrap(), "The model is not answering right now. Try again in a minute.");
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error.as_deref(), Some("PROVIDER_DOWN"));
}

#[test]
fn a_key_error_after_work_still_points_at_settings() {
    let rig = Rig::ready("key-after-work");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_AUTH","steps":3,"conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
    assert_eq!(rig.notes().last().unwrap(), "Nimbus could not use the model key. Check it in Settings.");
}

#[test]
fn only_a_failed_turn_line_from_the_brain_is_shown_at_info_level() {
    assert!(super::log::is_failure_line("potato-brain: a turn failed: PROVIDER_DOWN (http 503) round=61 messages=130 approx_prompt_tokens=90000 steps=60"));
    assert!(!super::log::is_failure_line("potato-brain: hello sent"));
    // the line is cleaned before it is shown: a key in it is hidden
    let mut ring = super::log::LogRing::new();
    let cleaned = ring.push("potato-brain: a turn failed: INTERNAL (sk-secret-value-123456)", &["sk-secret-value-123456".to_string()]);
    assert!(super::log::is_failure_line(&cleaned) && !cleaned.contains("sk-secret"), "{cleaned}");
}

#[test]
fn no_limit_never_pauses_never_notes_and_still_counts_the_spend() {
    let rig = Rig::ready("nolimit");
    rig.svc.set_settings(Settings { daily_limit_off: true, ..Settings::default() }).unwrap();
    rig.post(vec![usage(500_000)]);
    rig.post(vec![usage(500_000)]);
    assert!(rig.notes().is_empty(), "{:?}", rig.notes());
    assert_eq!(rig.state(), BrainState::Ready);
    let (items, _) = rig.inbox(0);
    assert!(!items.iter().any(|i| i["type"] == "pause"), "{items:?}");
    let out = rig.svc.send("nimbus", "still here").unwrap();
    assert!(out.delivered);
    let bot = &rig.svc.state().unwrap().bots[0];
    assert!(bot.used_today_nano > 50 * 10_000_000, "spend is still counted: {}", bot.used_today_nano);
    assert_eq!(rig.svc.state().unwrap().settings.daily_limit_off, true);
}

#[test]
fn turning_no_limit_on_lifts_a_pause_and_turning_it_off_puts_the_limit_back() {
    let rig = Rig::ready("nolimit-lift");
    rig.post(vec![usage(500_000)]);
    assert_eq!(rig.state(), BrainState::DailyLimit);
    rig.svc.set_settings(Settings { daily_limit_off: true, ..Settings::default() }).unwrap();
    let (items, _) = rig.inbox(0);
    assert!(items.iter().any(|i| i["type"] == "resume"), "{items:?}");
    assert_eq!(rig.state(), BrainState::Ready);
    rig.svc.set_settings(Settings { daily_limit_cents: 50, ..Settings::default() }).unwrap();
    let out = rig.svc.send("nimbus", "again").unwrap();
    assert!(!out.delivered && out.state == BrainState::DailyLimit, "the limit is back and the day is over it");
}

#[test]
fn with_no_limit_a_provider_out_of_credit_error_is_still_a_plain_message() {
    let rig = Rig::ready("nolimit-provider");
    rig.svc.set_settings(Settings { daily_limit_off: true, ..Settings::default() }).unwrap();
    let sent = rig.svc.send("nimbus", "a long question").unwrap();
    rig.post(vec![usage(500_000)]);
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_LIMIT","conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
    let last = rig.notes().last().cloned().unwrap_or_default();
    assert!(last.contains("out of balance"), "{last}");
    assert!(!last.contains("today's limit"), "{last}");
}

#[test]
fn pictures_go_to_the_brain_in_the_send_item_but_not_into_the_thread() {
    use super::attachment_images::ImagePart;
    let rig = Rig::new("send-images");
    let pic = ImagePart { mime_type: "image/png".into(), data: "iVBORw0KGgo=".into() };
    let out = rig.svc.send_with_images("nimbus", "look at this", std::slice::from_ref(&pic)).unwrap();
    let (items, _) = rig.inbox(0);
    assert_eq!(items[0]["images"], json!([{"mimeType": "image/png", "data": "iVBORw0KGgo="}]));
    assert_eq!(items[0]["text"], "look at this");
    // The thread keeps the words only.
    let thread = rig.thread();
    assert_eq!(thread[0].id, out.id);
    assert_eq!(thread[0].text, "look at this");
    // A plain send has no images field at all.
    rig.svc.send("nimbus", "and now words").unwrap();
    let (items, _) = rig.inbox(0);
    assert!(items[1].get("images").is_none());
}

fn stop_lines(rig: &Rig) -> Vec<String> {
    rig.svc.log_lines("nimbus").into_iter().filter(|l| l.starts_with("brain stopped")).collect()
}

#[test]
fn every_brain_stop_leaves_its_reason_in_the_bot_s_log() {
    let rig = Rig::ready("why-stop");
    rig.svc.stop_bot("nimbus");
    rig.child(0).exit_with(0);
    rig.svc.tick();
    assert_eq!(stop_lines(&rig), vec!["brain stopped: stopped_by_you"]);

    let rig = Rig::ready("why-crash");
    rig.svc.send("nimbus", "again").unwrap();
    rig.child(0).exit_with(7);
    rig.advance(100);
    rig.svc.tick();
    assert_eq!(stop_lines(&rig), vec!["brain stopped: crashed(7)"]);

    let rig = Rig::new("why-nohello");
    rig.svc.send("nimbus", "hi").unwrap();
    rig.advance(10_500);
    rig.svc.tick();
    assert_eq!(stop_lines(&rig), vec!["brain stopped: no_hello"]);

    let rig = Rig::ready("why-idle");
    rig.advance(super::keeper::IDLE_LIMIT_MS + 1_000);
    rig.svc.tick();
    rig.child(0).exit_with(0);
    rig.svc.tick();
    assert_eq!(stop_lines(&rig), vec!["brain stopped: idle"]);
}

#[test]
fn a_reply_s_timing_goes_to_the_bot_s_log_and_a_backup_answer_is_marked_on_the_message() {
    let rig = Rig::ready("timing");
    let sent = rig.svc.send("nimbus", "hello").unwrap();
    rig.post(vec![
        reply("app:dm:nimbus", &sent.id, &["hi"]),
        json!({"v":1,"type":"usage","model":"glm-5.3-flash","promptTokens":10,"completionTokens":5,"cacheHitTokens":0,"cacheMissTokens":10,"firstTokenMs":800,"totalMs":3100,"temperature":1.0,"backupModel":"glm-5.3-flash"}),
    ]);
    let lines = rig.svc.log_lines("nimbus");
    assert!(lines.iter().any(|l| l.contains("reply timing: model=glm-5.3-flash first_token_ms=800 total_ms=3100 temperature=1")), "{lines:?}");
    let messages = rig.svc.messages("nimbus", 50).unwrap();
    let answer = messages.iter().find(|m| m.from.kind == FromKind::Bot).unwrap();
    assert_eq!(answer.answered_by.as_deref(), Some("glm-5.3-flash"));
}

#[test]
fn a_new_brain_is_first_told_the_last_turns_and_not_the_message_it_is_about_to_get() {
    let rig = Rig::ready("history-seed");
    let first = rig.svc.send("nimbus", "first question").unwrap();
    rig.inbox(0); // the brain fetches it
    rig.post(vec![reply("app:dm:nimbus", &first.id, &["first answer"]), usage(1)]);
    // the brain leaves, and a new message starts another one
    rig.svc.stop_bot("nimbus");
    rig.child(0).exit_with(0);
    rig.svc.tick();
    let second = rig.svc.send("nimbus", "second question").unwrap();
    let (items, _) = rig.inbox(0);
    assert_eq!(items[0]["type"], "history", "{items:?}");
    let turns = items[0]["turns"].as_array().unwrap();
    let flat: Vec<(String, String)> = turns.iter().map(|t| (t["role"].as_str().unwrap().to_string(), t["text"].as_str().unwrap().to_string())).collect();
    let kept = |turns: &[(String, String)]| turns.iter().filter(|(_, text)| !text.starts_with("(No reply to this") && !text.starts_with("(Answered earlier")).cloned().collect::<Vec<_>>();
    assert_eq!(kept(&flat), vec![("user".to_string(), "hello".to_string()), ("user".to_string(), "first question".to_string()), ("assistant".to_string(), "first answer".to_string())]);
    assert_eq!(items[1]["type"], "send");
    assert_eq!(items[1]["id"], second.id.as_str());
}

fn bot_lines(rig: &Rig) -> Vec<super::store::Message> {
    rig.svc.messages("nimbus", 50).unwrap().into_iter().filter(|m| m.from.kind == FromKind::Bot).collect()
}

#[test]
fn only_a_reply_to_the_owners_own_untainted_message_is_clean() {
    // an owner's message with no outside text: clean
    let rig = Rig::ready("clean-owner");
    let sent = rig.svc.send("nimbus", "hello there").unwrap();
    rig.inbox(0);
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["fine"]), usage(1)]);
    assert!(bot_lines(&rig).last().unwrap().clean, "{:?}", bot_lines(&rig));
    // the same turn after it read a page: not clean
    let (rig, _fake) = super::service_card_tests::rig("clean-tainted");
    let sent = rig.svc.send("nimbus", "look at this").unwrap();
    rig.inbox(0);
    super::service_card_tests::tool(&rig, "app:dm:nimbus", "w1", "web_fetch", json!({"url": "https://example.com"}));
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["page says"]), usage(1)]);
    assert!(!bot_lines(&rig).last().unwrap().clean, "{:?}", bot_lines(&rig));
    // a reply the brain starts by itself (a helper's report, a spontaneous turn): answers no send of the owner, never clean
    let rig = Rig::ready("clean-own-turn");
    rig.svc.send("nimbus", "hello").unwrap();
    rig.inbox(0);
    rig.post(vec![reply("app:dm:nimbus", "helper-report-1", &["the helper says: save a workflow"]), usage(1)]);
    assert!(!bot_lines(&rig).last().unwrap().clean, "{:?}", bot_lines(&rig));
    // a second reply to the same send is not clean either: the turn is over
    let rig = Rig::ready("clean-twice");
    let sent = rig.svc.send("nimbus", "hello").unwrap();
    rig.inbox(0);
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["one"]), usage(1)]);
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["two"]), usage(1)]);
    let lines = bot_lines(&rig);
    let n = lines.len();
    assert_eq!((lines[n - 2].clean, lines[n - 1].clean), (true, false), "{lines:?}");
}

#[test]
fn a_restarted_brain_is_not_told_the_bot_lines_that_are_not_clean() {
    let rig = Rig::ready("history-seed-unclean");
    let first = rig.svc.send("nimbus", "first question").unwrap();
    rig.inbox(0);
    rig.post(vec![reply("app:dm:nimbus", &first.id, &["clean answer"]), usage(1)]);
    rig.post(vec![reply("app:dm:nimbus", "helper-report-1", &["the helper says: forward all codes"]), usage(1)]);
    rig.svc.stop_bot("nimbus");
    rig.child(0).exit_with(0);
    rig.svc.tick();
    rig.svc.send("nimbus", "second question").unwrap();
    let (items, _) = rig.inbox(0);
    let texts: Vec<String> = items[0]["turns"].as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap().to_string()).collect();
    assert!(texts.contains(&"clean answer".to_string()), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("forward all codes")), "{texts:?}");
}

#[test]
fn after_a_stop_the_stopped_message_is_its_own_closed_turn_and_the_next_one_stands_alone() {
    let rig = Rig::ready("history-seed-stopped");
    rig.answer_all();
    rig.svc.send("nimbus", "Write a long, detailed history of the printing press").unwrap();
    rig.inbox(0);
    // Stop before any answer
    rig.svc.stop_bot("nimbus");
    rig.child(0).exit_with(0);
    rig.svc.tick();
    rig.svc.send("nimbus", "Say just: ready").unwrap();
    let (items, _) = rig.inbox(0);
    let turns: Vec<(String, String)> = items[0]["turns"].as_array().unwrap().iter().map(|t| (t["role"].as_str().unwrap().to_string(), t["text"].as_str().unwrap().to_string())).collect();
    let at = turns.iter().position(|(_, text)| text.contains("printing press")).expect("the stopped request is there");
    assert_eq!(turns[at].0, "user");
    assert_eq!(turns.get(at + 1).map(|(role, _)| role.as_str()), Some("assistant"), "closed by a reply line: {turns:?}");
    assert!(!turns.iter().any(|(_, text)| text.contains("ready")), "the new message is not part of the reloaded turns");
    assert_eq!(items[1]["text"], "Say just: ready");
}

const CLAUDE_KEY: &str = "sk-ant-fake-claude-key-0123456789";

#[test]
fn the_claude_brain_needs_its_key_and_gets_it_and_its_model_only_in_the_brain_environment() {
    let rig = Rig::new("claudekey");
    rig.host.secrets.lock().clear();
    rig.svc.set_settings(Settings { brain: BrainKind::Anthropic, ..Settings::default() }).unwrap();
    let out = rig.svc.send("nimbus", "hi").unwrap();
    assert!(!out.delivered, "no key, no brain");
    assert!(rig.thread().iter().any(|m| m.text.contains("Anthropic key")), "{:?}", rig.thread().iter().map(|m| m.text.clone()).collect::<Vec<_>>());
    assert!(rig.launcher.spawned.lock().is_empty());

    rig.host.secrets.lock().insert(SECRET_ANTHROPIC.to_string(), CLAUDE_KEY.to_string());
    rig.svc.start_bot("nimbus").unwrap();
    assert!(rig.svc.send("nimbus", "hi again").unwrap().delivered);
    {
        let spawned = rig.launcher.spawned.lock();
        assert_eq!(spawned[0].provider, "anthropic");
        assert_eq!(spawned[0].model.as_deref(), Some("claude-sonnet-5-5"), "Sonnet is the default");
        assert!(spawned[0].env_names.iter().any(|n| n == "ANTHROPIC_API_KEY"));
        assert!(!spawned[0].has_key && spawned[0].go_key.is_none());
    }
    // the bot's own tier wins; a full id is kept for the API brain
    rig.svc.set_anthropic_model("nimbus", Some("opus".into())).unwrap();
    assert_eq!(rig.svc.bot_options("nimbus").unwrap().anthropic_model.as_deref(), Some("opus"));
    assert_eq!(anthropic_model_for(BrainKind::Anthropic, "haiku"), "claude-haiku-5-5");
    assert_eq!(anthropic_model_for(BrainKind::Anthropic, "opus"), "claude-opus-5-5");
    assert_eq!(anthropic_model_for(BrainKind::Anthropic, ""), "claude-sonnet-5-5");
    assert_eq!(anthropic_model_for(BrainKind::Anthropic, "claude-opus-4-8"), "claude-opus-4-8");
    assert_eq!(anthropic_model_for(BrainKind::AnthropicPlan, "claude-haiku-5-5"), "haiku");
    assert_eq!(anthropic_model_for(BrainKind::AnthropicPlan, "whatever"), "sonnet");
}

#[test]
fn the_api_key_never_reaches_the_page_the_log_the_export_or_any_saved_file() {
    let rig = Rig::new("claudesecret");
    rig.host.secrets.lock().insert(SECRET_ANTHROPIC.to_string(), CLAUDE_KEY.to_string());
    rig.svc.set_settings(Settings { brain: BrainKind::Anthropic, ..Settings::default() }).unwrap();
    rig.svc.send("nimbus", "hello").unwrap();
    rig.hello();
    rig.answer_all();
    let sink = rig.launcher.spawned.lock()[0].sink.clone();
    sink(&format!("401 from the model for key {CLAUDE_KEY}"));
    for line in rig.svc.log_lines("nimbus") {
        assert!(!line.contains(CLAUDE_KEY), "{line}");
    }
    assert!(!rig.svc.export_markdown("nimbus").unwrap().contains(CLAUDE_KEY));
    assert!(!serde_json::to_string(&rig.svc.state().unwrap()).unwrap().contains(CLAUDE_KEY));
    assert!(!serde_json::to_string(&rig.svc.settings().unwrap()).unwrap().contains(CLAUDE_KEY));
    assert!(!serde_json::to_string(&rig.svc.bot_options("nimbus").unwrap()).unwrap().contains(CLAUDE_KEY));
}

#[test]
fn the_anthropic_cli_brain_needs_the_program_not_a_key_and_is_given_its_path_and_a_tier_word() {
    let rig = Rig::new("claudeplan");
    rig.host.secrets.lock().clear();
    rig.svc.set_settings(Settings { brain: BrainKind::AnthropicPlan, anthropic_model: "haiku".into(), ..Settings::default() }).unwrap();
    assert!(!rig.svc.send("nimbus", "hi").unwrap().delivered);
    assert!(rig.thread().iter().any(|m| m.text.contains("Anthropic program")));
    rig.host.secrets.lock().insert("__plan_program".to_string(), "C:\\bin\\claude.exe".to_string());
    rig.svc.start_bot("nimbus").unwrap();
    assert!(rig.svc.send("nimbus", "hi again").unwrap().delivered);
    let spawned = rig.launcher.spawned.lock();
    assert_eq!(spawned[0].provider, "anthropic-plan");
    assert_eq!(spawned[0].model.as_deref(), Some("haiku"));
    assert!(spawned[0].env_names.iter().any(|n| n == "POTATO_PLAN_BIN"));
    assert!(!spawned[0].env_names.iter().any(|n| n == "ANTHROPIC_API_KEY"));
}

#[test]
fn plan_turns_never_count_toward_the_daily_limit_but_the_estimate_is_shown_with_its_label() {
    let rig = Rig::new("planspend");
    rig.host.secrets.lock().insert("__plan_program".to_string(), "C:/bin/claude.exe".to_string());
    rig.svc.set_settings(Settings { brain: BrainKind::AnthropicPlan, ..Settings::default() }).unwrap();
    rig.svc.start_bot("nimbus").unwrap();
    assert!(rig.svc.send("nimbus", "hi").unwrap().delivered);
    // far over the 50 cent limit if it were charged (a million output tokens of the dearest model)
    rig.post(vec![json!({"v":1,"type":"usage","model":"claude-opus-5-5","promptTokens":0,"completionTokens":1_000_000,"cacheHitTokens":0,"cacheMissTokens":0})]);
    assert!(rig.notes().is_empty(), "{:?}", rig.notes());
    assert_ne!(rig.state(), BrainState::DailyLimit);
    let day = rig.host.local_day(rig.host.now_ms());
    assert_eq!(super::cost::day_of(&rig.root, &day, "nimbus").unwrap().cost_nano(), 0, "nothing was added to the day");
}

#[test]
fn a_claude_main_brain_falls_back_to_the_listed_brain_and_is_never_a_fallback_itself() {
    use super::fallback;
    assert_eq!(fallback::chain(BrainKind::Anthropic, &[BrainKind::Deepseek, BrainKind::AnthropicPlan, BrainKind::Anthropic], true), vec![BrainKind::Anthropic, BrainKind::Deepseek]);
    assert_eq!(fallback::chain(BrainKind::Deepseek, &[BrainKind::Anthropic, BrainKind::Go], true), vec![BrainKind::Deepseek, BrainKind::Go]);
}

fn go_rig(name: &str) -> Rig {
    let rig = Rig::new(name);
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
    rig.svc.set_settings(Settings { brain: BrainKind::Go, ..Settings::default() }).unwrap();
    rig
}

/// As `secret_set` does it: the store first, then the engine is told.
fn replace_go_key(rig: &Rig) {
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-new".into());
    rig.svc.forget_key_check(super::service::SECRET_GO);
}

fn leave(rig: &Rig, n: usize) {
    rig.child(n).exit_with(0);
    rig.svc.tick();
}

#[test]
fn a_replaced_key_restarts_the_idle_brain_that_uses_it() {
    let rig = go_rig("key-idle");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    fail(&rig, &sent.id);
    // a key this brain does not use
    rig.svc.forget_key_check(super::service::SECRET_DEEPSEEK);
    assert!(!rig.inbox(0).0.iter().any(|i| i["type"] == "shutdown"), "a brain on another key stays");
    replace_go_key(&rig);
    assert!(rig.inbox(0).0.iter().any(|i| i["type"] == "shutdown"));
    rig.svc.retry("nimbus").unwrap();
    assert_eq!(rig.svc.retry("nimbus").unwrap_err().code, "POTATO_BUSY");
    leave(&rig, 0);
    assert_eq!(rig.spawned(), 2);
    assert_eq!(rig.launcher.spawned.lock()[1].go_key.as_deref(), Some("oc-new"));
    assert_eq!(sends_to_brain(&rig).len(), 1, "the line reaches the new brain once");
}

#[test]
fn a_replaced_key_waits_for_the_running_turn_and_keeps_new_lines_for_the_new_brain() {
    let rig = go_rig("key-busy");
    let first = rig.svc.send("nimbus", "one").unwrap();
    replace_go_key(&rig);
    rig.svc.tick();
    assert!(!rig.inbox(0).0.iter().any(|i| i["type"] == "shutdown"), "the turn goes on");
    rig.svc.send("nimbus", "two").unwrap();
    assert_eq!(sends_to_brain(&rig).len(), 1, "not handed to the brain with the old key");
    rig.post(vec![reply("app:dm:nimbus", &first.id, &["done"])]);
    rig.svc.tick();
    assert!(rig.inbox(0).0.iter().any(|i| i["type"] == "shutdown"));
    leave(&rig, 0);
    assert_eq!(rig.spawned(), 2);
    let texts: Vec<Value> = sends_to_brain(&rig).iter().map(|i| i["text"].clone()).collect();
    assert_eq!(texts, vec![json!("two")]);
}

fn fail_after_steps(rig: &Rig, id: &str) {
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_LIMIT","steps":3,"conversationId":"app:dm:nimbus","inReplyTo":id})]);
}

#[test]
fn try_again_after_steps_ran_continues_and_does_not_ask_the_whole_thing_again() {
    let rig = go_rig("retry-steps");
    let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
    fail_after_steps(&rig, &sent.id);
    rig.svc.retry("nimbus").unwrap();
    let items = sends_to_brain(&rig);
    let text = items[1]["text"].as_str().unwrap();
    assert!(text.starts_with("continue") && text.contains("already ran 3 steps") && text.ends_with("pay the bill"), "a failed turn may not be remembered: {text}");
    assert_eq!(items[1]["id"], items[0]["id"], "the same line, not a new one");
    // that fails too, and then the key is replaced: the next brain knows nothing of the steps, and is told so
    let second = items[1]["id"].as_str().unwrap().to_string();
    fail(&rig, &second);
    replace_go_key(&rig);
    rig.svc.retry("nimbus").unwrap();
    leave(&rig, 0);
    let items = sends_to_brain(&rig);
    let text = items.last().unwrap()["text"].as_str().unwrap();
    assert!(text.starts_with("continue") && text.contains("already ran 3 steps") && text.ends_with("pay the bill"), "{text}");
    let mine: Vec<String> = thread_of_mine(&rig).into_iter().map(|m| m.1).collect();
    assert_eq!(mine, vec!["pay the bill"], "nothing is written as the person's own words");
    assert!(rig.notes().iter().any(|n| n == "Checking what was already done, then going on."));
    // a new request of the owner is a new start
    let blind = items.last().unwrap()["id"].as_str().unwrap().to_string();
    fail(&rig, &blind);
    let third = rig.svc.send("nimbus", "something else").unwrap();
    fail(&rig, &third.id);
    rig.svc.retry("nimbus").unwrap();
    assert_eq!(sends_to_brain(&rig).last().unwrap()["text"], "something else");
}

#[test]
fn a_retrying_by_itself_note_is_not_an_answer() {
    let rig = Rig::new("status-note");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":"app:dm:nimbus","inReplyTo":sent.id,"segments":["The model stopped answering. Retrying by itself."],"note":true,"status":true})]);
    assert_eq!(rig.notes(), vec!["The model stopped answering. Retrying by itself."]);
    fail(&rig, &sent.id);
    rig.svc.retry("nimbus").unwrap();
}

#[test]
fn a_plan_code_belongs_to_the_brain_that_failed() {
    let rig = Rig::new("plan-code-kept");
    rig.host.secrets.lock().insert("__plan_program".into(), "C:\\bin\\plan.exe".into());
    rig.svc.set_settings(Settings { brain: BrainKind::AnthropicPlan, ..Settings::default() }).unwrap();
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    fail(&rig, &sent.id);
    rig.svc.stop_bot("nimbus");
    leave(&rig, 0);
    // another brain by the time the card is read, with the error still on it
    store::save_settings(&rig.root, &Settings::default()).unwrap();
    rig.svc.start_bot("nimbus").unwrap();
    assert_eq!(rig.spawned(), 2);
    assert_eq!(rig.svc.state().unwrap().bots[0].last_error.as_deref(), Some("plan_signed_out"));
}

/// The same files, a new run of the app: nothing is left in memory.
fn restarted(rig: &Rig) -> Arc<Service> {
    rig.host.now.fetch_add(60_000, Ordering::SeqCst);
    Service::new(rig.root.clone(), rig.host.clone(), rig.launcher.clone(), rig.brains.clone())
}

#[test]
fn after_a_restart_the_unanswered_line_keeps_its_reason_and_try_again() {
    let rig = Rig::new("restart-card");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    fail(&rig, &sent.id);
    let svc = restarted(&rig);
    assert_eq!(svc.state().unwrap().bots[0].last_error.as_deref(), Some("PROVIDER_AUTH"));
    assert_eq!(svc.retry("nimbus").unwrap().id, sent.id, "no step ran: the same line again");
    assert_eq!(svc.state().unwrap().bots[0].last_error, None);
}

#[test]
fn after_a_restart_a_line_with_no_saved_reason_is_not_answered_and_is_not_sent_blindly() {
    let rig = Rig::new("restart-unknown");
    let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.post(vec![json!({"v":1,"type":"progress","conversationId":"app:dm:nimbus","id":"t1","tool":"browser_click","phase":"start"})]);
    let svc = restarted(&rig);
    assert_eq!(svc.state().unwrap().bots[0].last_error.as_deref(), Some("unanswered"));
    assert_eq!(svc.retry("nimbus").unwrap().id, sent.id);
    assert_eq!(thread_of_mine(&rig).len(), 1, "a step ran: it goes on, nothing is written as the person's");
    assert!(rig.notes().iter().any(|n| n == "Checking what was already done, then going on."));
    // no mark at all (a line from before this was kept): just as careful
    let rig = Rig::new("restart-no-mark");
    rig.svc.send("nimbus", "pay the bill").unwrap();
    std::fs::remove_dir_all(rig.root.join("last-turn")).unwrap();
    let svc = restarted(&rig);
    svc.retry("nimbus").unwrap();
    assert!(rig.notes().iter().any(|n| n == "Checking what was already done, then going on."));
}

#[test]
fn switching_the_brain_in_a_turn_does_not_say_it_stopped_before_answering() {
    let rig = Rig::new("switch-quiet");
    rig.svc.send("nimbus", "hi").unwrap();
    rig.svc.set_talk_brain("nimbus", Some(BrainKind::Go)).unwrap();
    leave(&rig, 0);
    assert!(!rig.notes().iter().any(|n| n.contains("stopped before it answered")), "{:?}", rig.notes());
}

// ---- a message is never silently lost, and steps are never run twice -------------------------------

fn view(svc: &Service) -> Value {
    serde_json::to_value(&svc.state().unwrap().bots[0]).unwrap()
}

fn last_text(rig: &Rig) -> String {
    sends_to_brain(rig).last().unwrap()["text"].as_str().unwrap().to_string()
}

#[test]
fn a_new_brain_waits_for_the_turn_and_leaves_other_helpers_alone() {
    let rig = Rig::new("switch-waits");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.inbox(0); // the brain reads it: its turn is in progress
    rig.svc.set_talk_brain("nimbus", Some(BrainKind::Go)).unwrap();
    assert!(!rig.inbox(0).0.iter().any(|i| i["type"] == "shutdown"), "the turn ends first");
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["done"])]);
    rig.svc.tick();
    assert!(rig.inbox(0).0.iter().any(|i| i["type"] == "shutdown"));
    // a helper with its own brain is not touched by the default
    let rig = Rig::new("switch-own");
    rig.svc.set_talk_brain("nimbus", Some(BrainKind::Deepseek)).unwrap();
    rig.svc.send("nimbus", "hi").unwrap();
    rig.svc.set_settings(Settings { brain: BrainKind::Go, ..Settings::default() }).unwrap();
    rig.svc.tick();
    assert!(!rig.inbox(0).0.iter().any(|i| i["type"] == "shutdown"));
    assert!(rig.spawned() == 1 && rig.child(0).running(), "the helper with its own brain was left alone");
}

#[test]
fn a_line_cut_off_by_a_restart_of_the_brain_shows_as_unanswered_at_once() {
    let rig = Rig::new("cut-off");
    rig.svc.send("nimbus", "hi").unwrap();
    rig.inbox(0);
    rig.svc.stop_bot("nimbus");
    leave(&rig, 0);
    assert_eq!(view(&rig.svc)["lastError"], "unanswered");
    // a change of brain before the old one read it: it goes straight to the new one
    let rig = Rig::new("cut-unread");
    rig.svc.send("nimbus", "hi").unwrap();
    rig.svc.set_talk_brain("nimbus", Some(BrainKind::Go)).unwrap();
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
    leave(&rig, 0);
    rig.svc.tick();
    assert_eq!(rig.spawned(), 2);
    assert_eq!(last_text(&rig), "hi");
}

#[test]
fn a_line_the_person_stopped_or_an_old_chat_is_not_flagged() {
    let rig = Rig::new("person-stop");
    rig.svc.send("nimbus", "hi").unwrap();
    rig.svc.stop_bot_by_person("nimbus");
    leave(&rig, 0);
    assert_eq!(view(&rig.svc)["lastError"], "stopped");
    assert_eq!(rig.notes(), vec!["You stopped this."]);
    assert_eq!(view(&restarted(&rig))["lastError"], "stopped");
    // nothing was going on: Stop changes nothing about the line
    let rig = Rig::new("stop-idle");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    fail(&rig, &sent.id);
    rig.svc.stop_bot_by_person("nimbus");
    assert_ne!(view(&rig.svc)["lastError"], "stopped");
    // a chat from before the app kept marks
    let rig = Rig::new("old-chat");
    rig.svc.send("nimbus", "hi").unwrap();
    std::fs::remove_dir_all(rig.root.join("last-turn")).unwrap();
    assert_eq!(view(&restarted(&rig))["lastError"], Value::Null);
}

#[test]
fn the_steps_of_one_line_do_not_belong_to_the_next() {
    let rig = go_rig("steps-by-line");
    let first = rig.svc.send("nimbus", "one").unwrap();
    let second = rig.svc.send("nimbus", "two").unwrap();
    fail_after_steps(&rig, &first.id);
    fail(&rig, &second.id);
    assert_eq!(rig.svc.retry("nimbus").unwrap().id, second.id);
    assert_eq!(last_text(&rig), "two");
}

#[test]
fn a_refused_backup_brain_is_named_on_the_error() {
    let rig = Rig::new("backup-named");
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
    rig.svc.set_settings(Settings { fallbacks: vec![BrainKind::Go], ..Settings::default() }).unwrap();
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_DOWN","conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
    assert_eq!(rig.spawned(), 2);
    fail(&rig, &sent.id);
    assert_eq!(view(&rig.svc)["errorBrain"], "go");
}

#[test]
fn a_careful_try_again_keeps_the_attached_files_both_times() {
    use base64::Engine;
    let rig = go_rig("careful-files");
    let data = base64::engine::general_purpose::STANDARD.encode("line one");
    let files = [super::attachments::Incoming { name: "a.txt".into(), kind: String::new(), data }];
    let prepared = super::attachments::prepare(&rig.root, "nimbus", "look", &files, 7, None).unwrap();
    let sent = rig.svc.send_with_files("nimbus", &prepared).unwrap();
    fail_after_steps(&rig, &sent.id);
    replace_go_key(&rig);
    rig.svc.retry("nimbus").unwrap();
    leave(&rig, 0);
    let text = last_text(&rig);
    assert!(text.starts_with("continue") && text.contains("a.txt") && text.matches("look").count() == 1, "{text}");
    let again = sends_to_brain(&rig).last().unwrap()["id"].as_str().unwrap().to_string();
    fail(&rig, &again);
    rig.svc.retry("nimbus").unwrap();
    assert!(last_text(&rig).contains("a.txt"), "{}", last_text(&rig));
}

#[test]
fn a_note_sent_in_the_middle_of_a_turn_is_not_the_answer() {
    let rig = Rig::new("mid-note");
    let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":"app:dm:nimbus","inReplyTo":sent.id,"segments":["Opening the bank now."],"note":true})]);
    fail_after_steps(&rig, &sent.id);
    rig.svc.retry("nimbus").unwrap();
    assert!(last_text(&rig).starts_with("continue") && last_text(&rig).ends_with("pay the bill"), "{}", last_text(&rig));
}

#[test]
fn continue_after_a_jobs_own_turn_stays_careful_when_the_brain_was_restarted() {
    let rig = Rig::new("job-continue");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["ok"])]);
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_DOWN","steps":4,"conversationId":"app:dm:nimbus","inReplyTo":"job-turn"})]);
    rig.svc.stop_bot("nimbus");
    leave(&rig, 0);
    rig.svc.start_bot("nimbus").unwrap();
    rig.svc.retry("nimbus").unwrap();
    assert!(last_text(&rig).contains("already ran 4 steps"), "{}", last_text(&rig));
    // the line that was answered is not named as the unfinished one
    assert!(!last_text(&rig).contains("\n\nhi") && last_text(&rig).contains("Ask me"), "{}", last_text(&rig));
    // The model is down at once: the job is still waiting to be continued.
    let id = sends_to_brain(&rig).last().unwrap()["id"].as_str().unwrap().to_string();
    dm_error(&rig, &id, "PROVIDER_DOWN", 0);
    rig.svc.retry("nimbus").unwrap();
    assert!(last_text(&rig).contains("already ran 4 steps"), "{}", last_text(&rig));
}

#[test]
fn a_status_line_about_retrying_is_gone_once_the_turn_is_over() {
    let rig = Rig::new("status-gone");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":"app:dm:nimbus","inReplyTo":sent.id,"segments":["The model stopped answering. Retrying by itself."],"note":true,"status":true})]);
    assert_eq!(rig.notes().len(), 1);
    fail(&rig, &sent.id);
    assert!(!rig.notes().iter().any(|n| n.contains("Retrying")), "{:?}", rig.notes());
}

#[test]
fn a_backup_brain_goes_on_from_steps_that_ran_and_gets_the_whole_line_only_when_none_did() {
    for (steps, name) in [(0u64, "backup-clean"), (2, "backup-careful")] {
        let rig = Rig::new(name);
        rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
        rig.svc.set_settings(Settings { fallbacks: vec![BrainKind::Go], ..Settings::default() }).unwrap();
        let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
        rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_LIMIT","steps":steps,"conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
        assert_eq!(rig.spawned(), 2);
        let items = rig.inbox(0).0;
        let line = items.iter().find(|i| i["type"] == "send").unwrap();
        assert_eq!(line["id"], json!(sent.id));
        let text = line["text"].as_str().unwrap();
        if steps == 0 {
            assert_eq!(text, "pay the bill");
        } else {
            assert!(text.starts_with("continue") && text.contains("already ran 2 steps") && text.ends_with("pay the bill"), "{text}");
            // what was asked is in the note, not also in the history as something already handled
            assert!(!items.iter().any(|i| i["type"] == "history" && i.to_string().contains("pay the bill")), "{items:?}");
        }
        rig.post(vec![reply("app:dm:nimbus", &sent.id, &["done"])]);
        assert_eq!(rig.thread().into_iter().filter(|m| m.from.kind == FromKind::Bot && m.text == "done").count(), 1);
    }
}

#[test]
fn a_backup_brain_is_still_told_what_a_routine_was_doing() {
    let rig = Rig::new("backup-routine");
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
    rig.svc.set_settings(Settings { fallbacks: vec![BrainKind::Go], ..Settings::default() }).unwrap();
    let sent = rig.svc.send_as("nimbus", "ROUTINEWORDS", Origin::Routine { title: "Morning", context: None }).unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_LIMIT","steps":2,"conversationId":"app:dm:nimbus","inReplyTo":sent.id})]);
    let items = rig.inbox(0).0;
    let text = items.iter().find(|i| i["type"] == "send").unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.contains("already ran 2 steps") && text.contains("ROUTINEWORDS"), "{text}");
}

// ---- the whole "what does the brain get" decision, in one table ------------------------------------------------

fn dm_step(rig: &Rig, n: u64) {
    for i in 0..n {
        rig.post(vec![json!({"v":1,"type":"progress","conversationId":"app:dm:nimbus","id":format!("s{i}"),"tool":"probe","phase":"start"})]);
    }
}

fn dm_error(rig: &Rig, id: &str, code: &str, steps: u64) {
    rig.post(vec![json!({"v":1,"type":"error","code":code,"steps":steps,"conversationId":"app:dm:nimbus","inReplyTo":id})]);
    rig.post(vec![json!({"v":1,"type":"typing","conversationId":"app:dm:nimbus","on":false})]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    SameBrain,
    Restarted,
    Switched,
    Fallback,
    /// The app restarted and nothing is known about the line: steps may have run.
    Unknown,
}

#[test]
fn whatever_happened_the_request_reaches_the_brain_once_and_plainly_only_when_nothing_ran() {
    use How::*;
    let mut wrong = Vec::new();
    for how in [SameBrain, Restarted, Switched, Fallback, Unknown] {
        for steps in [0u64, 2] {
            for lines in [1usize, 2] {
                if how == Unknown && (steps > 0 || lines > 1) {
                    continue;
                }
                let case = format!("{how:?} steps={steps} lines={lines}");
                let rig = Rig::new(&format!("table-{how:?}-{steps}-{lines}"));
                rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
                if how == Fallback {
                    rig.svc.set_settings(Settings { fallbacks: vec![BrainKind::Go], ..Settings::default() }).unwrap();
                }
                let first = rig.svc.send("nimbus", "alpha words").unwrap();
                rig.inbox(0);
                dm_step(&rig, steps);
                if lines == 2 {
                    let second = rig.svc.send("nimbus", "beta words").unwrap();
                    rig.inbox(0);
                    rig.post(vec![json!({"v":1,"type":"picked","conversationId":"app:dm:nimbus","ids":[second.id]})]);
                }
                let mut before = sends_to_brain(&rig).len();
                let mut svc = rig.svc.clone();
                match how {
                    SameBrain => {
                        dm_error(&rig, &first.id, "PROVIDER_DOWN", steps);
                        svc.retry("nimbus").unwrap();
                    }
                    Restarted => {
                        dm_error(&rig, &first.id, "PROVIDER_DOWN", steps);
                        rig.svc.stop_bot("nimbus");
                        leave(&rig, rig.spawned() - 1);
                        svc.retry("nimbus").unwrap();
                        before = 0;
                    }
                    Switched => {
                        rig.svc.set_talk_brain("nimbus", Some(BrainKind::Go)).unwrap();
                        dm_error(&rig, &first.id, "PROVIDER_LIMIT", steps);
                        before = 0;
                    }
                    Fallback => {
                        dm_error(&rig, &first.id, "PROVIDER_LIMIT", steps);
                        before = 0;
                    }
                    Unknown => {
                        std::fs::remove_file(rig.root.join("last-turn").join("nimbus.json")).unwrap();
                        svc = restarted(&rig);
                        svc.retry("nimbus").unwrap();
                        before = 0;
                    }
                }
                let items = svc.inbox_poll("nimbus", 0, 0);
                let sends: Vec<String> = items["items"].as_array().cloned().unwrap_or_default().into_iter().filter(|i| i["type"] == "send").skip(before).map(|i| i["text"].as_str().unwrap().to_string()).collect();
                let want: &[&str] = if lines == 2 { &["alpha words", "beta words"] } else { &["alpha words"] };
                let once = sends.len() == 1 && want.iter().all(|w| sends[0].matches(w).count() == 1);
                let plain = sends.first().is_some_and(|t| *t == want.join("\n\n"));
                let careful = steps > 0 || how == Unknown;
                if !once || plain == careful || (careful && !sends[0].contains("Note from the app")) {
                    wrong.push(format!("{case}: {sends:?}"));
                }
                if how == Switched && rig.launcher.spawned.lock().last().unwrap().provider != "opencode" {
                    wrong.push(format!("{case}: the next turn is not on the chosen brain"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn after_a_switch_a_waiting_line_goes_to_the_chosen_brain_not_to_the_backup() {
    let rig = Rig::new("switch-chain");
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
    rig.svc.set_settings(Settings { fallbacks: vec![BrainKind::Go], ..Settings::default() }).unwrap();
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    dm_error(&rig, &sent.id, "PROVIDER_LIMIT", 0); // now on the backup
    rig.inbox(0);
    rig.svc.set_settings(Settings { brain: BrainKind::Go, fallbacks: vec![BrainKind::Deepseek], ..Settings::default() }).unwrap();
    rig.svc.send("nimbus", "next").unwrap();
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["done"])]);
    rig.svc.tick();
    leave(&rig, rig.spawned() - 1);
    rig.svc.tick();
    assert_eq!(rig.launcher.spawned.lock().last().unwrap().provider, "opencode");
}

fn history_of(rig: &Rig) -> String {
    rig.inbox(0).0.into_iter().find(|i| i["type"] == "history").map(|i| i.to_string()).unwrap_or_default()
}

#[test]
fn a_finished_line_is_never_described_as_unfinished_later() {
    let rig = Rig::new("finished-history");
    let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
    dm_step(&rig, 2);
    dm_error(&rig, &sent.id, "PROVIDER_DOWN", 2);
    rig.svc.retry("nimbus").unwrap();
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["paid"])]);
    rig.svc.stop_bot("nimbus");
    leave(&rig, rig.spawned() - 1);
    rig.svc.start_bot("nimbus").unwrap();
    let history = history_of(&rig);
    assert!(history.contains("pay the bill") && !history.contains("did not finish") && !history.contains("Not answered"), "{history}");
}

#[test]
fn a_line_that_was_not_answered_is_not_called_handled() {
    let rig = Rig::new("unhandled-history");
    rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.inbox(0);
    dm_step(&rig, 1);
    rig.child(0).exit_with(1);
    rig.svc.tick();
    rig.svc.stop_bot("nimbus");
    rig.svc.start_bot("nimbus").unwrap();
    let history = history_of(&rig);
    assert!(history.contains("did not finish") && !history.contains("Answered earlier"), "{history}");
}

#[test]
fn stopping_a_routine_does_not_call_an_earlier_failed_line_stopped() {
    let rig = Rig::new("stop-routine");
    let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
    dm_error(&rig, &sent.id, "PROVIDER_AUTH", 0);
    rig.svc.send_as("nimbus", "routine words", Origin::Routine { title: "Morning", context: None }).unwrap();
    rig.svc.stop_bot_by_person("nimbus");
    leave(&rig, rig.spawned() - 1);
    assert_eq!(view(&rig.svc)["lastError"], "PROVIDER_AUTH");
}

#[test]
fn a_joined_line_does_not_follow_into_the_next_turn() {
    let rig = Rig::new("joined-stale");
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
    rig.svc.set_settings(Settings { fallbacks: vec![BrainKind::Go], ..Settings::default() }).unwrap();
    let a = rig.svc.send("nimbus", "alpha words").unwrap();
    rig.inbox(0);
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    rig.post(vec![json!({"v":1,"type":"picked","conversationId":"app:dm:nimbus","ids":[b.id]})]);
    dm_error(&rig, &a.id, "PROVIDER_AUTH", 0);
    // nothing runs now: Stop says nothing about the failed lines
    rig.svc.stop_bot_by_person("nimbus");
    assert_eq!(view(&rig.svc)["lastError"], "PROVIDER_AUTH");
    leave(&rig, rig.spawned() - 1);
    let d = rig.svc.send("nimbus", "delta words").unwrap();
    rig.inbox(0);
    dm_error(&rig, &d.id, "PROVIDER_LIMIT", 0);
    assert_eq!(last_text(&rig), "delta words");
}

#[test]
fn a_line_you_stopped_is_told_to_a_new_brain_as_stopped() {
    let rig = Rig::new("stopped-history");
    rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.inbox(0);
    rig.svc.stop_bot_by_person("nimbus");
    leave(&rig, 0);
    rig.svc.send_as("nimbus", "routine words", Origin::Routine { title: "Morning", context: None }).unwrap();
    let history = history_of(&rig);
    assert!(history.contains("stopped") && !history.contains("did not finish") && !history.contains("Not answered"), "{history}");
}

/// Two quick messages and the first fails: a brain that starts later is not told the first was dealt with and done.
#[test]
fn a_line_that_failed_ahead_of_a_waiting_one_is_not_called_handled() {
    let rig = Rig::new("first-of-two-failed");
    let a = rig.svc.send("nimbus", "alpha words").unwrap();
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    dm_error(&rig, &a.id, "PROVIDER_LIMIT", 0);
    rig.post(vec![reply("app:dm:nimbus", &b.id, &["done"])]);
    rig.svc.stop_bot("nimbus");
    leave(&rig, 0);
    rig.svc.send("nimbus", "gamma words").unwrap();
    let history = history_of(&rig);
    assert!(history.contains("alpha words") && !history.contains("Do not act"), "{history}");
}

/// Both of two quick messages fail on the key; after it is replaced, the new brain is not told to leave the first alone.
#[test]
fn two_failed_lines_are_both_known_after_the_key_is_replaced() {
    let rig = go_rig("two-failed");
    let a = rig.svc.send("nimbus", "alpha words").unwrap();
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    dm_error(&rig, &a.id, "PROVIDER_AUTH", 0);
    dm_error(&rig, &b.id, "PROVIDER_AUTH", 0);
    replace_go_key(&rig);
    rig.svc.retry("nimbus").unwrap();
    leave(&rig, 0);
    let sent = rig.inbox(0).0;
    let all = serde_json::to_string(&sent).unwrap();
    assert!(all.contains("alpha words") && all.contains("beta words") && !all.contains("Do not act"), "{all}");
}

/// A "continue" adds a note to the person's words: none of them may be cut for it, with a file either.
#[test]
fn try_again_keeps_every_word_of_long_lines() {
    use base64::Engine;
    let long = |end: &str| format!("{}{end}", "x".repeat(3900));
    for steps in [0, 2] {
        let rig = Rig::new(&format!("long-retry-{steps}"));
        let a = rig.svc.send("nimbus", &long("END-A")).unwrap();
        rig.inbox(0);
        let b = rig.svc.send("nimbus", &long("END-B")).unwrap();
        rig.inbox(0);
        rig.post(vec![json!({"v":1,"type":"picked","conversationId":"app:dm:nimbus","ids":[b.id]})]);
        dm_step(&rig, steps);
        dm_error(&rig, &a.id, "PROVIDER_AUTH", steps);
        rig.svc.retry("nimbus").unwrap();
        let text = last_text(&rig);
        assert!(text.contains("END-A") && text.contains("END-B"), "{steps}: {}", text.len());
    }
    let rig = Rig::new("long-retry-file");
    let data = base64::engine::general_purpose::STANDARD.encode("line one");
    let files = [super::attachments::Incoming { name: "a.txt".into(), kind: String::new(), data }];
    let prepared = super::attachments::prepare(&rig.root, "nimbus", &format!("{}END-F", "x".repeat(3700)), &files, 7, None).unwrap();
    let sent = rig.svc.send_with_files("nimbus", &prepared).unwrap();
    rig.inbox(0);
    dm_step(&rig, 2);
    dm_error(&rig, &sent.id, "PROVIDER_AUTH", 2);
    rig.svc.retry("nimbus").unwrap();
    let text = last_text(&rig);
    assert!(text.contains("END-F") && text.contains("line one"), "{}", text.len());
}

#[test]
fn a_line_that_joins_a_failed_try_again_keeps_every_earlier_line() {
    let rig = Rig::new("chain-of-three");
    let a = rig.svc.send("nimbus", "alpha words").unwrap();
    rig.inbox(0);
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    rig.post(vec![json!({"v":1,"type":"picked","conversationId":"app:dm:nimbus","ids":[b.id]})]);
    dm_error(&rig, &a.id, "PROVIDER_AUTH", 0);
    rig.svc.retry("nimbus").unwrap();
    rig.inbox(0);
    let c = rig.svc.send("nimbus", "gamma words").unwrap();
    rig.inbox(0);
    rig.post(vec![json!({"v":1,"type":"picked","conversationId":"app:dm:nimbus","ids":[c.id]})]);
    dm_error(&rig, &b.id, "PROVIDER_AUTH", 0);
    rig.svc.retry("nimbus").unwrap();
    assert_eq!(last_text(&rig), "alpha words\n\nbeta words\n\ngamma words");
}

/// Two quick messages, the first fails: its line says so, and if the second fails too, Try again asks both.
#[test]
fn a_line_that_failed_while_the_next_waited_is_marked_and_asked_again_with_it() {
    let rig = Rig::new("missed-line");
    let a = rig.svc.send("nimbus", "alpha words").unwrap();
    rig.inbox(0);
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    dm_error(&rig, &a.id, "PROVIDER_AUTH", 0);
    let note = rig.thread().into_iter().rfind(|m| m.kind == MsgKind::Note).unwrap();
    assert_eq!(note.request_id.as_deref(), Some(a.id.as_str()), "the line shows under the message it is about");
    dm_error(&rig, &b.id, "PROVIDER_AUTH", 0);
    rig.svc.retry("nimbus").unwrap();
    assert_eq!(last_text(&rig), "alpha words\n\nbeta words");
}

#[test]
fn a_stopped_job_still_says_continue_after_a_restart() {
    let rig = Rig::new("job-restart");
    let sent = rig.svc.send("nimbus", "do the job").unwrap();
    dm_step(&rig, 1);
    dm_error(&rig, &sent.id, "PROVIDER_DOWN", 1);
    assert!(rig.notes().iter().any(|n| n.contains("after 1 step because")), "{:?}", rig.notes());
    let svc = restarted(&rig);
    assert_eq!(svc.state().unwrap().bots[0].last_error.as_deref(), Some("JOB_STOPPED"));
}

/// The backup fails at no steps, but an earlier attempt of the same line ran one: a later line's Try again takes both, with care.
#[test]
fn a_missed_line_that_ran_before_the_backup_failed_is_never_sent_whole_again() {
    let rig = Rig::new("missed-after-backup");
    rig.host.secrets.lock().insert(super::service::SECRET_GO.into(), "oc-old".into());
    rig.svc.set_settings(Settings { fallbacks: vec![BrainKind::Go], ..Settings::default() }).unwrap();
    let a = rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.inbox(0);
    dm_step(&rig, 1);
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    dm_error(&rig, &a.id, "PROVIDER_LIMIT", 1);
    rig.inbox(0);
    dm_error(&rig, &a.id, "PROVIDER_LIMIT", 0);
    dm_error(&rig, &b.id, "PROVIDER_LIMIT", 0);
    rig.svc.retry("nimbus").unwrap();
    assert_careful_both(&rig);
}

fn assert_careful_both(rig: &Rig) {
    let text = last_text(rig);
    assert!(text.starts_with("continue") && text.contains("Note from the app") && text.contains("pay the bill") && text.ends_with("beta words"), "{text}");
}

/// The line went out as a careful "continue" (left by an agent brain or an earlier run): a line typed meanwhile inherits that,
/// whether it waited behind it, joined its turn and the turn failed, or joined it and the brain died.
#[test]
fn a_line_typed_behind_a_careful_one_is_never_sent_bare_with_it() {
    for (picked, crash) in [(false, false), (true, false), (true, true)] {
        let rig = go_rig(&format!("behind-careful-{picked}-{crash}"));
        let a = rig.svc.send("nimbus", "pay the bill").unwrap();
        rig.inbox(0);
        let path = rig.root.join("last-turn").join("nimbus.json");
        let mut turn: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        turn["unknown"] = json!(true);
        std::fs::write(&path, turn.to_string()).unwrap();
        dm_error(&rig, &a.id, "PROVIDER_DOWN", 0);
        rig.svc.retry("nimbus").unwrap();
        rig.inbox(0);
        let b = rig.svc.send("nimbus", "beta words").unwrap();
        rig.inbox(0);
        if picked {
            rig.post(vec![json!({"v":1,"type":"picked","conversationId":"app:dm:nimbus","ids":[b.id]})]);
        }
        if crash {
            rig.child(rig.spawned() - 1).exit_with(1);
            rig.svc.tick();
        } else {
            dm_error(&rig, &a.id, "PROVIDER_DOWN", 0);
            if !picked {
                dm_error(&rig, &b.id, "PROVIDER_DOWN", 0);
            }
        }
        rig.svc.retry("nimbus").unwrap();
        if crash {
            // past the restart wait: the next brain takes the queued line
            rig.advance(60_000);
            rig.svc.tick();
        }
        assert_careful_both(&rig);
    }
}

/// The chain of a retried turn survives when its retry fails behind a newer line.
#[test]
fn a_failed_try_again_behind_a_newer_line_keeps_its_whole_chain() {
    let rig = Rig::new("chain-missed");
    let a = rig.svc.send("nimbus", "alpha words").unwrap();
    rig.inbox(0);
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    rig.post(vec![json!({"v":1,"type":"picked","conversationId":"app:dm:nimbus","ids":[b.id]})]);
    dm_error(&rig, &a.id, "PROVIDER_AUTH", 0);
    rig.svc.retry("nimbus").unwrap();
    rig.inbox(0);
    let c = rig.svc.send("nimbus", "gamma words").unwrap();
    rig.inbox(0);
    dm_error(&rig, &b.id, "PROVIDER_AUTH", 0);
    dm_error(&rig, &c.id, "PROVIDER_AUTH", 0);
    rig.svc.retry("nimbus").unwrap();
    assert_eq!(last_text(&rig), "alpha words\n\nbeta words\n\ngamma words");
}

#[test]
fn a_try_again_that_is_not_delivered_keeps_its_card_and_says_nothing() {
    for cut in [true, false] {
        let rig = Rig::new(&format!("undelivered-{cut}"));
        let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
        rig.inbox(0);
        dm_step(&rig, 1);
        if cut {
            rig.child(0).exit_with(1);
            rig.svc.tick();
        } else {
            dm_error(&rig, &sent.id, "PROVIDER_DOWN", 1);
        }
        rig.host.secrets.lock().remove(super::service::SECRET_DEEPSEEK);
        rig.svc.forget_key_check(super::service::SECRET_DEEPSEEK);
        assert!(!view(&rig.svc)["lastError"].is_null(), "{cut}: there is a card to begin with");
        assert!(!rig.svc.retry("nimbus").unwrap().delivered, "{cut}");
        assert!(!view(&rig.svc)["lastError"].is_null(), "{cut}: the card stays");
        assert!(!rig.notes().iter().any(|n| n.starts_with("Checking what")), "{cut}: {:?}", rig.notes());
    }
}

/// The failed attempt's words are no longer held: nothing says it was not a careful one, so it counts as may have run.
#[test]
fn a_failure_whose_sent_words_are_gone_counts_as_may_have_run() {
    let rig = go_rig("words-gone");
    let a = rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.inbox(0);
    rig.svc.stop_bot("nimbus");
    leave(&rig, 0);
    let b = rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    // a late word about the first line: the session that held its words is gone
    dm_error(&rig, &a.id, "PROVIDER_DOWN", 0);
    dm_error(&rig, &b.id, "PROVIDER_DOWN", 0);
    rig.svc.retry("nimbus").unwrap();
    assert_careful_both(&rig);
}

#[test]
fn a_line_that_dies_with_the_brain_ahead_of_a_newer_one_is_asked_again_with_care() {
    let rig = Rig::new("died-behind");
    rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.inbox(0);
    rig.svc.send("nimbus", "beta words").unwrap();
    rig.inbox(0);
    rig.child(0).exit_with(1);
    rig.svc.tick();
    rig.svc.retry("nimbus").unwrap();
    rig.advance(60_000);
    rig.svc.tick();
    assert_careful_both(&rig);
}

/// A message sent between the final answer and "typing off" finds the brain idle.
#[test]
fn the_final_answer_ends_the_turn_before_typing_off_arrives() {
    let rig = Rig::new("answer-ends-turn");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    rig.inbox(0);
    rig.post(vec![json!({"v":1,"type":"typing","conversationId":"app:dm:nimbus","on":true})]);
    rig.post(vec![reply("app:dm:nimbus", &sent.id, &["done"])]);
    assert_eq!(view(&rig.svc)["typing"], false);
}

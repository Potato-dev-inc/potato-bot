//! An agent from the ACP list as a bot's brain, running inside the bot's computer (never on this PC).
//!
//! The brain is a thread that plays the part of the Node brain: it asks the service for the inbox and posts events (`Port`), exactly the two
//! calls the bridge routes make. On the other side it speaks ACP (JSON-RPC lines) to the agent over a pipe, and gets tool requests over a
//! second pipe:
//!
//! ```text
//! service <-- Port --> this thread <-- agent pipe (ACP) --> agent (its own user, private view)
//!                                  <-- tools pipe --------> bridge --> socket --> the agent's tool server
//! ```
//!
//! What this file decides, and the tests prove:
//! - the agent has no tool of its own (`brains.rs` asks for none): every tool call is a `sandbox_call` that goes through the service's one gate
//!   (`run_sandbox_call`), exactly like any other brain's, and its answer comes back as a `sandbox_result`. A permission request is answered "allow"
//!   only for a tool of the app's own server that this brain offered; everything else is refused, and so is any file or terminal request;
//! - the model key never enters the computer: the agent's environment carries the relay's base address and a token (`Relay`), nothing else;
//! - the settings travel on the agent pipe's first lines, never as an argument; the tools bridge lock is a fresh random token;
//! - the saved model of the bot is set after the session opened (`session/set_config_option`), or a plain note says it is not offered;
//! - the keeper's rules hold: `hello` is posted at once (starting the agent can take longer than its 10 seconds), `shutdown` and `pause` items are
//!   read, `try_wait` answers when the thread is gone, and `kill_tree` ends everything (cancel, both pipes, the agent's processes, the relay token).
//!
//! Not here: the guards and the launch (`acp_launch.rs`), the pipes (`sandbox/acp_open.rs`), the choice of who may talk (the service does that
//! before an item reaches the inbox).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::acp::brains::BrainAgent;
use crate::acp::chat::{choice, default_model};
use crate::acp::handshake;

use super::protocol::{self, ErrorCode, Event};
use super::sandbox::acp_open::{self, Pipes, Start};
use super::sandbox::wsl::Pipe;
use super::sidecar::Child;

/// What the thread needs from the service: the two calls a brain makes over the bridge, and a few small ones.
pub trait Port: Send + Sync {
    /// Items from position `at`, no waiting. `{<position>: next, "items": [...]}`.
    fn inbox_poll(&self, bot: &str, at: u64) -> Value;
    fn ingest(&self, bot: &str, events: Vec<Event>);
    /// A plain sentence in the bot's thread.
    fn note(&self, bot: &str, text: &str);
    /// The first message of a run: the bot's instructions, notes and recent chat in front of the person's text.
    fn first_prompt(&self, bot: &str, message_id: &str, text: &str) -> String;
}

/// Starts the two pipes in the computer, and clears the agent's processes afterwards.
pub trait Opener: Send + Sync {
    fn open(&self, start: &Start) -> Result<Pipes, String>;
    fn clear(&self);
}

/// The key relay (slice D): what the agent is given instead of a key. Revoked on every stop path.
pub trait Relay: Send + Sync {
    fn grant(&self, bot: &str, agent: &str) -> Result<Grant, RelayFailure>;
    fn revoke(&self, grant: &Grant);
}

#[derive(Clone)]
pub struct Grant {
    /// Names and values for the agent's environment (the base address and the token). Never logged.
    pub env: Vec<(String, String)>,
    /// What `revoke` needs to find it again.
    pub token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayFailure {
    /// No key is set for the agent's provider.
    NoKey,
    Other,
}

/// How long things may take. A test lowers them.
#[derive(Clone, Copy)]
pub struct Limits {
    /// A turn with no sign of life (no line from the agent, no open tool call) this long is called stuck.
    pub quiet: Duration,
    /// The longest one run lives; the next message starts a fresh one (the relay's token has a hard cap too).
    pub max_age: Duration,
    /// How long each setup request may take.
    pub setup: Duration,
    pub poll: Duration,
    /// The relay token outlives `max_age` by this much, for a turn that began just before it; a turn is stopped before the token dies.
    pub turn_room: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { quiet: Duration::from_secs(120), max_age: Duration::from_secs(55 * 60), setup: Duration::from_secs(90), poll: Duration::from_millis(40), turn_room: Duration::from_secs(30 * 60) }
    }
}

pub struct Config {
    pub bot: String,
    pub agent: &'static BrainAgent,
    /// `[{name, description, parameters}]`: the tools offered (only the ones the service's gate answers).
    pub tools: Value,
    /// The bot's saved model for this agent, if any.
    pub wanted_model: Option<String>,
    pub script: String,
    pub port: Arc<dyn Port>,
    pub opener: Arc<dyn Opener>,
    pub relay: Arc<dyn Relay>,
    pub limits: Limits,
    /// Called once when the thread ends (the service gives the computer's one agent slot back).
    pub on_exit: Box<dyn FnOnce() + Send>,
}

const RUNNING: i32 = i32::MIN;
const SERVER: &str = "pm-bot-tools";
/// Tool calls one run may have waiting at once.
const MAX_OPEN_CALLS: usize = 8;

/// The running brain, as the keeper sees it.
pub struct AcpChild {
    stop: Arc<AtomicBool>,
    exit: Arc<AtomicI32>,
    handle: Option<JoinHandle<()>>,
}

impl AcpChild {
    pub fn start(cfg: Config) -> Result<AcpChild, String> {
        let (stop, exit) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicI32::new(RUNNING)));
        let (s, e) = (stop.clone(), exit.clone());
        let handle = std::thread::Builder::new()
            .name("potato-acp-brain".into())
            .spawn(move || {
                let on_exit = cfg.on_exit;
                let cfg = Config { on_exit: Box::new(|| {}), ..cfg };
                // A panic must still give the slot back and show the keeper an exit.
                let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Run::new(&cfg, &s).go())).unwrap_or(-2);
                on_exit();
                e.store(code, Ordering::SeqCst);
            })
            .map_err(|e| format!("could not start the agent brain: {e}"))?;
        Ok(AcpChild { stop, exit, handle: Some(handle) })
    }
}

impl Child for AcpChild {
    fn pid(&self) -> u32 {
        0
    }

    fn try_wait(&mut self) -> Option<i32> {
        match self.exit.load(Ordering::SeqCst) {
            RUNNING => None,
            code => Some(code),
        }
    }

    fn kill_tree(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            // The thread ends its own pipes; it checks the flag every poll. A stuck pipe is stopped by the pipe's own `stop` in the thread.
            let deadline = Instant::now() + Duration::from_secs(8);
            while !handle.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
        let _ = self.exit.compare_exchange(RUNNING, -1, Ordering::SeqCst, Ordering::SeqCst);
    }
}

impl Drop for AcpChild {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

// ---- one turn ------------------------------------------------------------------------------

struct Turn {
    id: String,
    conversation: String,
    text: String,
    partial_sent_at: Option<Instant>,
    partial_dirty: bool,
    /// tool call id -> the tool's name, for the calls of the app's own server.
    steps: HashMap<String, String>,
    done_steps: u64,
}

/// What came off a pipe.
enum Line {
    Json(Value),
    Text(String),
    Closed,
    Idle,
}

struct Wire {
    pipe: Box<dyn Pipe>,
}

impl Wire {
    fn read(&mut self, wait: Duration) -> Line {
        match self.pipe.recv(wait) {
            Ok(Some(line)) => match serde_json::from_str::<Value>(line.trim()) {
                Ok(v) if v.is_object() => Line::Json(v),
                _ => Line::Text(line),
            },
            Ok(None) => Line::Closed,
            Err(super::sandbox::wsl::WslError::Timeout) => Line::Idle,
            Err(_) => Line::Closed,
        }
    }

    fn write(&mut self, value: &Value) -> bool {
        self.pipe.send(&value.to_string()).is_ok()
    }
}

struct Run<'a> {
    cfg: &'a Config,
    stop: &'a AtomicBool,
    agent: Option<Wire>,
    tools: Option<Wire>,
    tools_token: Option<String>,
    session: String,
    next_id: u64,
    at: u64,
    queue: VecDeque<Value>,
    turn: Option<Turn>,
    prompt_id: Option<u64>,
    leaving: bool,
    /// Why new messages are refused (`daily_limit`, `key_missing`, `stopped_by_you`), while a pause lasts.
    paused: Option<String>,
    first: bool,
    /// Calls to the app's tools that were sent and not answered yet.
    open_calls: HashSet<String>,
    last_life: Instant,
    started: Instant,
    guard_words: Option<String>,
    grant: Option<Grant>,
    offered: HashSet<String>,
    refused_note_sent: bool,
    model: String,
    seen_json: bool,
}

/// Why a run ended. `Failed(Some(words))`: the plain sentence for the thread.
enum Ended {
    Clean,
    Failed(Option<String>),
}

fn rpc(id: u64, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// The kind of failure an agent's error message describes, for the thread's wording (the text itself never leaves).
pub fn classify(message: &str, error_kind: Option<&str>) -> ErrorCode {
    let m = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if error_kind == Some("authentication_failed") || has(&["authenticat", "401", "no key is set", "provider was removed", "not allowed", "invalid api key", "invalid x-api-key", "unauthorized", "key refused"]) {
        ErrorCode::ProviderAuth
    } else if has(&["429", "rate limit", "rate_limit", "credit", "quota", "usage limit", "insufficient", "billing"]) {
        ErrorCode::ProviderLimit
    } else if has(&["500", "502", "503", "504", "529", "overloaded", "timed out", "timeout", "unavailable", "bad gateway"]) {
        ErrorCode::ProviderDown
    } else if has(&["enotfound", "econnrefused", "econnreset", "network", "dns", "fetch failed"]) {
        ErrorCode::Network
    } else {
        ErrorCode::Internal
    }
}

/// A tool's answer as it goes to the agent: cut, and with keys taken out (the Node brain's fence is not part of this path).
pub fn shape_result(result: &Value) -> Value {
    const MAX: usize = 20_000;
    let text = result.to_string();
    let (text, cut) = if text.chars().count() > MAX { (text.chars().take(MAX).collect::<String>(), true) } else { (text, false) };
    let clean = crate::redact::text(&text).into_inner();
    if cut {
        return json!({ "text": clean, "cut": true });
    }
    serde_json::from_str(&clean).unwrap_or_else(|_| json!({ "text": clean }))
}

/// The reply text split for the thread: at most 6 pieces of 2000 characters.
pub fn segments(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.trim().chars().collect();
    chars.chunks(protocol::MAX_SEGMENT_CHARS).take(protocol::MAX_SEGMENTS).map(|c| c.iter().collect::<String>()).filter(|s| !s.trim().is_empty()).collect()
}

impl<'a> Run<'a> {
    fn new(cfg: &'a Config, stop: &'a AtomicBool) -> Self {
        let offered = cfg.tools.as_array().into_iter().flatten().filter_map(|t| t.get("name").and_then(Value::as_str)).map(str::to_string).collect();
        Self {
            cfg,
            stop,
            agent: None,
            tools: None,
            tools_token: None,
            session: String::new(),
            next_id: 0,
            at: 0,
            queue: VecDeque::new(),
            turn: None,
            prompt_id: None,
            leaving: false,
            paused: None,
            first: true,
            open_calls: HashSet::new(),
            last_life: Instant::now(),
            started: Instant::now(),
            guard_words: None,
            grant: None,
            offered,
            refused_note_sent: false,
            seen_json: false,
            model: cfg.agent.label.to_string(),
        }
    }

    fn label(&self) -> &str {
        self.cfg.agent.label
    }

    fn post(&self, events: Vec<Value>) {
        let parsed: Vec<Event> = events.iter().filter_map(protocol::parse_event).collect();
        if !parsed.is_empty() {
            self.cfg.port.ingest(&self.cfg.bot, parsed);
        }
    }

    fn go(mut self) -> i32 {
        // The keeper kills a brain that does not say hello in 10 seconds; starting the agent can take longer.
        self.post(vec![json!({ "v": 1, "type": "hello", "protocol": 1, "version": "acp", "provider": self.cfg.agent.id })]);
        // A panic inside the run still revokes the token and clears the agent (`finish`).
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run())).unwrap_or(Ended::Failed(None));
        self.finish(&ended);
        match ended {
            Ended::Clean => 0,
            Ended::Failed(_) => 1,
        }
    }

    fn run(&mut self) -> Ended {
        if let Err(words) = self.open() {
            return Ended::Failed(Some(words));
        }
        if let Err(words) = self.setup() {
            return if self.stop.load(Ordering::SeqCst) { Ended::Clean } else { Ended::Failed(words) };
        }
        loop {
            if self.stop.load(Ordering::SeqCst) || (self.leaving && self.turn.is_none()) {
                return Ended::Clean;
            }
            let age = self.started.elapsed();
            if age > self.cfg.limits.max_age && self.turn.is_none() && self.queue.is_empty() {
                return Ended::Clean;
            }
            // The relay's token dies a little after this: a turn is ended first, so the person never sees a false "needs a key".
            if age + Duration::from_secs(60) > self.cfg.limits.max_age + self.cfg.limits.turn_room {
                return Ended::Failed(Some(format!("{} took too long and was stopped. Send your message again.", self.label())));
            }
            if let Some(ended) = self.step() {
                return ended;
            }
        }
    }

    // ---- opening and setup -----------------------------------------------------------------

    fn open(&mut self) -> Result<(), String> {
        let grant = match self.cfg.relay.grant(&self.cfg.bot, self.cfg.agent.id) {
            Ok(grant) => grant,
            Err(RelayFailure::NoKey) => return Err(format!("{} needs a key. Add your key in Settings; it stays on this PC.", self.label())),
            Err(RelayFailure::Other) => return Err(format!("{} could not get a key from this PC. Try again.", self.label())),
        };
        let token = super::auth::mint_token();
        let start = Start { bot: self.cfg.bot.clone(), script: self.cfg.script.clone(), env: grant.env.clone(), token: token.clone(), tools: self.cfg.tools.clone() };
        let pipes = self.cfg.opener.open(&start);
        self.grant = Some(grant);
        let pipes = pipes.map_err(|e| format!("{} could not be started in its computer. {e}", self.label()))?;
        self.agent = Some(Wire { pipe: pipes.agent });
        self.tools = Some(Wire { pipe: pipes.tools });
        self.tools_token = Some(token);
        Ok(())
    }

    fn not_answering(&self) -> String {
        match self.guard_words.as_deref() {
            Some("not installed") => format!("{} isn't set up in its computer yet. Open Advanced and press Set up.", self.label()),
            Some(words) => words.to_string(),
            None => format!("{} stopped answering. Press Retry.", self.label()),
        }
    }

    /// One request to the agent and its answer. Other lines that come first are handled as they come.
    fn request(&mut self, method: &str, params: Value, wait: Duration) -> Result<Value, Option<String>> {
        self.next_id += 1;
        let id = self.next_id;
        if !self.agent.as_mut().is_some_and(|w| w.write(&rpc(id, method, params))) {
            return Err(Some(self.not_answering()));
        }
        let deadline = Instant::now() + wait;
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return Err(None);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Some(self.not_answering()));
            }
            match self.agent.as_mut().map(|w| w.read(left.min(Duration::from_millis(200)))) {
                Some(Line::Json(v)) => {
                    self.seen_json = true;
                    if v.get("id").and_then(Value::as_u64) == Some(id) && v.get("method").is_none() {
                        return match v.get("error") {
                            Some(error) => Err(Some(self.failure_words(error))),
                            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                        };
                    }
                    self.on_agent(v);
                }
                Some(Line::Text(t)) => self.note_text(&t),
                Some(Line::Closed) | None => return Err(Some(self.not_answering())),
                Some(Line::Idle) => {}
            }
        }
    }

    fn note_text(&mut self, line: &str) {
        // Only while the guards run (before the agent's first JSON line): later text is the agent's own and is never shown.
        if self.seen_json {
            return;
        }
        if let Some(words) = super::acp_launch::guard_words(line) {
            self.guard_words = Some(words);
        }
    }

    fn failure_words(&self, error: &Value) -> String {
        let message = error.get("message").and_then(Value::as_str).unwrap_or("");
        let kind = error.pointer("/data/errorKind").and_then(Value::as_str);
        let label = self.label();
        match classify(message, kind) {
            ErrorCode::ProviderAuth => format!("{label} needs a key. Add your key in Settings; it stays on this PC."),
            ErrorCode::ProviderLimit => format!("{label} is busy or out of credit. Try again later."),
            ErrorCode::ProviderDown | ErrorCode::Network => format!("{label} could not reach its model right now. Try again in a minute."),
            _ => format!("{label} stopped answering. Press Retry."),
        }
    }

    fn setup(&mut self) -> Result<(), Option<String>> {
        let wait = self.cfg.limits.setup;
        let init = self.request("initialize", handshake::initialize_params("potato-bot", "1"), wait)?;
        handshake::parse_initialize(&init).map_err(|_| Some(format!("{} answered in a way this app does not know. Update the app.", self.label())))?;
        let server = json!({
            "name": SERVER,
            "command": "/usr/bin/python3",
            "args": ["-I", acp_open::BOT_TOOLS],
            "env": [
                { "name": "PM_TOOLS_SOCK", "value": format!("/run/pm-acp/{}.sock", self.cfg.bot) },
                { "name": "PM_TOOLS_TOKEN", "value": self.tools_token.clone().unwrap_or_default() },
            ],
        });
        let new = self.request("session/new", json!({ "cwd": super::custom_agents::AGENT_HOME, "mcpServers": [server], "_meta": self.cfg.agent.session_meta() }), wait)?;
        let info = handshake::parse_session_info(&new);
        self.session = info.session_id.ok_or_else(|| Some(format!("{} did not open a session. Press Retry.", self.label())))?;
        self.pick_model(&info.config_options, wait);
        Ok(())
    }

    /// The bot's saved model, when the agent offers it; else a plain note and the agent's own.
    fn pick_model(&mut self, options: &[Value], wait: Duration) {
        let label = self.cfg.agent.label;
        match default_model::plan(options, label, None, self.cfg.wanted_model.as_deref(), None, None) {
            Ok(Some(value)) => {
                if choice::current_model(options).as_deref() != Some(value.as_str()) {
                    let id = choice::model_option_id(options).unwrap_or_else(|| "model".to_string());
                    let session = self.session.clone();
                    match self.request("session/set_config_option", json!({ "sessionId": session, "configId": id, "value": value }), wait) {
                        Ok(_) => self.model = value,
                        Err(_) => self.cfg.port.note(&self.cfg.bot, &format!("The {label} model {value} could not be set. {label} is using its own model.")),
                    }
                } else {
                    self.model = value;
                }
            }
            Ok(None) => {
                if let Some(current) = choice::current_model(options) {
                    self.model = current;
                }
            }
            Err(note) => self.cfg.port.note(&self.cfg.bot, &note),
        }
    }

    // ---- the loop --------------------------------------------------------------------------

    fn step(&mut self) -> Option<Ended> {
        self.read_inbox();
        if self.turn.is_none() && !self.leaving {
            if let Some(item) = self.queue.pop_front() {
                if let Some(ended) = self.begin(item) {
                    return Some(ended);
                }
            }
        }
        match self.agent.as_mut().map(|w| w.read(self.cfg.limits.poll)) {
            Some(Line::Json(v)) => {
                self.last_life = Instant::now();
                self.on_agent(v);
            }
            Some(Line::Text(t)) => self.note_text(&t),
            Some(Line::Closed) | None => return Some(Ended::Failed(Some(self.not_answering()))),
            Some(Line::Idle) => {}
        }
        match self.tools.as_mut().map(|w| w.read(Duration::from_millis(5))) {
            Some(Line::Json(v)) => self.on_tool_line(v),
            Some(Line::Closed) => return Some(Ended::Failed(Some(self.not_answering()))),
            _ => {}
        }
        self.flush_partial(false);
        if self.turn.is_some() && self.open_calls.is_empty() && self.last_life.elapsed() > self.cfg.limits.quiet {
            return Some(Ended::Failed(Some(format!("{} stopped answering. Press Retry.", self.label()))));
        }
        None
    }

    fn read_inbox(&mut self) {
        let answer = self.cfg.port.inbox_poll(&self.cfg.bot, self.at);
        if let Some(next) = answer.get(super::wire_names::POLL_POSITION).and_then(Value::as_u64) {
            self.at = next;
        }
        for item in answer.get("items").and_then(Value::as_array).cloned().unwrap_or_default() {
            match item.get("type").and_then(Value::as_str) {
                Some("send") => self.queue.push_back(item),
                Some("shutdown") => self.leaving = true,
                Some("pause") => self.paused = Some(item.get("reason").and_then(Value::as_str).unwrap_or("stopped_by_you").to_string()),
                Some("resume") => self.paused = None,
                Some("sandbox_result") => self.answer_tool(&item),
                _ => {}
            }
        }
    }

    /// The next message: refused while paused, else sent to the agent as a prompt.
    fn begin(&mut self, item: Value) -> Option<Ended> {
        let get = |k: &str| item.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let (id, conversation) = (get("id"), get("conversationId"));
        if id.is_empty() || conversation.is_empty() {
            return None;
        }
        // Only the owner's own words in the owner's private chat: one agent session holds the owner's whole history and notes, so
        // anything from another bot, a group or someone else's message is turned away and never reaches it.
        let own_chat = conversation == crate::potato::store::app_conversation(&self.cfg.bot);
        if !own_chat || item.pointer("/from/trust").and_then(Value::as_str) != Some("owner_pc") && item.pointer("/from/trust").and_then(Value::as_str) != Some("owner_remote") {
            self.post(vec![json!({ "v": 1, "type": "reply", "conversationId": conversation, "inReplyTo": id, "segments": [format!("{} answers only you in your private chat, so this message was not passed on.", self.label())] })]);
            return None;
        }
        if let Some(reason) = self.paused.clone() {
            let code = if reason == "key_missing" { "PROVIDER_AUTH" } else { "PROVIDER_LIMIT" };
            self.post(vec![json!({ "v": 1, "type": "error", "code": code, "conversationId": conversation, "inReplyTo": id })]);
            return None;
        }
        let mut text = get("text");
        if let Some(context) = item.get("context").and_then(Value::as_str).filter(|c| !c.trim().is_empty()) {
            text = format!("{context}\n\n{text}");
        }
        let prompt = if self.first { self.cfg.port.first_prompt(&self.cfg.bot, &id, &text) } else { text };
        self.first = false;
        self.post(vec![
            json!({ "v": 1, "type": "typing", "conversationId": conversation, "on": true }),
            json!({ "v": 1, "type": "picked", "conversationId": conversation, "ids": [id] }),
        ]);
        self.next_id += 1;
        let rid = self.next_id;
        let sent = self.agent.as_mut().is_some_and(|w| w.write(&rpc(rid, "session/prompt", json!({ "sessionId": self.session, "prompt": [{ "type": "text", "text": prompt }] }))));
        if !sent {
            return Some(Ended::Failed(Some(self.not_answering())));
        }
        self.prompt_id = Some(rid);
        self.last_life = Instant::now();
        self.turn = Some(Turn { id, conversation, text: String::new(), partial_sent_at: None, partial_dirty: false, steps: HashMap::new(), done_steps: 0 });
        None
    }

    // ---- what the agent says ---------------------------------------------------------------

    fn on_agent(&mut self, v: Value) {
        self.seen_json = true;
        let method = v.get("method").and_then(Value::as_str);
        let id = v.get("id").cloned();
        match (method, id) {
            (Some("session/update"), None) => self.on_update(v.pointer("/params/update").cloned().unwrap_or(Value::Null)),
            (Some("session/request_permission"), Some(id)) => self.on_permission(id, &v["params"]),
            (Some(_), Some(id)) => {
                // Files and terminals were not offered; anything else is not known here.
                let reply = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not offered" } });
                if let Some(w) = self.agent.as_mut() {
                    w.write(&reply);
                }
            }
            (None, Some(id)) if id.as_u64().is_some() && id.as_u64() == self.prompt_id => self.on_turn_end(&v),
            _ => {}
        }
    }

    fn tool_name_of<'b>(&self, title: &'b str) -> Option<&'b str> {
        title.strip_prefix(self.cfg.agent.tool_prefix).filter(|name| self.offered.contains(*name))
    }

    fn on_permission(&mut self, id: Value, params: &Value) {
        let call = &params["toolCall"];
        let name = call.get("name").and_then(Value::as_str).or_else(|| call.get("title").and_then(Value::as_str)).unwrap_or("");
        let options = params.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
        let allow = self.tool_name_of(name).and_then(|_| options.iter().find(|o| o.get("kind").and_then(Value::as_str) == Some("allow_once"))).and_then(|o| o.get("optionId").cloned());
        let outcome = match allow {
            Some(option) => json!({ "outcome": "selected", "optionId": option }),
            None => {
                if !self.refused_note_sent {
                    self.refused_note_sent = true;
                    self.cfg.port.note(&self.cfg.bot, &format!("{} tried to use its own tools; only this app's tools are allowed.", self.label()));
                }
                json!({ "outcome": "cancelled" })
            }
        };
        if let Some(w) = self.agent.as_mut() {
            w.write(&json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": outcome } }));
        }
    }

    fn on_update(&mut self, update: Value) {
        let Some(kind) = update.get("sessionUpdate").and_then(Value::as_str) else { return };
        match kind {
            "agent_message_chunk" => {
                if let (Some(turn), Some(text)) = (self.turn.as_mut(), update.pointer("/content/text").and_then(Value::as_str)) {
                    if turn.text.chars().count() < 60_000 {
                        turn.text.push_str(text);
                        turn.partial_dirty = true;
                    }
                }
            }
            "tool_call" => {
                let title = update.get("title").and_then(Value::as_str).unwrap_or("").to_string();
                let call_id = update.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string();
                let Some(name) = self.tool_name_of(&title).map(str::to_string) else { return };
                let Some(turn) = self.turn.as_mut() else { return };
                turn.steps.insert(call_id.clone(), name.clone());
                let conversation = turn.conversation.clone();
                self.post(vec![json!({ "v": 1, "type": "progress", "conversationId": conversation, "id": call_id, "tool": name, "phase": "start" })]);
            }
            "tool_call_update" => {
                let status = update.get("status").and_then(Value::as_str).unwrap_or("");
                let call_id = update.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string();
                if status != "completed" && status != "failed" {
                    return;
                }
                let Some(turn) = self.turn.as_mut() else { return };
                let Some(name) = turn.steps.remove(&call_id) else { return };
                turn.done_steps += 1;
                let conversation = turn.conversation.clone();
                self.post(vec![json!({ "v": 1, "type": "progress", "conversationId": conversation, "id": call_id, "tool": name, "phase": "end", "ok": status == "completed" })]);
            }
            _ => {}
        }
    }

    fn flush_partial(&mut self, force: bool) {
        let Some(turn) = self.turn.as_mut() else { return };
        let due = turn.partial_sent_at.map_or(true, |at| at.elapsed() >= Duration::from_millis(400));
        if !turn.partial_dirty || !(due || force) {
            return;
        }
        turn.partial_dirty = false;
        turn.partial_sent_at = Some(Instant::now());
        let (conversation, text) = (turn.conversation.clone(), turn.text.clone());
        self.post(vec![json!({ "v": 1, "type": "partial", "conversationId": conversation, "text": text })]);
    }

    fn on_turn_end(&mut self, v: &Value) {
        self.flush_partial(true);
        let Some(turn) = self.turn.take() else { return };
        self.prompt_id = None;
        self.open_calls.clear();
        let mut events: Vec<Value> = Vec::new();
        match v.get("error") {
            Some(error) => {
                let code = classify(error.get("message").and_then(Value::as_str).unwrap_or(""), error.pointer("/data/errorKind").and_then(Value::as_str));
                events.push(json!({ "v": 1, "type": "error", "code": code.as_str(), "conversationId": turn.conversation, "inReplyTo": turn.id, "steps": turn.done_steps }));
            }
            None => {
                let result = &v["result"];
                let usage = result.get("usage").or_else(|| result.pointer("/_meta/usage"));
                if let Some(u) = usage {
                    let n = |keys: &[&str]| keys.iter().find_map(|k| u.get(*k).and_then(Value::as_u64)).unwrap_or(0);
                    events.push(json!({ "v": 1, "type": "usage", "model": self.model,
                        "promptTokens": n(&["inputTokens", "input_tokens"]), "completionTokens": n(&["outputTokens", "output_tokens"]),
                        "cacheHitTokens": n(&["cachedReadTokens", "cache_read_input_tokens"]), "cacheMissTokens": n(&["cachedWriteTokens", "cache_creation_input_tokens"]) }));
                }
                let stop = result.get("stopReason").and_then(Value::as_str).unwrap_or("");
                let pieces = segments(&turn.text);
                if stop == "cancelled" {
                    // Stop was pressed: nothing is said.
                } else if pieces.is_empty() {
                    events.push(json!({ "v": 1, "type": "error", "code": "INTERNAL", "conversationId": turn.conversation, "inReplyTo": turn.id, "steps": turn.done_steps }));
                } else {
                    events.push(json!({ "v": 1, "type": "reply", "conversationId": turn.conversation, "inReplyTo": turn.id, "segments": pieces }));
                }
            }
        }
        events.push(json!({ "v": 1, "type": "typing", "conversationId": turn.conversation, "on": false }));
        self.post(events);
    }

    // ---- tools -----------------------------------------------------------------------------

    fn reply_tool(&mut self, id: &str, body: Value) {
        let mut result = body;
        result["id"] = json!(id);
        if let Some(w) = self.tools.as_mut() {
            w.write(&json!({ "result": result }));
        }
    }

    fn on_tool_line(&mut self, v: Value) {
        let Some(call) = v.get("call") else { return };
        let id = call.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let tool = call.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            return;
        }
        self.last_life = Instant::now();
        let Some(turn) = self.turn.as_ref().filter(|_| self.offered.contains(&tool)) else {
            self.reply_tool(&id, json!({ "ok": false, "error": { "code": "TOOL_NOT_ALLOWED", "message": "No message is being answered, or that tool is not offered." } }));
            return;
        };
        let conversation = turn.conversation.clone();
        if self.open_calls.len() >= MAX_OPEN_CALLS || self.open_calls.contains(&id) {
            self.reply_tool(&id, json!({ "ok": false, "error": { "code": "SANDBOX_BUSY", "message": "Too many tool calls are waiting. Wait for one to finish." } }));
            return;
        }
        self.open_calls.insert(id.clone());
        let args = call.get("args").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({}));
        self.post(vec![json!({ "v": 1, "type": "sandbox_call", "callId": id, "conversationId": conversation, "tool": tool, "args": args, "image": false })]);
    }

    fn answer_tool(&mut self, item: &Value) {
        let Some(id) = item.get("callId").and_then(Value::as_str).map(str::to_string) else { return };
        // Only a call this run is waiting for: a late result of an earlier run or turn is dropped.
        if !self.open_calls.remove(&id) {
            return;
        }
        self.last_life = Instant::now();
        let body = if item.get("ok").and_then(Value::as_bool) == Some(true) {
            json!({ "ok": true, "result": shape_result(item.get("result").unwrap_or(&Value::Null)) })
        } else {
            let e = &item["error"];
            let message: String = crate::redact::text(e.get("message").and_then(Value::as_str).unwrap_or("The tool failed.")).into_inner().chars().take(400).collect();
            json!({ "ok": false, "error": { "code": e.get("code").and_then(Value::as_str).unwrap_or("FAILED"), "message": message } })
        };
        self.reply_tool(&id, body);
    }

    // ---- the end ---------------------------------------------------------------------------

    fn finish(&mut self, ended: &Ended) {
        if let Ended::Failed(Some(words)) = ended {
            self.cfg.port.note(&self.cfg.bot, words);
        }
        if let Some(turn) = self.turn.take() {
            if let Some(w) = self.agent.as_mut() {
                w.write(&json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": self.session } }));
            }
            self.post(vec![json!({ "v": 1, "type": "typing", "conversationId": turn.conversation, "on": false })]);
        }
        for wire in [self.agent.as_mut(), self.tools.as_mut()].into_iter().flatten() {
            wire.pipe.stop();
        }
        if self.agent.is_some() {
            self.cfg.opener.clear();
        }
        if let Some(grant) = self.grant.take() {
            self.cfg.relay.revoke(&grant);
        }
    }
}

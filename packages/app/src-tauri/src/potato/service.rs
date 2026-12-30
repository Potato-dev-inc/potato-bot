//! The Potato Bot engine: one object that owns every bot's brain process, its inbox and what the brain
//! reports (spec sections 1.5, 2, 3 and 6). The bridge routes (`bridge/routes/potato_brain.rs`) and the
//! Tauri commands (`commands/potato.rs`) are thin callers of it.
//!
//! What it does, in the order a message travels:
//!
//! 1. `send`: `rules::decide` (here it gives `owner_pc` and full tools), the message is saved (redacted),
//!    the brain is asked for (lazy start), and a `send` item goes into the bot's inbox.
//! 2. `inbox_poll`: the brain's long poll. Every spawn has a new token and a new inbox.
//! 3. `ingest`: what the brain posts. A reply is saved, redacted and shown; `usage` is priced with
//!    `cost.rs` and judged against the daily limit; `helper_request` is stored as a card (starting a helper
//!    is a later piece); an `error` becomes a plain sentence in the thread. Nothing the brain says reaches
//!    the person unredacted, and a brain can only write into its own bot's thread.
//! 4. `tick`: the supervisor, every half second. It sees a process leave, runs the keeper's actions
//!    (start, ask to leave, kill) and resumes a bot that stopped for the day's limit when the day changes.
//!
//! The things the service needs from the app (clock, secrets, resource folder, events) come through the
//! `Host` trait and the process through the `Launcher` trait, so the tests run it on fakes. Nothing here
//! names an agent or a chat app.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::anthropic_cli;
use super::auth::{self, Brains};
use super::cost::{self, Budget};
use super::env::{self, Brain, HostEnv};
use super::fallback;
use super::hold;
use super::keeper::{Action, Keeper, Phase};
use super::log::{self, LogRing};
use super::protocol::{self, ErrorCode, Event, HelperStatus, PauseReason, Tools, Trust};

mod card_flow;
mod life_flow;
mod acp_flow;
mod agent_flow;
mod chart;
mod file_flow;
mod job_flow;
mod lend_flow;
mod login_flow;
mod vault_flow;
mod room_flow;
mod space_flow;
mod handoff_flow; // handoff: jobs from other AIs
mod self_flow;
mod peer_flow;
mod wait_flow;
mod wake_flow; // wake-core
mod today_flow;
mod workflow_flow;
mod template_flow; // templates: AI adapt turn and the app commands
mod template_lock_flow; // locked templates: keys, unlock, lease
pub mod portable;
#[cfg(test)]
#[path = "portable_tests.rs"]
mod portable_tests;
pub use agent_flow::AgentsView;
pub use card_flow::AnswerOutcome;
pub use space_flow::SpacePort;
pub use login_flow::{ForgetOutcome, LoginOrigin};
pub use vault_flow::SavedLogin;
use job_flow::{JobAfter, JobTurn};
use super::reply_cost;
use super::reactions;
use super::vault;
use super::rooms;
use super::rules::{self, Caps, Channel, Decision, Facts, Sender};
use super::history;
use super::jobs;
use super::mcp;
use super::open_work;
use super::routines;
use super::waits;
use super::sandbox_calls::{self, Calls, Gates, Port};
use super::sidecar::{Child, Launcher, LineSink, NodeState, SpawnSpec};
use super::wire_names;
use super::bot_settings::{self, BotOptions, BotSettings, ToolSwitches};
use super::store::{self, BrainKind, FromKind, Message, MsgKind, StoreError};
use super::usage::{self, UsageReport};
use crate::secrets;

pub const SECRET_DEEPSEEK: &str = "deepseek_api_key";
/// The key of a Custom brain (any OpenAI-compatible endpoint). In the brain's environment only.
pub const SECRET_PROVIDER: &str = "potato_provider_key";
/// The Go plan key the person pasted in Settings. In the brain's environment only; the sign-in the plan's own tool keeps is the fallback.
pub const SECRET_GO: &str = "potato_go_key";
/// The Anthropic API key the person pasted for the Anthropic brain. In the brain's environment only.
pub const SECRET_ANTHROPIC: &str = "potato_anthropic_key";

/// The model name the Anthropic brain is started with. The API key brain takes a full model id (the tier `sonnet` is Sonnet 5.5, the default);
/// the plan brain takes the tier word its program knows, and a full id is turned back into its tier.
pub fn anthropic_model_for(kind: BrainKind, chosen: &str) -> &str {
    let chosen = chosen.trim();
    let tier = ["haiku", "sonnet", "opus"].into_iter().find(|t| chosen.eq_ignore_ascii_case(t) || chosen.contains(t));
    match (kind, tier) {
        (BrainKind::AnthropicPlan, Some(t)) => t,
        (BrainKind::AnthropicPlan, None) => "sonnet",
        (_, _) if chosen.starts_with(anthropic_cli::MODEL_PREFIX) => chosen,
        (_, Some("haiku")) => anthropic_cli::HAIKU,
        (_, Some("opus")) => anthropic_cli::OPUS,
        _ => anthropic_cli::SONNET,
    }
}

/// The credential-store name of one bot's own provider key. The UI may set it and the bot's brain reads it;
/// the webview can never read it back (`secrets::is_sidecar_secret` allows this shape).
pub fn provider_secret_name(bot: &str) -> String {
    format!("{SECRET_PROVIDER}_{bot}")
}
/// A `shutdown` is given this long before the process tree is killed.
pub const SHUTDOWN_GRACE_MS: i64 = 2_000;
/// A bot that reported `typing` and then went quiet stops looking busy after this long.
pub const TYPING_TTL_MS: i64 = 120_000;
/// A Space line that no brain took in this long is dropped when a brain starts (the Space does not answer old lines either).
const SPACE_LINE_MAX_AGE_MS: i64 = 5 * 60 * 1000;
/// Items kept in an inbox that nobody has fetched.
const INBOX_CAP: usize = 200;

/// The code the app shows for a turn that died after doing work (the brain's own code stays in the log).
pub const JOB_STOPPED: &str = "JOB_STOPPED";

/// A turn that failed after it ran tool calls, for a reason that is not the person's to fix in Settings.
pub fn job_stopped(code: ErrorCode, steps: u64) -> bool {
    steps > 0 && matches!(code, ErrorCode::ProviderDown | ErrorCode::Network | ErrorCode::Internal | ErrorCode::SurfaceAuth)
}

/// The thread note for such a turn: the work is not lost, and the person can go on.
pub fn stopped_job_note(name: &str, steps: u64) -> String {
    if steps == 1 {
        return format!("{name}'s job stopped after 1 step because of an error. Say continue and {name} will pick it up.");
    }
    format!("{name}'s job stopped after {steps} steps because of an error. Say continue and {name} will pick it up.")
}
/// How a careful "continue" begins (`protocol::send_item` leaves it room beyond the person's own words).
pub(super) const CONTINUE_HEAD: &str = "continue\n\n(Note from the app:";
/// "Try again" or "Continue" for a turn whose steps ran (`steps`), or may have (`None`). It always carries what was asked:
/// the brain that gets it may have no record of the turn (a restart, a backup, an agent that starts from nothing).
fn continue_note(steps: Option<u64>, words: &str) -> String {
    let what = match steps {
        Some(n) => format!("my request below was not finished: it already ran {n} steps before it failed, and you may have no record of what they did."),
        None => "my earlier request below was not answered, and some of its steps may already have run.".to_string(),
    };
    format!("{CONTINUE_HEAD} {what} Check what is already done first. Do not send, post, buy, pay for or delete anything until you have checked that it was not done. If you cannot check, ask me first.)\n\n{words}")
}

/// What a "Try again" sends (`Service::resend`).
enum Resend {
    Nothing,
    /// The same line, with its own id.
    Same,
    /// "continue" with the check-first note: the steps that ran, `None` when they only may have.
    Careful { steps: Option<u64> },
}

/// What is kept on disk about the owner's newest line, so "Try again" and its card outlast a restart. No text of it.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct LastTurn {
    id: String,
    /// Tool steps started since the line was sent.
    steps: u64,
    /// The `lastError` it ended with, and the brain that failed.
    code: Option<String>,
    brain: Option<BrainKind>,
    /// Its reply came.
    done: bool,
    /// The brain that had it left without answering.
    cut: bool,
    /// The person stopped it on purpose: it is not waiting for anything.
    stopped: bool,
    /// An agent turn started for it: steps may have run that nothing recorded.
    unknown: bool,
    /// Earlier lines of the same turn (this one joined it while it ran): they are answered, or asked again, together.
    with: Vec<String>,
    /// Steps of the turn that was open when this line was sent: they count for it once it joins that turn.
    before: u64,
    /// Earlier lines that failed, with nothing done, while this one waited: "Try again" asks them with it.
    missed: Vec<String>,
}

impl LastTurn {
    fn asks(&self, id: &str) -> bool {
        self.covers(id) || self.missed.iter().any(|m| m == id)
    }

    fn covers(&self, id: &str) -> bool {
        self.id == id || self.with.iter().any(|w| w == id)
    }
}

/// A bot's answer: a note sent in the middle of a turn (`mid`) is not one.
fn answered_after(later: &[Message]) -> bool {
    later.iter().any(|m| m.from.kind == FromKind::Bot && !m.mid)
}

/// Open helper cards per bot.
pub const MAX_OPEN_CARDS: usize = 3;
/// Two minutes of sends, kept to count the last minute.
const SEND_WINDOW_MS: i64 = 60_000;

/// What the app lends the engine.
pub trait Host: Send + Sync {
    fn now_ms(&self) -> i64;
    /// The local date `YYYY-MM-DD` of an instant.
    fn local_day(&self, ms: i64) -> String;
    /// The local minute of the day (0..1439) of an instant, for quiet hours. wake-core
    fn local_minute(&self, ms: i64) -> u32 {
        super::watch::local_now(ms).1
    }
    /// `http://127.0.0.1:PORT`, once the bridge is listening.
    fn bridge_url(&self) -> Option<String>;
    fn profile(&self, bot: &str) -> Option<BotProfile>;
    fn host_env(&self) -> HostEnv;
    fn secret(&self, name: &str) -> Option<String>;
    /// Removes a secret this app stored for an agent (its owner removed the agent). Nothing by default.
    fn delete_secret(&self, _name: &str) {}
    /// The key relay's forwarder (it adds a provider's key on this PC for a program in the sandbox). `None`: this host has none.
    fn relay_forward(&self) -> Option<Arc<dyn super::sandbox::relay_pipe::Forward>> {
        None
    }
    /// A token for one turn of one agent, bound to one provider. `None`: no relay here.
    fn relay_token_mint(&self, _bot: &str, _agent: &str, _provider: &str) -> Option<String> {
        None
    }
    /// Like `relay_token_mint`, for a program that lives longer than one turn (an agent brain); the token dies after `life_ms`.
    fn relay_token_mint_for(&self, _bot: &str, _agent: &str, _provider: &str, _life_ms: i64) -> Option<String> {
        None
    }
    /// The turn ended: the token stops working.
    fn relay_token_revoke(&self, _token: &str) {}
    /// The active Go plan key from the agent's own store; used only for the Go brain.
    fn go_key(&self) -> Option<String> {
        None
    }
    /// Whether the Go plan's own app is on this computer.
    fn go_app_installed(&self) -> bool {
        false
    }
    /// The person's own the program program on this PC, when there is one (the Anthropic plan brain runs it). Nothing by default.
    fn plan_program(&self) -> Option<PathBuf> {
        None
    }
    /// The `potato-brain` resource folder (`brain.mjs`, `persona/`).
    fn resources(&self) -> Option<PathBuf>;
    /// Something about this bot changed: tell the windows (`potato://changed`).
    fn changed(&self, bot: &str);
    /// Potato Bot went off: the bots' running agent chats stop. Nothing by default.
    fn close_chats(&self) {}
    /// A group changed: tell the windows (`potato://room-changed`). Nothing by default.
    fn room_changed(&self, _room_id: &str) {}
    /// A handoff job or connection changed: tell the windows (`potato://handoff-changed`). Nothing by default.
    fn handoff_changed(&self) {} // handoff:
    /// A reply went into a bot's thread. `on`: the bot's "When it replies" setting (the phones get a push).
    fn reply_pushed(&self, _bot: &str, _name: &str, _text: &str, _on: bool) {}
    /// A routine run ended (`ok` or failed). `on`: the bot's "When it replies" setting. Tells the desktop and the phones;
    /// no reply text. Nothing by default.
    fn routine_ended(&self, _bot: &str, _name: &str, _routine: &str, _ok: bool, _on: bool) {}
    /// Gives the bot a new name (the companion's name, so it stays one name everywhere). Used by a bot's own name change
    /// and its Undo; the Advanced tab's Rename does the same in its command. Refuses by default.
    fn rename(&self, _bot: &str, _name: &str) -> std::result::Result<(), String> {
        Err("The name cannot be changed here.".to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotProfile {
    pub name: String,
    /// The companion's home folder, taken out of any text that is kept.
    pub folder: Option<String>,
}

/// Why a bot cannot start right now. Nothing here is a crash: it waits for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    NeedsKey,
    NeedsNode,
    /// An agent brain cannot start: its computer is off, it is not set up, or another agent holds the computer (`service/acp_flow.rs` says which).
    NeedsAgent,
    /// The brain program is not installed (a broken install).
    MissingProgram,
    /// The bridge is not listening yet.
    NoBridge,
}

/// What the page shows for a bot's brain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BrainState {
    /// Potato Bot is switched off.
    Off,
    /// Not running: it starts on the next message.
    Idle,
    Starting,
    Ready,
    /// A crash: it starts again in a moment.
    Restarting,
    /// It kept crashing: only "Start again" starts it.
    Stopped,
    NeedsKey,
    NeedsNode,
    MissingProgram,
    /// An agent brain is not ready: its computer is off, the agent is not set up, or another agent holds the computer.
    NeedsAgent,
    DailyLimit,
    /// "Through my agents": no brain process of its own.
    Agents,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MoodNow {
    pub mood: String,
    pub intensity: u64,
    pub energy: u64,
    pub hunger: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotView {
    pub id: String,
    /// The person archived this chat: the list hides it under Archived, and Restore brings it back. Nothing is deleted.
    pub archived: bool,
    pub name: String,
    pub talk_persona: String,
    pub brain_state: BrainState,
    /// The bot's own talk brain, when it has one (`None`: the Settings brain).
    pub talk_brain: Option<BrainKind>,
    /// The last error code the brain reported and that nothing has cleared since.
    pub last_error: Option<String>,
    /// The brain that failed with `last_error` (a fallback one is not the one the bot is set to).
    pub error_brain: Option<BrainKind>,
    pub typing: bool,
    /// The steps of the turn running now, or of the turn that just failed. None: no steps to show.
    pub work: Option<super::work::WorkRun>,
    /// The reply text the running turn has written so far (live; the saved reply replaces it). None: nothing streaming.
    pub partial: Option<String>,
    pub mood: Option<MoodNow>,
    pub provider: Option<String>,
    /// The agent on this PC that is this bot's brain, when it is one.
    pub pc_agent: Option<&'static str>,
    /// Why that agent cannot answer now (not found, turned off), for the card above the message box.
    pub pc_blocked: Option<String>,
    pub unread: u32,
    pub last_line: Option<String>,
    pub last_at: Option<i64>,
    pub used_today_nano: u64,
    pub limit_cents: u32,
    /// No limit is on: the page shows no limit line and no strip.
    pub limit_off: bool,
    pub open_cards: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeView {
    pub ready: bool,
    pub found: Option<String>,
}

/// The model maker's key as the page sees it: masked, and whether it was checked and accepted since it was saved.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyView {
    pub set: bool,
    pub last4: Option<String>,
    pub checked_ok: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PotatoState {
    pub enabled: bool,
    pub settings: store::Settings,
    pub key: KeyView,
    pub node: NodeView,
    pub bots: Vec<BotView>,
}

/// Who a message for a brain is from. A routine is trusted like the person at this computer, but it is
/// marked as a routine in the thread and to the brain.
#[derive(Debug, Clone, Copy)]
pub(super) enum Origin<'a> {
    Person,
    Routine { title: &'a str, context: Option<&'a str> },
    /// The next turn of a running job: started by the host, not shown as a line in the thread. `context` is the job's
    /// record (goal, to-do list, steps, spending).
    Job { context: &'a str },
    /// The bot's turn after the owner answered a card, when no job was waiting for it: the decision is the text. Not a line
    /// in the thread (the card shows the answer).
    Answer,
    /// The owner's yes or no on the card of an agent on this PC: fixed words of the app, and the one card answer it gets.
    PcAnswer,
    /// wake-core: the owner pressed Yes on a question about a phone notification (`wake_flow.rs`). Like `Answer`, plus the
    /// notification's record as context; the turn counts as one that read outside text.
    WakeAnswer { context: &'a str },
    /// A message of the person that was already in the thread when the app was closed, sent to the brain again with its own
    /// id (`jobs::QueuedSend`). Not saved a second time. `retry`: the person pressed Try again (`retry`), so it counts
    /// like a message they just sent.
    Queued { id: &'a str, retry: bool },
    /// Another of the owner's bots wrote to this bot (`message_bot`, `peer_flow.rs`). Shown as a peer card. It runs as a turn nobody trusted
    /// (no owner tools, no computer, no memory), whatever the message says.
    Peer { from_id: &'a str, from_name: &'a str },
    /// One step of a workflow run (`workflow_flow.rs`): the app's own turn, not a line in the thread. It runs like a routine
    /// (no routines, waits, settings or workflow_save) and, when the run came from a notification, counts as outside text.
    Workflow { context: &'a str, tainted: bool, chat: &'a str },
}

impl<'a> Origin<'a> {
    /// The saved line: the person's own words, or the routine's name and prompt.
    fn message(self, at: i64, text: &str) -> Message {
        match self {
            Origin::Person => Message::new(at, FromKind::You, None, MsgKind::Text, text),
            Origin::Routine { title, .. } => Message::new(at, FromKind::Note, Some("routine"), MsgKind::Text, &format!("Routine: {title}\n\n{text}")),
            Origin::Job { .. } => Message::new(at, FromKind::Note, Some("job"), MsgKind::Note, text),
            Origin::Answer | Origin::PcAnswer | Origin::WakeAnswer { .. } => Message::new(at, FromKind::Note, Some("answer"), MsgKind::Note, text),
            Origin::Workflow { .. } => Message::new(at, FromKind::Note, Some("workflow"), MsgKind::Note, text),
            Origin::Queued { id, .. } => {
                let mut message = Message::new(at, FromKind::You, None, MsgKind::Text, text);
                message.id = id.to_string();
                message
            }
            Origin::Peer { from_id, from_name } => {
                let mut message = Message::new(at, FromKind::Note, Some("peer"), MsgKind::Note, text);
                message.peer = Some(store::PeerCard { dir: "in".into(), bot_id: from_id.to_string(), bot_name: from_name.to_string() });
                message
            }
        }
    }

    fn from_id(self) -> &'a str {
        match self {
            Origin::Person | Origin::Job { .. } | Origin::Answer | Origin::PcAnswer | Origin::WakeAnswer { .. } | Origin::Queued { .. } => "owner",
            Origin::Routine { .. } | Origin::Workflow { .. } => "routine",
            Origin::Peer { from_id, .. } => from_id,
        }
    }

    fn from_name(self) -> &'a str {
        match self {
            Origin::Person | Origin::Job { .. } | Origin::Answer | Origin::PcAnswer | Origin::WakeAnswer { .. } | Origin::Queued { .. } => "you",
            Origin::Routine { .. } => "routine",
            Origin::Workflow { .. } => "workflow",
            Origin::Peer { from_name, .. } => from_name,
        }
    }

    fn context(self) -> Option<&'a str> {
        match self {
            Origin::Person | Origin::Answer | Origin::PcAnswer | Origin::Queued { .. } | Origin::Peer { .. } => None,
            Origin::Routine { context, .. } => context,
            Origin::Job { context } | Origin::WakeAnswer { context } | Origin::Workflow { context, .. } => Some(context),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendOutcome {
    /// The id of the saved message; the brain's reply names it in `inReplyTo`.
    pub id: String,
    pub state: BrainState,
    /// The message went into the brain's inbox. False when the bot cannot answer yet (no key, no Node,
    /// the daily limit): the message is saved with a note that says why.
    pub delivered: bool,
}

// ---- inbox --------------------------------------------------------------------------------------

#[derive(Default)]
struct Inbox {
    /// Index of `items[0]`.
    base: u64,
    items: VecDeque<Value>,
    /// The highest index the brain has been handed (the end of its last answer).
    handed: u64,
}

impl Inbox {
    fn push(&mut self, item: Value) {
        self.items.push_back(item);
        while self.items.len() > INBOX_CAP {
            self.items.pop_front();
            self.base += 1;
        }
    }

    fn end(&self) -> u64 {
        self.base + self.items.len() as u64
    }

    /// Items from position `at` on, and the position to ask with next.
    fn since(&mut self, at: u64) -> (Vec<Value>, u64) {
        let from = at.max(self.base);
        let skip = (from - self.base) as usize;
        let items: Vec<Value> = self.items.iter().skip(skip).cloned().collect();
        let next = self.end();
        self.handed = self.handed.max(next);
        (items, next)
    }
}

struct Session {
    child: Box<dyn Child>,
    inbox: Inbox,
    secrets: Vec<String>,
    shutdown_at: Option<i64>,
    /// `send` id -> conversation, for the sends the brain has not answered.
    in_flight: HashMap<String, String>,
    /// `send` id -> its place in the inbox.
    send_index: HashMap<String, u64>,
}

/// Stands in for a reply that was stopped or is not kept, so the message before it stays its own turn.
/// Between two of the person's lines: a reply was there and is left out, or none is known (it failed, or one reply did both).
const UNKEPT_REPLY: &str = "(Answered earlier. That reply is not kept.)";
const NO_REPLY_KEPT: &str = "(No reply to this is kept here.)";
const UNFINISHED_REPLY: &str = "(I started on this and did not finish. Some steps may already be done.)";
const NOT_ANSWERED_REPLY: &str = "(Not answered yet.)";
const STOPPED_REPLY: &str = "(My owner stopped this. I will not go on with it unless asked.)";

/// `lastError` of a turn that failed because the person's own plan is used up, or signed out of it.
pub const PLAN_LIMIT: &str = "plan_limit";
pub const PLAN_SIGNED_OUT: &str = "plan_signed_out";
/// `lastError` of a line from an earlier run that was never answered and left no reason.
pub const UNANSWERED: &str = "unanswered";
/// `lastError` of a line the person stopped: not a problem, only something to go back to.
pub const STOPPED_BY_PERSON: &str = "stopped";

impl BotRt {
    /// A failed turn, with the brain that failed.
    /// `asked`: what the failed turn was asked, when it is known.
    fn set_error(&mut self, code: ErrorCode, steps: u64, asked: Option<String>) {
        self.last_error = Some(code);
        self.last_steps = steps;
        self.last_plan = self.plan_code(code);
        self.failed_brain = self.ran;
        if job_stopped(code, steps) {
            // A "continue" that fails again is still about the words kept before it.
            let words = asked.filter(|w| !w.starts_with(CONTINUE_HEAD)).or_else(|| self.job_left.take().map(|j| j.1));
            self.job_left = Some((steps, words.unwrap_or_default()));
        }
    }

    /// The plan's own code for a failure of the plan brain. A stop for the app's daily limit is not the plan's.
    fn plan_code(&self, code: ErrorCode) -> Option<&'static str> {
        match (self.ran, code) {
            (Some(BrainKind::AnthropicPlan), ErrorCode::ProviderLimit) if self.paused_for_limit.is_none() => Some(PLAN_LIMIT),
            (Some(BrainKind::AnthropicPlan), ErrorCode::ProviderAuth) => Some(PLAN_SIGNED_OUT),
            _ => None,
        }
    }
}

struct BotRt {
    /// The running brain is leaving because the person picked another.
    switching: bool,
    keeper: Keeper,
    session: Option<Session>,
    log: Arc<Mutex<LogRing>>,
    blocked: Option<Blocked>,
    provider: Option<String>,
    typing: HashMap<String, i64>,
    /// The live step list of each running turn, by conversation (see work.rs).
    work: HashMap<String, super::work::WorkRun>,
    /// The reply text so far of each running turn, by conversation: shown live, never saved (the final reply replaces it).
    partial: HashMap<String, String>,
    /// (request id + reply text, when) of the replies saved in the last half minute: the brain posts a batch again when the first post
    /// timed out on its side (a Stop kills its connection), so the same reply can arrive twice a few ms apart. A repeat is dropped.
    recent_replies: Vec<(String, i64)>,
    last_error: Option<ErrorCode>,
    /// Steps the last failed turn had run (0: it did no work). With a code in `job_stopped`, the thread says so.
    last_steps: u64,
    /// The plan's own code for `last_error`, taken from the brain that failed, not from a later one.
    last_plan: Option<&'static str>,
    /// The steps and the request of a turn that did work and failed: "Continue" for a turn with no line of the
    /// person's (a job's own turn, a routine, a card's answer).
    job_left: Option<(u64, String)>,
    /// Lines that joined the turn that is running.
    turn_lines: Vec<String>,
    /// Earlier lines a running "Try again" carries besides its own: a line that joins it takes them along.
    turn_asked: Vec<String>,
    /// The brain that failed with `last_error`: after a fallback it is not the one the bot is set to.
    failed_brain: Option<BrainKind>,
    /// The key the running brain was started with (its own kind's only).
    key_used: Option<String>,
    /// That key was replaced or removed: the brain leaves once its turn is over, and new lines wait for the next one.
    stale_key: bool,
    mood: Option<MoodNow>,
    sends_ms: VecDeque<i64>,
    /// Sends for the next session: they came while none was running, or while one was leaving.
    queued: Vec<Value>,
    turn_trust: HashMap<String, Trust>,
    /// Space line id -> delivery id. The brain names the line it answers (`inReplyTo`), the engine tracks deliveries.
    space_lines: HashMap<String, String>,
    /// Conversations whose current turn is a routine's own run (not a person's message).
    turn_routine: HashSet<String>,
    /// The one workflow step whose brain turn is open for this bot (`workflow_flow.rs`).
    workflow_turn: Option<workflow_flow::WfTurn>,
    /// Failed `workflow_save` tries of this turn, by folder.
    wf_save_fails: HashMap<String, u32>,
    /// The day on which the bot was paused for its limit.
    paused_for_limit: Option<String>,
    last_surface: String,
    /// The newest reply's last segment: the turn's usage (it comes after the reply) is recorded on it.
    last_reply_id: Option<String>,
    /// Where the run is in its brain chain (`fallback.rs`): 0 is the talk brain. Reset when a new run starts.
    chain_step: usize,
    /// The brain the last run was started on (after any fallback): a failure is about this one.
    ran: Option<BrainKind>,
    /// Accepted sends whose turn has not reported usage or failed yet, oldest first. Each holds an estimate of its cost
    /// against the day's limit, so a queue of sends cannot pass the limit before any of them is charged (H6b-3).
    reserved: VecDeque<Reservation>,
    /// The real cost of the newest turns; the next estimate is their average (the floor when there is none).
    recent_turn_nano: VecDeque<u64>,
    /// The local day the holds in `reserved` belong to; a new day clears them.
    reserved_day: String,
    /// The turn the bot's running job waits for (`job_flow.rs`). At most one is open at a time.
    job_turn: Option<JobTurn>,
    /// A turn of the bot ended while a job ran; the next job turn is decided when its usage arrives.
    job_after: Option<JobAfter>,
    /// The person's messages sent while a turn was running that the bot has not picked up yet: the thread shows "Queued".
    queued_ids: HashSet<String>,
    /// The person pressed Stop: when the brain ends, their unanswered messages in the chat are cancelled, not carried over.
    person_stopped: bool,
    /// When the app last answered a status question itself (`steer.rs`).
    last_status_note_ms: i64,
    /// Conversations whose current turn has read text from outside the chat (a page, a file, a command, a tool, an old
    /// chat). Such a turn cannot change the bot's own settings (`self_flow.rs`). Cleared when a new turn starts.
    turn_tainted: HashSet<String>,
    /// Conversations whose current turn read the chat history back (any line). Settings, peer, life and wake treat it like
    /// `turn_tainted`; only `workflow_save` tells a read of the owner's own lines from a read of outside text (`history.rs`).
    turn_read_history: HashSet<String>,
    /// Helper reports being relayed: the helper's request id to the conversation. Unlike `turn_tainted` an owner's new message does not
    /// clear it; the relay turn's own reply (to that id) or the end of the session does.
    helper_relays: HashMap<String, String>,
    /// Ids of the owner's own message sends (a typed message or one sent again): only a reply to one of these may be saved `clean`.
    clean_sends: HashSet<String>,
    /// Message ids that are the owner's own words in the private chat.
    owner_ids: std::collections::HashSet<String>,
    /// The session was opened for an agent on this PC (still so after a brain switch, until the next one opens).
    pc_session: bool,
    /// A change was made in a turn that needs the brain to start again: it stops when the turn's usage comes in.
    restart_after_turn: bool,
    /// What the running agent on this PC was started with (`pc_fixed`).
    pc_fixed: String,
    /// Messages another bot wrote to this one that have not been answered: this bot's saved message id to the bot that wrote it.
    /// The answer is copied to that bot's chat as a peer card (`peer_flow.rs`).
    peer_asks: HashMap<String, String>,
    // wake-core (`wake_flow.rs`): the notification turn now running, the "Other" record the owner's next message takes, whether
    // the private chat's work comes from a notification, and the day the "enough for today" note was given.
    wake: Option<wake_flow::WakeRun>,
    wake_other: Option<wake_flow::WakeOther>,
    wake_taint: bool,
    /// The private chat's work has read a line that came from a notification (a notebook, the to-do list). Weaker than
    /// `wake_taint`: the owner started it, so it may still act, but what it keeps is marked and it changes nothing lasting about itself.
    read_back: bool,
    /// What could not be looked at and why, as it was said last, with the day.
    wake_told: String,
    /// Groups (conversation ids) whose open work here comes from a notification: `wake_taint` for a group.
    room_taint: HashSet<String>,
    /// Why the brain is leaving, when the app knows (set before it asks it to leave); `end_session` writes it to the log.
    stop_reason: Option<String>,
}

/// One accepted send's hold on the day's limit.
struct Reservation {
    id: String,
    nano: u64,
}

/// How many finished turns the estimate is averaged over.
const RECENT_TURNS: usize = 10;

impl BotRt {
    fn reserved_nano(&self) -> u64 {
        self.reserved.iter().fold(0u64, |sum, r| sum.saturating_add(r.nano))
    }

    /// What one new send is held for: the average of the recent turns, or the floor before any turn has finished.
    fn reserve_estimate(&self) -> u64 {
        if self.recent_turn_nano.is_empty() {
            return cost::RESERVE_FLOOR_NANO;
        }
        let total = self.recent_turn_nano.iter().fold(0u64, |sum, c| sum.saturating_add(*c));
        total / self.recent_turn_nano.len() as u64
    }

    fn new() -> BotRt {
        BotRt {
            switching: false,
            keeper: Keeper::new(),
            session: None,
            log: Arc::new(Mutex::new(LogRing::new())),
            blocked: None,
            provider: None,
            typing: HashMap::new(),
            work: HashMap::new(),
            partial: HashMap::new(),
            recent_replies: Vec::new(),
            last_error: None,
            last_steps: 0,
            last_plan: None,
            failed_brain: None,
            job_left: None,
            turn_lines: Vec::new(),
            turn_asked: Vec::new(),
            key_used: None,
            stale_key: false,
            mood: None,
            sends_ms: VecDeque::new(),
            queued: Vec::new(),
            turn_trust: HashMap::new(),
            space_lines: HashMap::new(),
            turn_routine: HashSet::new(),
            workflow_turn: None,
            wf_save_fails: HashMap::new(),
            paused_for_limit: None,
            last_surface: "app".into(),
            last_reply_id: None,
            chain_step: 0,
            ran: None,
            reserved: VecDeque::new(),
            recent_turn_nano: VecDeque::new(),
            reserved_day: String::new(),
            job_turn: None,
            job_after: None,
            queued_ids: HashSet::new(),
            person_stopped: false,
            last_status_note_ms: i64::MIN / 2,
            turn_tainted: HashSet::new(),
            turn_read_history: HashSet::new(),
            helper_relays: HashMap::new(),
            clean_sends: HashSet::new(),
            owner_ids: Default::default(),
            pc_session: false,
            restart_after_turn: false,
            pc_fixed: String::new(),
            peer_asks: HashMap::new(),
            wake: None, // wake-core, and the next three
            wake_other: None,
            wake_taint: false,
            read_back: false,
            wake_told: String::new(),
            room_taint: HashSet::new(),
            stop_reason: None,
        }
    }
}

#[derive(Default)]
struct Inner {
    bots: HashMap<String, BotRt>,
}

/// A piece of work for another thread (a sandbox call can take seconds; the brain's post must not wait for it).
pub(super) type Job = Box<dyn FnOnce() + Send>;
pub(super) type Spawner = Arc<dyn Fn(Job) + Send + Sync>;

fn thread_spawner() -> Spawner {
    Arc::new(|job: Job| {
        let _ = std::thread::Builder::new().name("potato-sandbox-call".into()).spawn(job);
    })
}

/// Why a routine or a team is refused for a helper that chats through an agent on this PC.
pub const CHAT_ONLY: &str = "This helper chats through an agent on this PC, so it cannot run routines or join teams. Change its model first.";

pub struct Service {
    root: PathBuf,
    host: Arc<dyn Host>,
    launcher: Arc<dyn Launcher>,
    brains: Arc<Brains>,
    inner: Mutex<Inner>,
    cv: Condvar,
    me: Weak<Service>,
    /// The bot's computer: the dispatcher, the sandbox wired in (if any) and the Labs switch.
    calls: Calls,
    port: Mutex<Option<Port>>,
    sandbox_on: AtomicBool,
    spawner: Mutex<Spawner>,
    /// bit 0: paying with a saved card, bit 1: auto sign-in (see `vault::VAULT_PAYMENTS_ENABLED`).
    vault_switches: AtomicU8,
    /// The helpers' world (`helpers.rs`): what starts them, and the ones now running.
    pub(super) helpers: super::helpers::HelperState,
    /// When the job files were last looked at for a job nobody is running (`job_flow.rs`).
    job_scan_ms: AtomicI64,
    /// The agent turns now running, by bot: the flag that kills the agent's process when it turns true (`agent_flow.rs`).
    agent_runs: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// Held while one `retry` runs.
    retry_lock: Mutex<()>,
    /// When this run of the app began: an unanswered line from before it has no error in memory.
    booted_ms: i64,
    /// Held while a key's "checked" mark is read against the key and written (`helpers.rs`).
    pub(super) key_mark: Mutex<()>,
    /// One agent turn's time limit in seconds (a test lowers it).
    agent_turn_seconds: std::sync::atomic::AtomicU64,
    /// How long past that limit the host waits for the sandbox to answer (the sandbox kills the agent itself at the limit).
    agent_grace_ms: std::sync::atomic::AtomicU64,
    /// Agents on this PC: how they are found and started (`acp_host.rs`).
    pc_host: Mutex<Arc<dyn super::acp_host::PcHost>>,
    /// Agents on this PC whose lock was seen to fail: off until the app restarts.
    pc_off: Mutex<std::collections::HashSet<&'static str>>,
    /// Where a bot's answer to a Space line goes (`space_flow.rs`). None while Spaces is off.
    space_port: Mutex<Option<Arc<dyn SpacePort>>>,
    /// wake-core: when `watches.json` is read next, and whether this run of the app has looked for wakes cut off by a close.
    watch_look: AtomicI64,
    watch_started: AtomicBool,
    /// Tests of the old question card for the private chat: a look that asks raises a card in `cards.json` instead of tidying the live card.
    legacy_cards: AtomicBool,
    #[cfg(test)]
    pub(super) wake_life_fake: Mutex<Option<wake_flow::LifeFake>>,
    /// Where the answer of a handoff run goes (`handoff_flow.rs`); its deliveries are told apart by their id.
    handoff_port: Mutex<Option<Arc<dyn SpacePort>>>, // handoff:
}

type Result<T> = std::result::Result<T, StoreError>;

fn err(code: &'static str, message: impl Into<String>) -> StoreError {
    StoreError::new(code, message)
}

impl Service {
    pub fn new(root: PathBuf, host: Arc<dyn Host>, launcher: Arc<dyn Launcher>, brains: Arc<Brains>) -> Arc<Service> {
        let booted_ms = host.now_ms();
        Arc::new_cyclic(|me| Service {
            booted_ms,
            calls: Calls::new(root.clone(), host.clone()),
            root,
            host,
            launcher,
            brains,
            inner: Mutex::new(Inner::default()),
            cv: Condvar::new(),
            me: me.clone(),
            port: Mutex::new(None),
            sandbox_on: AtomicBool::new(false),
            spawner: Mutex::new(thread_spawner()),
            vault_switches: AtomicU8::new(u8::from(vault::VAULT_PAYMENTS_ENABLED) | (u8::from(vault::VAULT_AUTO_SIGNIN_ENABLED) << 1)),
            helpers: super::helpers::HelperState::default(),
            job_scan_ms: AtomicI64::new(i64::MIN),
            agent_runs: Mutex::new(HashMap::new()),
            retry_lock: Mutex::new(()),
            key_mark: Mutex::new(()),
            agent_turn_seconds: std::sync::atomic::AtomicU64::new(super::custom_agents::TURN_SECONDS),
            agent_grace_ms: std::sync::atomic::AtomicU64::new(20_000),
            pc_host: Mutex::new(super::acp_host::default_host()),
            pc_off: Default::default(),
            space_port: Mutex::new(None),
            watch_look: AtomicI64::new(0), // wake-core, and the next two
            watch_started: AtomicBool::new(false),
            legacy_cards: AtomicBool::new(false),
            #[cfg(test)]
            wake_life_fake: Mutex::new(None),
            handoff_port: Mutex::new(None), // handoff:
        })
    }

    #[cfg(test)]
    pub(super) fn set_pc_host(&self, host: Arc<dyn super::acp_host::PcHost>) {
        *self.pc_host.lock() = host;
    }

    // ---- the bot's computer --------------------------------------------------------------------

    /// Wires in the sandbox (and the screen lease it shares with the Computer panel). `None` unwires it.
    pub fn set_sandbox_port(&self, port: Option<Port>) {
        *self.port.lock() = port;
    }

    /// The Sandbox Labs switch (`potato_sandbox_enabled`).
    pub fn set_sandbox_enabled(&self, on: bool) {
        self.sandbox_on.store(on, Ordering::SeqCst);
    }

    /// Whether a brain is told it has a computer: Potato Bot on, the Labs switch on, and a sandbox wired in.
    pub fn sandbox_offered(&self) -> bool {
        self.brains.enabled() && self.sandbox_on.load(Ordering::SeqCst) && self.port.lock().is_some()
    }

    pub(super) fn vault_payments_on(&self) -> bool {
        self.vault_switches.load(Ordering::SeqCst) & 1 != 0
    }

    pub(super) fn vault_auto_on(&self) -> bool {
        self.vault_switches.load(Ordering::SeqCst) & 2 != 0
    }

    /// Tests only: the switches are consts in the app.
    #[cfg(test)]
    pub(super) fn set_vault_switches(&self, payments: bool, auto: bool) {
        self.vault_switches.store(u8::from(payments) | (u8::from(auto) << 1), Ordering::SeqCst);
    }

    /// For Settings > Vault: what is switched on.
    pub fn vault_switches(&self) -> (bool, bool) {
        (self.vault_payments_on(), self.vault_auto_on())
    }

    #[cfg(test)]
    pub(super) fn set_spawner(&self, spawner: Spawner) {
        *self.spawner.lock() = spawner;
    }

    #[cfg(test)]
    pub(super) fn calls(&self) -> &Calls {
        &self.calls
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn brains(&self) -> &Arc<Brains> {
        &self.brains
    }

    pub fn enabled(&self) -> bool {
        self.brains.enabled()
    }

    pub(super) fn name_of(&self, bot: &str) -> String {
        self.host.profile(bot).map(|p| p.name).unwrap_or_else(|| bot.to_string())
    }

    pub(super) fn home_of(&self, bot: &str) -> Option<String> {
        self.host.profile(bot).and_then(|p| p.folder)
    }

    pub(super) fn require_bot(&self, bot: &str) -> Result<store::Bot> {
        store::load_bots(&self.root)?
            .into_iter()
            .find(|b| b.id == bot)
            .ok_or_else(|| err("POTATO_BOT_NOT_FOUND", "No bot has that name."))
    }

    // ---- the owner's newest line, on disk ------------------------------------------------------

    fn last_turn_path(&self, bot: &str) -> PathBuf {
        self.root.join("last-turn").join(format!("{bot}.json"))
    }

    fn last_turn(&self, bot: &str) -> Option<LastTurn> {
        serde_json::from_slice(&std::fs::read(self.last_turn_path(bot)).ok()?).ok()
    }

    fn save_last_turn(&self, bot: &str, turn: &LastTurn) {
        let path = self.last_turn_path(bot);
        let saved = std::fs::create_dir_all(self.root.join("last-turn"))
            .and_then(|()| crate::secure_file::write_private(&path, &serde_json::to_string(turn).unwrap_or_default()).map_err(std::io::Error::other));
        if let Err(e) = saved {
            tracing::debug!(%e, "could not save a Potato Bot turn mark");
        }
    }

    fn change_last_turn(&self, bot: &str, change: impl FnOnce(&mut LastTurn)) {
        if let Some(mut turn) = self.last_turn(bot) {
            change(&mut turn);
            self.save_last_turn(bot, &turn);
        }
    }

    // ---- saved messages ------------------------------------------------------------------------

    pub(super) fn save(&self, bot: &str, conversation: &str, message: Message) -> Result<Message> {
        store::append_message(&self.root, conversation, message, self.home_of(bot).as_deref())
    }

    /// A note row in the bot's app thread (best effort: a damaged file is logged, not raised).
    pub(super) fn note(&self, bot: &str, text: &str) {
        let message = Message::new(self.host.now_ms(), FromKind::Note, None, MsgKind::Note, text);
        if let Err(e) = self.save(bot, &store::app_conversation(bot), message) {
            tracing::debug!(%e, "could not save a Potato Bot note");
        }
    }

    /// A fixed line the app writes itself (no text from elsewhere): it counts as inside when the history is read (`history.rs`).
    pub(super) fn inside_note(&self, bot: &str, text: &str) {
        let mut message = Message::new(self.host.now_ms(), FromKind::Note, None, MsgKind::Note, text);
        message.clean = true;
        if let Err(e) = self.save(bot, &store::app_conversation(bot), message) {
            tracing::debug!(%e, "could not save a Potato Bot note");
        }
    }

    pub fn messages(&self, bot: &str, limit: usize) -> Result<Vec<Message>> {
        self.require_bot(bot)?;
        let mut messages = store::read_messages(&self.root, &store::app_conversation(bot), limit.clamp(1, 5000), self.home_of(bot).as_deref())?;
        // Old "Now using ..." notes stay in the file but are not shown (the composer's model menu says it now).
        messages.retain(|m| !(m.kind == MsgKind::Note && m.text.starts_with("Now using ")));
        // "Retrying by itself" is true only while the turn runs.
        let running = self.inner.lock().bots.get(bot).is_some_and(|rt| !rt.typing.is_empty() || rt.session.as_ref().is_some_and(|s| !s.in_flight.is_empty()));
        if !running {
            messages.retain(|m| !(m.kind == MsgKind::Note && m.mid));
        }
        let costs = reply_cost::load(&self.root);
        let backups = reply_cost::load_backup(&self.root);
        let models = reply_cost::load_models(&self.root);
        let queued = self.inner.lock().bots.get(bot).map(|rt| rt.queued_ids.clone()).unwrap_or_default();
        let reacted = reactions::load(&self.root);
        let undone = super::self_settings::undone_ids(&self.root);
        for m in &mut messages {
            if let Some(change) = m.change.as_mut() {
                change.undone = undone.contains(&change.id);
            }
            m.cost_nano = costs.get(&m.id).copied();
            m.answered_by = backups.get(&m.id).cloned();
            m.model = models.get(&m.id).cloned();
            m.queued = queued.contains(&m.id);
            m.reactions = reacted.get(&m.id).cloned().unwrap_or_default();
        }
        Ok(messages)
    }

    /// Search chats: words in every bot chat and group thread (see `search.rs`). Read only.
    pub fn search_chats(&self, query: &str) -> Result<super::search::Results> {
        super::search::run(&self.root, query, &|bot| self.name_of(bot))
    }

    /// The owner reacts to a message of the bot's thread (or takes the reaction back). App command only: the brain has
    /// no way here. Returns the message's reactions now. A message that is not in this thread is refused.
    pub fn toggle_reaction(&self, bot: &str, message_id: &str, emoji: &str) -> Result<Vec<String>> {
        self.require_bot(bot)?;
        if !reactions::allowed(emoji) {
            return Err(err("POTATO_REACTION_INVALID", "That reaction is not one of the choices."));
        }
        let thread = store::read_messages(&self.root, &store::app_conversation(bot), usize::MAX, None)?;
        if !thread.iter().any(|m| m.id == message_id) {
            return Err(err("POTATO_MESSAGE_NOT_FOUND", "That message is not in this chat any more."));
        }
        reactions::toggle(&self.root, message_id, emoji)?;
        self.host.changed(bot);
        Ok(reactions::load(&self.root).remove(message_id).unwrap_or_default())
    }

    // ---- the person's side ---------------------------------------------------------------------

    pub fn add_bot(&self, bot: &str) -> Result<store::Bot> {
        let settings = store::load_settings(&self.root)?;
        if self.host.profile(bot).is_none() {
            return Err(err("POTATO_BOT_NOT_FOUND", "Make that companion first, then turn it into a Potato Bot."));
        }
        let added = store::add_bot(&self.root, bot, &settings.default_persona, self.host.now_ms())?;
        self.host.changed(bot);
        Ok(added)
    }

    /// Changes the voice. The name, threads, memory and mood stay. The brain restarts, because its
    /// persona prefix is fixed when it starts.
    pub fn set_persona(&self, bot: &str, pack: &str) -> Result<store::Bot> {
        let before = self.require_bot(bot)?;
        let after = store::set_talk_persona(&self.root, bot, pack)?;
        if before.talk_persona != after.talk_persona {
            let line = match pack {
                "potato" => "Now talking as Potato.",
                "pro" => "Now talking as Professional.",
                _ => "Now talking as Fish.",
            };
            self.note(bot, line);
            self.stop_bot(bot);
        }
        self.host.changed(bot);
        Ok(after)
    }

    pub fn settings(&self) -> Result<store::Settings> {
        store::load_settings(&self.root)
    }

    /// The settings a bot's brain runs with: the saved ones, with the bot's own talk brain and provider put in
    /// when it has them. Everything else (fallbacks, voice) stays the app's.
    pub(super) fn settings_for(&self, bot: &str, settings: &store::Settings) -> store::Settings {
        let mut own = settings.clone();
        let bot_own = bot_settings::load(&self.root, bot).unwrap_or_default();
        own.brain = bot_settings::effective_brain(settings.brain, &bot_own);
        if let Some(custom) = bot_own.custom {
            own.custom = custom;
        }
        if let Some(model) = bot_own.go_model.filter(|m| !m.is_empty()) {
            own.go_model = model;
        }
        if let Some(model) = bot_own.anthropic_model.filter(|m| !m.is_empty()) {
            own.anthropic_model = model;
        }
        own
    }

    /// Saves the bot's own provider endpoint/model (`None`: the default in Settings). A running brain is stopped,
    /// so the next message starts on the new provider.
    pub fn set_provider(&self, bot: &str, custom: Option<store::CustomProvider>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let before = bot_settings::load(&self.root, bot)?.custom;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.custom = bot_settings::clean_provider(custom);
            Ok(())
        })?;
        if before != saved.custom {
            self.stop_bot(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// Picks the model the bot uses on the Go plan (`None`: the default in Settings). A running brain is stopped, so
    /// the next message starts on the new model.
    pub fn set_go_model(&self, bot: &str, model: Option<String>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let before = bot_settings::load(&self.root, bot)?.go_model;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.go_model = store::clean_model_id(model.as_deref());
            Ok(())
        })?;
        if before != saved.go_model {
            self.stop_bot(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// Picks the Anthropic tier the bot uses (`None`: the default in Settings). A running brain is stopped, so the next message starts on it.
    pub fn set_anthropic_model(&self, bot: &str, model: Option<String>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let before = bot_settings::load(&self.root, bot)?.anthropic_model;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.anthropic_model = store::clean_model_id(model.as_deref());
            Ok(())
        })?;
        if before != saved.anthropic_model {
            self.stop_bot(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// Saves the model this bot's chat (ACP) sessions start on (`None`: the agent's own). Only chat sessions read it; a
    /// running brain is not touched.
    pub fn set_acp_model(&self, bot: &str, model: Option<bot_settings::AcpModel>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.acp_model = model;
            Ok(())
        })?;
        // An agent brain reads its model when it starts: the next message starts it again with the new one.
        if saved.brain == Some(BrainKind::Acp) {
            self.stop_bot(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// Picks the bot's own talk brain (`None`: the default in Settings). A running brain is stopped, so the
    /// next message starts it on the new one.
    pub fn set_talk_brain(&self, bot: &str, brain: Option<BrainKind>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let before = bot_settings::load(&self.root, bot)?.brain;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.brain = brain;
            Ok(())
        })?;
        if before != brain {
            self.retire_brain(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// The person picked another brain: a running one leaves once its turn is over (as with a replaced key), and that
    /// is what they asked for, not "stopped before it answered". The last error was the old brain's.
    pub(super) fn retire_brain(&self, bot: &str) {
        // A line still without an answer keeps its card: the reason was the old brain's, the line is not answered.
        // A turn saved by an older version may lack `done` after a reply: without an error, a reply after the line counts.
        let thread = store::read_messages(&self.root, &store::app_conversation(bot), 200, self.home_of(bot).as_deref()).unwrap_or_default();
        let newest = thread.iter().rposition(|m| m.from.kind == FromKind::You && m.kind == MsgKind::Text);
        let answered = newest.is_some_and(|i| answered_after(&thread[i + 1..]));
        self.change_last_turn(bot, |t| {
            t.cut |= !t.done && (t.code.is_some() || !answered);
            t.code = t.code.take().filter(|c| c == JOB_STOPPED);
        });
        let now = self.host.now_ms();
        let mut g = self.inner.lock();
        let Some(rt) = g.bots.get_mut(bot) else { return };
        rt.last_error = None;
        rt.chain_step = 0;
        if rt.session.is_some() {
            rt.switching = true;
            self.leave_if_stale(&mut g, bot);
        } else {
            rt.keeper.person_stop();
            let actions = rt.keeper.step(now);
            self.run_actions(&mut g, bot, actions);
        }
    }

    /// Saves a new version of the instructions (nothing when the text is the one in use). A running brain is
    /// stopped, because its persona is read when it starts.
    pub fn set_instructions(&self, bot: &str, text: &str) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let now = self.host.now_ms();
        let mut changed = false;
        let saved = bot_settings::update(&self.root, bot, |s| {
            changed = bot_settings::save_instructions(s, text, now)?;
            Ok(())
        })?;
        self.after_instructions(bot, changed);
        Ok(saved)
    }

    /// Makes the version saved at `at` the one in use (it is added again as the newest version).
    pub fn restore_instructions(&self, bot: &str, at: i64) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let now = self.host.now_ms();
        let mut changed = false;
        let saved = bot_settings::update(&self.root, bot, |s| {
            changed = bot_settings::restore_instructions(s, at, now)?;
            Ok(())
        })?;
        self.after_instructions(bot, changed);
        Ok(saved)
    }

    fn after_instructions(&self, bot: &str, changed: bool) {
        if changed {
            self.stop_bot(bot);
        }
        self.host.changed(bot);
    }

    /// The tool switches. They are checked before each tool call, so nothing restarts.
    pub fn set_tools(&self, bot: &str, tools: ToolSwitches) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.tools = tools;
            Ok(())
        })?;
        self.host.changed(bot);
        Ok(saved)
    }

    /// Sets how much the bot asks (the Levels setting). Only the app command calls this.
    pub fn set_level(&self, bot: &str, level: super::risk::Level) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.level = level;
            Ok(())
        })?;
        self.host.changed(bot);
        Ok(saved)
    }

    /// Sets the owner's limit on the sites the bot's web tools open. Only the app command calls this; no tool the bot can call reaches it.
    pub fn set_site_limit(&self, bot: &str, enabled: bool, sites: &[String]) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let sites = bot_settings::clean_sites(sites)?;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.site_limit = bot_settings::SiteLimit { enabled, sites };
            Ok(())
        })?;
        self.host.changed(bot);
        Ok(saved)
    }

    /// Whether the bot exists (the check the commands make before they act on its companion).
    pub fn require_bot_exists(&self, bot: &str) -> Result<()> {
        self.require_bot(bot).map(|_| ())
    }

    /// What the Advanced tab shows for a bot.
    pub fn bot_options(&self, bot: &str) -> Result<BotOptions> {
        self.require_bot(bot)?;
        let settings = bot_settings::load(&self.root, bot)?;
        let mut options = bot_settings::options_of(&settings, self.sandbox_on.load(Ordering::SeqCst));
        options.acp_agents = self.acp_agent_views();
        options.acp_label = settings.acp_brain.as_deref().and_then(crate::acp::brains::find).map(|a| a.label);
        Ok(options)
    }

    /// The bot's chat as Markdown (the text only; the save goes through the page's save path).
    pub fn export_markdown(&self, bot: &str) -> Result<String> {
        self.require_bot(bot)?;
        let messages = store::read_messages(&self.root, &store::app_conversation(bot), bot_settings::EXPORT_MESSAGES, self.home_of(bot).as_deref())?;
        Ok(bot_settings::chat_markdown(&self.name_of(bot), &messages))
    }

    /// Deletes a bot: its brain is stopped, it leaves the list, and its chat, settings, read mark and brain
    /// folder are moved into `potato/.removed/` (nothing is deleted). The name must be typed exactly. The
    /// companion stays: it is still a companion, and can be made a bot again.
    pub fn delete_bot(&self, bot: &str, typed_name: &str) -> Result<()> {
        self.require_bot(bot)?;
        if typed_name.trim() != self.name_of(bot) {
            return Err(err("POTATO_NAME_MISMATCH", "Type the bot's name exactly to delete it."));
        }
        let now = self.host.now_ms();
        let name = self.name_of(bot);
        self.stop_all_of(bot, Duration::from_millis(500));
        self.drop_wake(bot); // wake-core: no notification text stays behind
        // Moved into Recently deleted (potato/trash.rs): kept for 7 days, brought back by `potato_trash_restore`.
        super::trash::trash_bot(&self.root, bot, &name, now)?;
        self.inner.lock().bots.remove(bot);
        self.host.changed(bot);
        Ok(())
    }

    /// Deletes a bot for good (nothing goes to Recently deleted, no Undo): its brain and any agent run are stopped, its
    /// agents' saved spaces and its keys in the OS store are removed, then its files (see `erase.rs`). The shared main
    /// sandbox is never touched. The companion and its home folder stay.
    pub fn erase_bot(&self, bot: &str) -> Result<()> {
        self.require_bot(bot)?;
        let settings = bot_settings::load(&self.root, bot).unwrap_or_default();
        self.stop_all_of(bot, Duration::from_millis(500));
        if self.sandbox_offered() {
            if let Some(port) = self.port.lock().clone() {
                for a in &settings.custom_agents {
                    // Best effort: a saved space that cannot be deleted is left in the sandbox, it never blocks the delete.
                    if let Err(e) = port.sandbox.agent_home_remove(&super::custom_agents::home_image(bot, &a.id)) {
                        tracing::warn!(error = %e.message, "an agent's saved space was left in the sandbox");
                    }
                }
            }
        }
        // An older copy of the bot in Recently deleted uses the same key names; its "Delete now" removes them later.
        let older_copy = super::trash::list(&self.root).map(|l| l.iter().any(|i| i.kind == "bot" && i.bot == bot)).unwrap_or(true);
        if !older_copy {
            self.forget_keys(&super::erase::secret_names(bot, &settings));
        }
        // A step that fails still leaves the bot off the list, so the runtime goes and the views hear of it either way.
        let erased = super::erase::bot(&self.root, bot);
        self.inner.lock().bots.remove(bot);
        for room in erased.as_deref().unwrap_or_default() {
            self.host.room_changed(room);
        }
        self.host.changed(bot);
        erased.map(|_| ())
    }

    /// Removes keys from the OS store (a bot deleted for good from Recently deleted).
    pub fn forget_keys(&self, names: &[String]) {
        for name in names {
            self.host.delete_secret(name);
        }
    }

    pub fn set_settings(&self, new: store::Settings) -> Result<store::Settings> {
        let old = store::load_settings(&self.root)?;
        store::save_settings(&self.root, &new)?;
        let saved = store::load_settings(&self.root)?;
        if old.brain != saved.brain {
            // Only helpers that think with something else now: one with its own brain is left alone.
            for bot in store::load_bots(&self.root)? {
                let own = bot_settings::load(&self.root, &bot.id).unwrap_or_default();
                if bot_settings::effective_brain(old.brain, &own) != bot_settings::effective_brain(saved.brain, &own) {
                    self.retire_brain(&bot.id);
                    self.host.changed(&bot.id);
                }
            }
        }
        self.recheck_limits();
        Ok(saved)
    }

    /// Archive or restore a bot's chat. Archiving stops its brain (the next message starts it again); no message is removed.
    pub fn set_archived(&self, bot: &str, archived: bool) -> Result<()> {
        self.require_bot(bot)?;
        if archived {
            self.stop_bot_by_person(bot);
        }
        store::set_archived(&self.root, bot, archived)?;
        self.host.changed(bot);
        Ok(())
    }

    pub fn mark_read(&self, bot: &str) -> Result<()> {
        self.require_bot(bot)?;
        store::mark_read(&self.root, bot, self.host.now_ms())?;
        self.host.changed(bot);
        Ok(())
    }

    pub fn forget_talk_memory(&self, bot: &str) -> Result<()> {
        self.require_bot(bot)?;
        self.stop_all_of(bot, Duration::from_millis(500));
        let stamp = format!("{}", self.host.now_ms());
        store::forget_talk_memory(&self.root, bot, &stamp)?;
        self.note(bot, "Talk memory was cleared. The old copy is kept in the removed folder.");
        self.host.changed(bot);
        Ok(())
    }

    fn rate_ok(rt: &mut BotRt, now: i64) -> u32 {
        while rt.sends_ms.front().is_some_and(|at| now - *at >= SEND_WINDOW_MS) {
            rt.sends_ms.pop_front();
        }
        rt.sends_ms.len() as u32
    }

    /// What stops a bot from starting at all, found before anything is spawned.
    fn preflight(&self, bot: &str, settings: &store::Settings) -> Option<Blocked> {
        match settings.brain {
            BrainKind::Agents => None,
            BrainKind::Acp => self.acp_preflight(bot),
            BrainKind::Custom if !self.has_provider_key(bot) || !settings.custom.ready() => Some(Blocked::NeedsKey),
            BrainKind::Deepseek if !self.has_key() => Some(Blocked::NeedsKey),
            BrainKind::Anthropic if !self.has_anthropic_key() => Some(Blocked::NeedsKey),
            BrainKind::AnthropicPlan if self.host.plan_program().is_none() => Some(Blocked::NeedsKey),
            _ => {
                if !self.launcher.node().is_ready() {
                    return Some(Blocked::NeedsNode);
                }
                if super::sidecar::script_path(self.host.resources().as_deref()).is_none() {
                    return Some(Blocked::MissingProgram);
                }
                if self.host.bridge_url().is_none() {
                    return Some(Blocked::NoBridge);
                }
                None
            }
        }
    }

    /// The brain a bot's next run starts on (its own, else the default).
    fn brain_of(&self, bot: &str) -> BrainKind {
        store::load_settings(&self.root).map(|s| self.settings_for(bot, &s).brain).unwrap_or(BrainKind::Deepseek)
    }

    /// A routine or a team needs a helper that can answer by itself; one that chats with an agent on this PC cannot.
    pub(crate) fn unattended_refusal(&self, bots: &[String]) -> Option<String> {
        bots.iter().any(|b| self.pc_agent(b).is_some() || self.brain_of(b) == BrainKind::Agents && self.agent_brain_id(b).is_none()).then(|| format!("POTATO_CHAT_ONLY: {CHAT_ONLY}"))
    }

    fn has_key(&self) -> bool {
        self.host.secret(SECRET_DEEPSEEK).is_some_and(|k| !k.trim().is_empty())
    }

    fn has_anthropic_key(&self) -> bool {
        self.host.secret(SECRET_ANTHROPIC).is_some_and(|k| !k.trim().is_empty())
    }

    /// The bot's own provider key, else the app-wide one (a bot made before per-bot providers keeps working).
    fn has_provider_key(&self, bot: &str) -> bool {
        self.host
            .secret(&provider_secret_name(bot))
            .or_else(|| self.host.secret(SECRET_PROVIDER))
            .is_some_and(|k| !k.trim().is_empty())
    }

    fn blocked_note(&self, bot: &str, blocked: Blocked) -> String {
        let name = self.name_of(bot);
        match blocked {
            Blocked::NeedsKey => match self.brain_of(bot) {
                BrainKind::Anthropic => format!("Add your Anthropic key in Settings > Model to talk with {name}."),
                BrainKind::AnthropicPlan => format!("{name} needs the Anthropic program on this PC, signed in. Open Settings > Model and tap Set up."),
                _ => format!("{name} has no model to think with yet."),
            },
            Blocked::NeedsNode => "Potato Bot needs Node.js 20 or newer.".to_string(),
            Blocked::NeedsAgent => self.acp_blocked_words(bot),
            Blocked::MissingProgram => "A part of Potato Bot is missing. Reinstall Puppet Master.".to_string(),
            Blocked::NoBridge => "Puppet Master is still starting. Try again in a moment.".to_string(),
        }
    }

    /// One message from the person at this computer.
    pub fn send(&self, bot: &str, text: &str) -> Result<SendOutcome> {
        self.send_as(bot, text, Origin::Person)
    }

    /// A message for a bot's brain, from the person (`Origin::Person`) or from a due routine (`Origin::Routine`).
    /// Both are trusted as the owner at this computer; the routine's late note travels as the item's `context`.
    pub(super) fn send_as(&self, bot: &str, text: &str, origin: Origin<'_>) -> Result<SendOutcome> {
        self.send_as_with(bot, text, origin, &[], None)
    }

    /// "Try again": the owner's last line in their own chat, when the bot has not answered it, goes to the brain once
    /// more with its own id. Nothing is saved twice. Only a line the owner typed in the app's chat (or their phone's
    /// copy of it): other chats, other bots and routines are never read here.
    pub fn retry(&self, bot: &str) -> Result<SendOutcome> {
        self.require_bot(bot)?;
        // One press at a time: a second one finds the first one's turn.
        let _one = self.retry_lock.lock();
        let conversation = store::app_conversation(bot);
        let lines = store::read_messages(&self.root, &conversation, 200, self.home_of(bot).as_deref())?;
        let mine = lines.iter().rposition(|m| m.from.kind == FromKind::You && m.kind == MsgKind::Text);
        let mark = mine.and_then(|i| self.last_turn(bot).filter(|t| t.id == lines[i].id));
        let waiting = mine.filter(|i| mark.as_ref().is_some_and(|t| t.cut) || !(mark.as_ref().is_some_and(|t| t.done) || answered_after(&lines[i + 1..])));
        let line = waiting.map(|i| &lines[i]);
        // A crash loop gave up: a press is a person asking it to run again.
        let (gave_up, failed_job, last_error, busy) = {
            let g = self.inner.lock();
            let rt = g.bots.get(bot);
            let busy = self.agent_runs.lock().contains_key(bot) || rt.is_some_and(|r| {
                r.typing.contains_key(&conversation)
                    || line.is_some_and(|l| r.queued_ids.contains(&l.id) || r.queued.iter().any(|item| item.get("id").and_then(Value::as_str) == Some(l.id.as_str())))
                    || r.session.as_ref().is_some_and(|s| s.shutdown_at.is_none() && s.in_flight.values().any(|c| *c == conversation))
            });
            let failed_job = rt.filter(|r| r.last_error.is_some()).and_then(|r| r.job_left.clone());
            (rt.is_some_and(|r| r.keeper.is_stopped()), failed_job, rt.and_then(|r| r.last_error), busy)
        };
        if busy {
            return Err(err("POTATO_BUSY", "That message is already being answered."));
        }
        if gave_up {
            self.start_bot(bot)?;
        }
        let careful = match self.resend(line, mark.as_ref(), failed_job.as_ref().map(|j| j.0)) {
            Resend::Nothing if gave_up => return Ok(SendOutcome { id: String::new(), state: BrainState::Starting, delivered: false }),
            Resend::Nothing => return Err(err("POTATO_NOTHING_TO_RETRY", "There is no message waiting for an answer.")),
            careful => careful,
        };
        // What was asked: the line, after the earlier ones that shared its turn. Without a line: what the failed turn was asked.
        let asked: Vec<&Message> = line.map_or_else(Vec::new, |l| lines.iter().filter(|m| m.kind == MsgKind::Text && m.from.kind == FromKind::You && (m.id == l.id || mark.as_ref().is_some_and(|t| t.asks(&m.id)))).collect());
        let words = match line {
            Some(_) => asked.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n\n"),
            None => failed_job.map(|j| j.1).filter(|w| !w.is_empty()).unwrap_or_else(|| "(The request is not kept here. Ask me what to go on with.)".to_string()),
        };
        let steps = match careful {
            Resend::Careful { steps } => Some(steps),
            _ => None,
        };
        let words = steps.map_or_else(|| words.clone(), |steps| continue_note(steps, &words));
        let (text, images) = self.with_files(bot, &words, &asked)?;
        // The same line's id, so nothing new is written as the person's words.
        let id = line.map_or_else(|| uuid::Uuid::new_v4().to_string(), |l| l.id.clone());
        let out = self.send_as_with(bot, &text, Origin::Queued { id: &id, retry: true }, &images, None)?;
        if !out.delivered {
            // Nothing took it: the line still waits, and its card stays.
            if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
                rt.last_error = rt.last_error.or(last_error);
            }
            self.host.changed(bot);
            return Ok(out);
        }
        if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
            rt.turn_asked = asked.iter().filter(|m| m.id != id).map(|m| m.id.clone()).collect();
        }
        self.change_last_turn(bot, |t| {
            if t.id == id {
                (t.cut, t.stopped) = (false, false);
                if let Some(steps) = steps {
                    t.code = None;
                    t.steps = steps.unwrap_or(t.steps);
                    t.unknown |= steps.is_none();
                }
            }
        });
        if steps.is_some() {
            self.host.changed(bot);
        }
        Ok(out)
    }

    /// Said once something takes a careful "continue", ahead of any answer to it.
    pub(super) fn note_checking(&self, bot: &str, origin: Origin<'_>, text: &str) {
        if matches!(origin, Origin::Queued { retry: true, .. }) && text.starts_with(CONTINUE_HEAD) {
            self.note(bot, "Checking what was already done, then going on.");
        }
    }

    /// `words` with the file lines and pictures of the asked lines.
    fn with_files(&self, bot: &str, words: &str, asked: &[&Message]) -> Result<(String, Vec<super::attachment_images::ImagePart>)> {
        let chips: Vec<store::AttachChip> = asked.iter().flat_map(|m| m.attachments.iter().cloned()).collect();
        if chips.is_empty() {
            return Ok((words.to_string(), Vec::new()));
        }
        let computer = super::attachments::running_computer(self, bot);
        super::attachments::again(&self.root, bot, words, &chips, computer.as_deref())
    }

    /// The one place that decides what "Try again" and "Continue" send, for the desktop, the phone and every brain:
    /// the same line again only when nothing of it can have run; else "continue" with a note to check first.
    fn resend(&self, line: Option<&Message>, mark: Option<&LastTurn>, failed_job: Option<u64>) -> Resend {
        let Some(line) = line else {
            return failed_job.map_or(Resend::Nothing, |steps| Resend::Careful { steps: Some(steps) });
        };
        if let Some(steps) = mark.map(|t| t.steps).filter(|s| *s > 0) {
            return Resend::Careful { steps: Some(steps) };
        }
        // An agent turn, or a line nothing is known about: it may have run.
        if mark.map_or(line.at < self.booted_ms, |t| t.unknown) {
            return Resend::Careful { steps: None };
        }
        Resend::Same
    }

    /// One message from the person with pictures they attached. The pictures travel to the brain beside the text (for a model
    /// that can look at them); the thread, the history and the log keep the text only.
    #[cfg(test)]
    pub fn send_with_images(&self, bot: &str, text: &str, images: &[super::attachment_images::ImagePart]) -> Result<SendOutcome> {
        self.send_as_with(bot, text, Origin::Person, images, None)
    }

    /// A message with attached files: the bot gets `text` (the words, the file lines and the quoted text); the thread shows only
    /// `shown` (the person's own words) and a chip per file.
    pub fn send_with_files(&self, bot: &str, p: &super::attachments::Prepared) -> Result<SendOutcome> {
        self.send_as_with(bot, &p.message, Origin::Person, &p.images, Some((&p.shown, &p.chips)))
    }

    /// `images` are used only on the owner's own message (`Origin::Person`); any other turn gets none.
    fn send_as_with(&self, bot: &str, text: &str, origin: Origin<'_>, images: &[super::attachment_images::ImagePart], shown: Option<(&str, &[store::AttachChip])>) -> Result<SendOutcome> {
        self.require_bot(bot)?;
        let now = self.host.now_ms();
        let settings = self.settings_for(bot, &store::load_settings(&self.root)?);
        let day = self.host.local_day(now);
        let used = cost::day_of(&self.root, &day, bot).map_err(|e| err("POTATO_STORE_INVALID", e))?.cost_nano();
        // An agent on this PC runs on the person's own plan: no money limit, no hold.
        let pc = self.pc_agent(bot);
        let over = pc.is_none() && cost::budget_with(used, settings.daily_limit()) == Budget::Over;
        let held = hold::is_held(&self.root);
        let text = text.trim();
        // A workflow step runs in a chat of its own with no history (the notification chat, or the workflow chat when it needs the computer), never in the owner's chat.
        let conversation = match origin {
            Origin::Workflow { chat, .. } => chat.to_string(),
            _ => store::app_conversation(bot),
        };
        let name = self.name_of(bot);
        // Asked of the PC before the lock is taken: finding Node can take a moment.
        let blocked = if self.brains.enabled() { self.preflight(bot, &settings) } else { None };
        // The Life notebooks' index line, read before the engine lock is taken (`Some` only on a turn that may use them).
        let life_text = (matches!(origin, Origin::Person | Origin::Answer | Origin::WakeAnswer { .. } | Origin::Queued { .. }) && self.brains.enabled() && pc.is_none() && super::labs::life_on()).then(|| self.life_context(bot));
        let wake_job = matches!(origin, Origin::Job { .. }) && jobs::load(&self.root, bot).is_some_and(|j| j.from_wake); // wake-core
        // Also asked before the lock.
        let fixed = pc.map(|a| self.pc_fixed(bot, a));

        let mut g = self.inner.lock();
        let rt = g.bots.entry(bot.to_string()).or_insert_with(BotRt::new);
        // The day's cost plus what the queued sends are held for, plus this send's estimate: past the limit, refuse.
        let estimate = rt.reserve_estimate();
        let committed = used.saturating_add(rt.reserved_nano());
        let reserve_over = pc.is_none() && cost::reserve_over(committed.saturating_add(estimate), settings.daily_limit());
        let caps = Caps {
            disabled: !self.brains.enabled(),
            paused: held,
            over_limit: over || reserve_over,
            // A job turn is the app's own, one at a time: it is not part of the person's 20 sends a minute.
            sends_last_minute: if matches!(origin, Origin::Job { .. } | Origin::Queued { retry: false, .. } | Origin::Workflow { .. }) { 0 } else { Self::rate_ok(rt, now) },
        };
        let facts = Facts {
            surface: "app",
            sender: Sender::App,
            channel: Channel::NotAChannel,
            mentioned: true,
            replied_to_bot: false,
            from_bot: false,
            age_ms: 0,
            text_is_empty: text.is_empty(),
        };
        let decision = rules::decide(&facts, &rules::Config::default(), &caps);
        let (trust, tools) = match decision {
            Decision::Send { trust, tools, .. } => {
                // Another bot's message is a turn nobody trusted: no owner tools, no computer, no memory, whatever it says.
                if matches!(origin, Origin::Peer { .. }) { (Trust::Others, Tools::NoMemory) } else { (trust, tools) }
            }
            Decision::Drop(rules::Why::Disabled) => return Err(err("POTATO_OFF", "Potato Bot is switched off.")),
            Decision::Drop(rules::Why::Empty) => return Err(err("POTATO_EMPTY", "Write a message first.")),
            Decision::Drop(rules::Why::Paused) => return Err(err("POTATO_PAUSED", "Bots are paused. Press Start bots again to resume.")),
            Decision::Drop(rules::Why::RateLimited) => return Err(err("POTATO_RATE", "That is too fast. Wait a moment, then try again.")),
            // A job turn past the day's limit is not saved or noted here: the job says so when it stops.
            Decision::Drop(rules::Why::OverLimit) if matches!(origin, Origin::Job { .. } | Origin::Queued { retry: false, .. } | Origin::Workflow { .. }) => {
                return Ok(SendOutcome { id: String::new(), state: BrainState::DailyLimit, delivered: false });
            }
            Decision::Drop(rules::Why::OverLimit) => {
                drop(g);
                // A job's turn or the owner's card answer is the model's own context, not a line of the chat: it is not shown.
                let mine = origin.message(now, text);
                let saved = if matches!(origin, Origin::Job { .. } | Origin::Answer | Origin::PcAnswer | Origin::WakeAnswer { .. } | Origin::Queued { .. } | Origin::Workflow { .. }) { mine } else { self.save(bot, &conversation, mine)? };
                match origin {
                    Origin::Routine { title, .. } => self.note(bot, &format!("Skipped: daily limit reached: {title}")),
                    Origin::Person | Origin::Job { .. } | Origin::Answer | Origin::PcAnswer | Origin::WakeAnswer { .. } | Origin::Queued { .. } | Origin::Peer { .. } | Origin::Workflow { .. } => self.note(bot, &format!("{name} has used today's limit ({}). Raise it in Settings or wait until tomorrow.", cost::dollars(settings.daily_limit_cents))),
                }
                self.host.changed(bot);
                return Ok(SendOutcome { id: saved.id, state: BrainState::DailyLimit, delivered: false });
            }
            Decision::Drop(_) | Decision::Pending => return Err(err("POTATO_REFUSED", "That message was not sent.")),
        };

        let mut mine = origin.message(now, shown.map_or(text, |s| s.0));
        if let Some((_, chips)) = shown {
            mine.attachments = chips.to_vec();
        }
        // A job's next turn is not a line in the thread: the job's own notes tell what it does.
        let saved = if matches!(origin, Origin::Job { .. } | Origin::Answer | Origin::PcAnswer | Origin::WakeAnswer { .. } | Origin::Queued { .. } | Origin::Workflow { .. }) { mine } else { self.save(bot, &conversation, mine)? };
        if matches!(origin, Origin::Person) && conversation == store::app_conversation(bot) {
            let before = self.last_turn(bot).filter(|t| !t.done && !t.stopped).map_or(0, |t| t.steps.max(t.before));
            self.save_last_turn(bot, &LastTurn { id: saved.id.clone(), before, ..LastTurn::default() });
        }
        // Only the owner's own words in the private chat reach an agent on this PC: it can read this PC's files. An allow-list, checked here,
        // before anything is counted, queued or started.
        let owner_words = matches!(origin, Origin::Person | Origin::Queued { .. } | Origin::PcAnswer) && conversation == store::app_conversation(bot) && trust.is_owner();
        if let Some(agent) = pc.filter(|_| !owner_words) {
            drop(g);
            self.note(bot, &format!("{} answers only you in your private chat, so this message was not passed on.", agent.label));
            self.host.changed(bot);
            return Ok(SendOutcome { id: saved.id, state: BrainState::Idle, delivered: false });
        }
        // A routine run is written as "due, not yet taken" before it goes to the queue; the brain's reply clears it.
        if let Origin::Routine { title, .. } = origin {
            super::routines::add_pending(&self.root, super::routines::PendingRun { id: saved.id.clone(), bot: bot.to_string(), title: title.to_string(), at_ms: now });
        }
        // A new message from the owner starts over: an error from an earlier turn must not show again if this one is stopped.
        // The owner's new request is a new start.
        if matches!(origin, Origin::Person) {
            rt.job_left = None;
        }
        if matches!(origin, Origin::Person | Origin::Queued { retry: true, .. }) {
            rt.last_error = None;
            rt.wf_save_fails.clear();
        }
        let retry = matches!(origin, Origin::Queued { retry: true, .. });
        // A retry holds lines that were each cut when first sent, plus the app's note: cutting again would lose the person's words.
        let home = self.home_of(bot);
        let clean = if retry { crate::companion::view::scrub(text, home.as_deref()) } else { store::clean_text(text, home.as_deref()) };
        let sent_text = crate::redact::text(&clean).into_inner();

        if settings.brain == BrainKind::Agents {
            drop(g);
            if self.agent_brain_id(bot).is_some() {
                return self.agent_turn(bot, &saved.id, &conversation, origin, &sent_text);
            }
            self.note(bot, "This helper answers in its agent chat on this PC. Change its model to write to it here.");
            self.host.changed(bot);
            return Ok(SendOutcome { id: saved.id, state: BrainState::Agents, delivered: false });
        }
        if let Some(blocked) = blocked {
            rt.blocked = Some(blocked);
            let line = self.blocked_note(bot, blocked);
            drop(g);
            self.note(bot, &line);
            self.host.changed(bot);
            let state = if blocked == Blocked::NeedsKey { BrainState::NeedsKey } else if blocked == Blocked::NeedsNode { BrainState::NeedsNode } else if blocked == Blocked::NeedsAgent { BrainState::NeedsAgent } else { BrainState::MissingProgram };
            return Ok(SendOutcome { id: saved.id, state, delivered: false });
        }
        if rt.keeper.is_stopped() {
            let line = log::stopped_note(&name, &rt.log.lock().lines());
            drop(g);
            self.note(bot, &line);
            self.host.changed(bot);
            return Ok(SendOutcome { id: saved.id, state: BrainState::Stopped, delivered: false });
        }
        rt.blocked = None;
        // An agent on this PC that was started without what it would be given now (a computer set up since, a switch) is replaced
        // first: the message waits for the new one. A turn that is running is left alone.
        let idle = rt.typing.is_empty() && rt.session.as_ref().is_some_and(|s| s.in_flight.is_empty() && s.shutdown_at.is_none());
        if idle && (rt.stale_key || rt.switching || fixed.is_some_and(|f| f != rt.pc_fixed)) {
            rt.keeper.person_stop();
            let actions = rt.keeper.step(now);
            self.run_actions(&mut g, bot, actions);
        }
        let rt = g.bots.entry(bot.to_string()).or_insert_with(BotRt::new);
        if rt.session.is_none() {
            // A new run starts on the talk brain; a fallback only lasts for the run it was needed in.
            rt.chain_step = 0;
        }
        if matches!(origin, Origin::Routine { .. }) {
            // Brain-started turns have their own daily cap; the person's own messages do not count against it (spec 6.2).
            let taken = cost::take_brain_turn(&self.root, &day, bot, cost::DEFAULT_BRAIN_TURNS);
            match taken {
                Ok(true) => {}
                Ok(false) => {
                    drop(g);
                    self.note(bot, &format!("{name} has started {} things on its own today. It will wait until tomorrow.", cost::DEFAULT_BRAIN_TURNS));
                    self.host.changed(bot);
                    return Err(err("POTATO_TURNS", "The brain-started turns for today are used up."));
                }
                Err(e) => return Err(err("POTATO_STORE_INVALID", e)),
            }
        }
        if pc.is_none() {
            rt.reserved.push_back(Reservation { id: saved.id.clone(), nano: estimate });
        }
        if matches!(origin, Origin::Person | Origin::Queued { .. }) && trust.is_owner() {
            if rt.clean_sends.len() > 200 {
                rt.clean_sends.clear(); // a steered message never gets its own reply: keep the set small
            }
            rt.clean_sends.insert(saved.id.clone());
        }
        if !matches!(origin, Origin::Job { .. } | Origin::Queued { retry: false, .. } | Origin::Workflow { .. }) {
            rt.sends_ms.push_back(now);
        }
        // The person writes while a turn for this chat is running: the bot reads the message between its tool rounds, and
        // until it has, the thread shows "Queued". A job keeps the message too, so a restart does not lose it.
        // (Files are touched after the engine lock is let go, below.)
        let mut keep_waiting = false;
        let mut status_run = None;
        if matches!(origin, Origin::Person | Origin::Queued { .. }) {
            let turn_open = rt.typing.contains_key(&conversation) || rt.session.as_ref().is_some_and(|s| s.in_flight.values().any(|c| *c == conversation));
            if turn_open {
                rt.queued_ids.insert(saved.id.clone());
                keep_waiting = true;
                // A status question while one tool call has run a long time: the app answers from its own record.
                if matches!(origin, Origin::Person) && super::steer::is_status_question(text) && now - rt.last_status_note_ms >= super::steer::NOTE_EVERY_MS {
                    status_run = rt.work.get(&conversation).cloned();
                }
            }
        }
        // A new turn starts clean; a message the person adds to a turn already running does not clean it.
        let running_now = rt.typing.contains_key(&conversation) || rt.session.as_ref().is_some_and(|s| s.in_flight.values().any(|c| *c == conversation));
        if !running_now {
            rt.turn_tainted.remove(&conversation);
            rt.turn_read_history.remove(&conversation);
            // A helper's report is still being relayed in this chat: the new message does not lift its lock.
            if rt.helper_relays.values().any(|c| *c == conversation) {
                rt.turn_tainted.insert(conversation.clone());
                rt.turn_read_history.insert(conversation.clone());
            }
        }
        let wake_record = wake_flow::taint_turn(rt, origin, &conversation, running_now, wake_job, now); // wake-core
        if let Origin::Peer { from_id, .. } = origin {
            rt.peer_asks.insert(saved.id.clone(), from_id.to_string());
        }
        rt.turn_trust.insert(conversation.clone(), trust);
        if matches!(origin, Origin::Routine { .. } | Origin::Workflow { .. }) {
            rt.turn_routine.insert(conversation.clone());
        } else {
            rt.turn_routine.remove(&conversation);
        }
        // Life: the owner's own private chat only. The index text joins the origin's context, one line each.
        let life_on = life_text.is_some() && rules::tool_access(trust).sandbox;
        // wake-core: the record of a card answered "Other" stands in for the origin's context.
        let context = match (origin.context().or(wake_record.as_deref()), life_text.flatten().filter(|_| life_on)) {
            (Some(a), Some(b)) => Some(format!("{a}
{b}")),
            (Some(a), None) => Some(a.to_string()),
            (None, b) => b,
        };
        let item = protocol::send_item(&protocol::SendFacts {
            id: &saved.id,
            conversation_id: &conversation,
            surface: "app",
            from_id: origin.from_id(),
            from_name: origin.from_name(),
            trust,
            text: &sent_text,
            context: context.as_deref(),
            tools,
        });
        let mut item = item;
        if retry {
            item["text"] = Value::String(sent_text.clone());
        }
        // The computer is offered only to a turn whose trust allows it (never `others`).
        let item = if matches!(origin, Origin::Person | Origin::Queued { retry: true, .. }) && trust != Trust::Others { protocol::with_images(item, images) } else { item };
        let item = protocol::with_capabilities(item, self.sandbox_offered() && rules::tool_access(trust).sandbox);
        // The owner's lent apps need no sandbox: only Potato Bot on, the Lend an App flag, and the owner's turn.
        let item = protocol::with_lend(item, self.brains.enabled() && super::live::lend_labs_on() && rules::tool_access(trust).sandbox);
        let item = protocol::with_life(item, life_on);
        // wake-core: the owner may ask for a wake-up on this turn.
        let item = protocol::with_watch(item, trust.is_owner() && super::labs::watch_on() && matches!(origin, Origin::Person | Origin::Answer | Origin::WakeAnswer { .. } | Origin::Queued { .. }));
        let item = protocol::with_workflow(item, matches!(origin, Origin::Workflow { .. }));
        let item = protocol::with_outside(item, conversation == store::app_conversation(bot) && (rt.wake_taint || rt.read_back));
        // A message that waited for another brain reaches an agent on this PC only when it is noted here (`attach_session`).
        if owner_words {
            if rt.owner_ids.len() > 200 {
                rt.owner_ids.clear(); // nothing waits this long
            }
            rt.owner_ids.insert(saved.id.clone());
        }
        self.note_checking(bot, origin, &sent_text);
        self.deliver(rt, &saved.id, &conversation, item);
        if matches!(origin, Origin::Job { .. }) {
            rt.job_turn = Some(JobTurn::Turn(saved.id.clone()));
        }
        rt.keeper.want_run(now);
        let actions = rt.keeper.step(now);
        self.run_actions(&mut g, bot, actions);
        let state = self.state_of(&g, bot, &settings, over);
        drop(g);
        if keep_waiting {
            jobs::queue_send(&self.root, bot, &saved.id, &sent_text, now);
        }
        if let Some(run) = status_run {
            let running = jobs::load(&self.root, bot).filter(jobs::Job::is_running);
            if let Some(line) = super::steer::slow_step_note(&name, &run, running.as_ref(), now) {
                if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
                    rt.last_status_note_ms = now;
                }
                self.note(bot, &line);
            }
        }
        self.host.changed(bot);
        Ok(SendOutcome { id: saved.id, state, delivered: true })
    }

    /// Puts a `send` into the live session's inbox, or keeps it for the next one.
    fn deliver(&self, rt: &mut BotRt, id: &str, conversation: &str, item: Value) {
        match rt.session.as_mut() {
            Some(session) if session.shutdown_at.is_none() && !rt.stale_key && !rt.switching => {
                session.send_index.insert(id.to_string(), session.inbox.end());
                session.in_flight.insert(id.to_string(), conversation.to_string());
                session.inbox.push(item);
                self.cv.notify_all();
            }
            _ => rt.queued.push(item),
        }
    }

    /// "Start again": forgets the crashes and starts.
    pub fn start_bot(&self, bot: &str) -> Result<()> {
        self.require_bot(bot)?;
        if hold::is_held(&self.root) {
            return Err(err("POTATO_PAUSED", "Bots are paused. Press Start bots again to resume."));
        }
        let now = self.host.now_ms();
        let settings = self.settings_for(bot, &store::load_settings(&self.root)?);
        let blocked = self.preflight(bot, &settings);
        let mut g = self.inner.lock();
        let rt = g.bots.entry(bot.to_string()).or_insert_with(BotRt::new);
        rt.blocked = blocked;
        if blocked.is_none() && settings.brain != BrainKind::Agents && self.brains.enabled() {
            rt.keeper.retry(now);
            let actions = rt.keeper.step(now);
            self.run_actions(&mut g, bot, actions);
        }
        drop(g);
        self.host.changed(bot);
        Ok(())
    }

    /// The page's Stop button: asks the brain to leave. The next message starts it again.
    pub fn stop_bot(&self, bot: &str) {
        self.cancel_agent(bot);
        let now = self.host.now_ms();
        let mut g = self.inner.lock();
        if let Some(rt) = g.bots.get_mut(bot) {
            rt.keeper.person_stop();
            rt.stop_reason = Some("stopped_by_you".into());
            let actions = rt.keeper.step(now);
            self.run_actions(&mut g, bot, actions);
        }
        drop(g);
        self.host.changed(bot);
    }

    /// The page's Stop button as the person pressed it: the bot's job ends for good, then the brain leaves. Other
    /// restarts of the brain (a new persona, a new key) use `stop_bot` and leave the job running.
    pub fn stop_bot_by_person(&self, bot: &str) {
        self.stop_job(bot, jobs::reason::STOPPED_BY_YOU);
        self.mark_stopped(bot);
        if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
            rt.person_stopped = true;
            rt.job_left = None;
        }
        self.stop_bot(bot);
    }

    /// "Stop everything" (Pause all, the Potato Bot switch): the person means it, so no line is shown as cut off.
    pub(super) fn mark_all_stopped(&self) {
        for bot in store::load_bots(&self.root).unwrap_or_default() {
            self.mark_stopped(&bot.id);
        }
    }

    /// The person stopped work that was going on: its line says so, and nothing else about it.
    fn mark_stopped(&self, bot: &str) {
        let agent = self.agent_runs.lock().contains_key(bot);
        let Some(mark) = self.last_turn(bot) else { return };
        let mut g = self.inner.lock();
        let rt = g.bots.get_mut(bot);
        // Only when what is running is that line: stopping a routine says nothing about an earlier line.
        let holds = |r: &BotRt| {
            r.queued.iter().any(|i| i.get("id").and_then(Value::as_str).is_some_and(|id| mark.covers(id)))
                || r.turn_lines.contains(&mark.id)
                || r.session.as_ref().is_some_and(|s| s.in_flight.keys().any(|id| mark.covers(id)))
        };
        if !(agent || rt.as_ref().is_some_and(|r| holds(r))) {
            return;
        }
        if let Some(rt) = rt {
            rt.last_error = None;
        }
        drop(g);
        self.change_last_turn(bot, |t| (t.stopped, t.cut) = (true, false));
    }

    /// How many brains are running right now (the "stop everything" sheet counts them).
    pub fn running_bots(&self) -> usize {
        self.inner.lock().bots.values().filter(|rt| rt.session.is_some()).count()
    }

    /// Stops every brain now: the kill switch, the panic button and the app's exit. Each brain is asked to
    /// leave and given `grace`; what is still there is killed with its whole tree.
    pub fn stop_all(&self, grace: Duration) {
        let bots: Vec<String> = self.inner.lock().bots.keys().cloned().collect();
        for bot in &bots {
            self.ask_to_leave(bot);
        }
        self.finish_stops(&bots, grace);
    }

    fn stop_all_of(&self, bot: &str, grace: Duration) {
        self.ask_to_leave(bot);
        self.finish_stops(&[bot.to_string()], grace);
    }

    fn ask_to_leave(&self, bot: &str) {
        self.cancel_agent(bot);
        let now = self.host.now_ms();
        let mut g = self.inner.lock();
        if let Some(rt) = g.bots.get_mut(bot) {
            rt.keeper.person_stop();
            // Stop all, the Potato Bot switch, the app closing or updating: all of them come through here.
            rt.stop_reason = Some("update_or_stop_all".into());
            let actions = rt.keeper.step(now);
            self.run_actions(&mut g, bot, actions);
        }
    }

    fn finish_stops(&self, bots: &[String], grace: Duration) {
        let deadline = std::time::Instant::now() + grace;
        loop {
            let mut any = false;
            {
                let mut g = self.inner.lock();
                for bot in bots {
                    let gone = g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()).map(|s| s.child.try_wait().is_some());
                    match gone {
                        Some(true) => self.end_session(&mut g, bot, true),
                        Some(false) => any = true,
                        None => {}
                    }
                }
            }
            if !any || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let mut g = self.inner.lock();
        for bot in bots {
            if let Some(session) = g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()) {
                session.child.kill_tree();
            }
            self.end_session(&mut g, bot, true);
        }
        drop(g);
        for bot in bots {
            self.host.changed(bot);
        }
    }

    /// Potato Bot on or off (the Labs switch). Off kills every brain, makes the brain routes 404 and
    /// withdraws the helper cards.
    pub fn set_enabled(&self, on: bool) {
        let was = self.brains.enabled();
        if was && !on {
            self.mark_all_stopped();
            // The routes stay open for a moment so `shutdown` can reach a brain; then they close and
            // whatever is left is killed.
            self.stop_all(Duration::from_millis(300));
            self.brains.set_enabled(false);
            self.stop_all(Duration::ZERO);
            self.withdraw_cards();
            self.host.close_chats();
        } else {
            self.brains.set_enabled(on);
        }
    }

    /// A card nobody answered is withdrawn when Potato Bot goes off.
    fn withdraw_cards(&self) {
        let Ok(bots) = store::load_bots(&self.root) else { return };
        for bot in bots {
            for request_id in self.open_card_ids(&bot.id) {
                let mut row = Message::new(self.host.now_ms(), FromKind::Note, None, MsgKind::HelperResult, "Withdrawn: Potato Bot was switched off.");
                row.request_id = Some(request_id);
                let _ = self.save(&bot.id, &store::app_conversation(&bot.id), row);
            }
            self.host.changed(&bot.id);
        }
    }

    // ---- views ---------------------------------------------------------------------------------

    pub(super) fn open_card_ids(&self, bot: &str) -> Vec<String> {
        let Ok(messages) = store::read_helper_messages(&self.root, &store::app_conversation(bot)) else { return Vec::new() };
        let closed: Vec<&str> = messages.iter().filter(|m| m.kind == MsgKind::HelperResult).filter_map(|m| m.request_id.as_deref()).collect();
        messages
            .iter()
            .filter(|m| m.kind == MsgKind::HelperCard)
            .filter_map(|m| m.request_id.clone())
            .filter(|id| !closed.contains(&id.as_str()))
            .collect()
    }

    fn state_of(&self, g: &Inner, bot: &str, settings: &store::Settings, over: bool) -> BrainState {
        if !self.brains.enabled() {
            return BrainState::Off;
        }
        if settings.brain == BrainKind::Agents {
            // An approved agent of the owner's own runs in the sandbox; no companion chat stands in for the thread.
            if self.agent_brain_id(bot).is_some() {
                return if self.agent_running(bot) { BrainState::Ready } else { BrainState::Idle };
            }
            return BrainState::Agents;
        }
        // refused at its version check: its process only hands out the refusal, so it is not "Running"
        if self.pc_agent(bot).is_some_and(|a| self.pc_state(a) == "untested") {
            return BrainState::NeedsAgent;
        }
        let Some(rt) = g.bots.get(bot) else {
            return match self.preflight_cheap(bot, settings) {
                Some(Blocked::NeedsKey) => BrainState::NeedsKey,
                Some(Blocked::NeedsNode) => BrainState::NeedsNode,
                Some(Blocked::MissingProgram) => BrainState::MissingProgram,
                Some(Blocked::NeedsAgent) => BrainState::NeedsAgent,
                _ if over => BrainState::DailyLimit,
                _ => BrainState::Idle,
            };
        };
        match rt.keeper.phase() {
            Phase::Stopped => return BrainState::Stopped,
            Phase::Starting { .. } => return BrainState::Starting,
            Phase::Waiting { .. } => return BrainState::Restarting,
            Phase::Ready => {
                return if over && rt.paused_for_limit.is_some() { BrainState::DailyLimit } else { BrainState::Ready };
            }
            Phase::Off => {}
        }
        match rt.blocked.or_else(|| self.preflight_cheap(bot, settings)) {
            Some(Blocked::NeedsKey) => BrainState::NeedsKey,
            Some(Blocked::NeedsNode) => BrainState::NeedsNode,
            Some(Blocked::MissingProgram) => BrainState::MissingProgram,
                Some(Blocked::NeedsAgent) => BrainState::NeedsAgent,
            _ if over => BrainState::DailyLimit,
            _ => BrainState::Idle,
        }
    }

    /// Like `preflight`, but never probes Node (a probe can take seconds): the key only, and what the
    /// last probe found.
    fn preflight_cheap(&self, bot: &str, settings: &store::Settings) -> Option<Blocked> {
        match settings.brain {
            BrainKind::Deepseek if !self.has_key() => Some(Blocked::NeedsKey),
            BrainKind::Anthropic if !self.has_anthropic_key() => Some(Blocked::NeedsKey),
            BrainKind::AnthropicPlan if self.host.plan_program().is_none() => Some(Blocked::NeedsKey),
            BrainKind::Custom if !self.has_provider_key(bot) || !settings.custom.ready() => Some(Blocked::NeedsKey),
            BrainKind::Acp => self.acp_preflight(bot),
            _ => None,
        }
    }

    pub fn state(&self) -> Result<PotatoState> {
        let settings = store::load_settings(&self.root)?;
        let now = self.host.now_ms();
        let day = self.host.local_day(now);
        let reads = store::load_reads(&self.root)?;
        let mask = secrets::mask(self.host.secret(SECRET_DEEPSEEK).as_deref());
        let key = KeyView { checked_ok: mask.set && super::helpers::key_checked(&self.root, SECRET_DEEPSEEK), set: mask.set, last4: mask.last4 };
        let node = match self.launcher.node() {
            NodeState::Ready { .. } => NodeView { ready: true, found: None },
            NodeState::Missing => NodeView { ready: false, found: None },
            NodeState::TooOld { found } => NodeView { ready: false, found: Some(found) },
        };
        let archived = store::load_archived(&self.root)?;
        let mut bots = Vec::new();
        for bot in store::load_bots(&self.root)? {
            let used = cost::day_of(&self.root, &day, &bot.id).map(|d| d.cost_nano()).unwrap_or(0);
            let over = self.pc_agent(&bot.id).is_none() && cost::budget_with(used, settings.daily_limit()) == Budget::Over;
            let thread = store::read_messages(&self.root, &store::app_conversation(&bot.id), 200, self.home_of(&bot.id).as_deref()).unwrap_or_default();
            let read_at = reads.get(&bot.id).copied().unwrap_or(0);
            let unread = thread.iter().filter(|m| m.from.kind == FromKind::Bot && m.at > read_at).count() as u32;
            let last = thread.iter().rev().find(|m| m.kind != MsgKind::Note);
            let job_running = jobs::load(&self.root, &bot.id).is_some_and(|j| j.is_running());
            // Read before the lock is taken: it looks at the bot's settings.
            let pc_agent = self.pc_agent(&bot.id).map(|a| a.label);
            // The owner's newest line has no answer and is older than this run: the reason is the one saved, if any.
            // A stopped job comes back as plain "not answered", so its button asks with care (`retry`).
            let restored = thread
                .iter()
                .rposition(|m| m.from.kind == FromKind::You && m.kind == MsgKind::Text)
                // Only a line this version knows about: stopped by the person, cut off, or left by an earlier run.
                .and_then(|i| {
                    let t = self.last_turn(&bot.id).filter(|t| t.id == thread[i].id)?;
                    let open = !t.done && !answered_after(&thread[i + 1..]);
                    if t.stopped {
                        return open.then(|| (STOPPED_BY_PERSON.to_string(), None));
                    }
                    (t.cut || (open && thread[i].at < self.booted_ms)).then(|| (t.code.unwrap_or_else(|| UNANSWERED.to_string()), t.brain))
                });
            let g = self.inner.lock();
            let rt = g.bots.get(&bot.id);
            let busy = rt.is_some_and(|r| !r.typing.is_empty() || !r.queued.is_empty() || r.session.as_ref().is_some_and(|s| !s.in_flight.is_empty()));
            let brain_state = self.state_of(&g, &bot.id, &self.settings_for(&bot.id, &settings), over);
            let restored = restored.filter(|_| !busy);
            let error_brain = rt.and_then(|r| r.last_error.and(r.failed_brain)).or_else(|| restored.as_ref().and_then(|r| r.1));
            let view = BotView {
                archived: archived.contains(&bot.id),
                name: self.name_of(&bot.id),
                talk_persona: bot.talk_persona.clone(),
                brain_state,
                talk_brain: bot_settings::load(&self.root, &bot.id).unwrap_or_default().brain,
                last_error: rt.and_then(|r| r.last_error.map(|c| if job_stopped(c, r.last_steps) { JOB_STOPPED.to_string() } else { r.last_plan.unwrap_or(c.as_str()).to_string() })).or_else(|| restored.map(|r| r.0)),
                error_brain,
                typing: rt.is_some_and(|r| r.typing.values().any(|at| now - *at < TYPING_TTL_MS)),
                work: rt.and_then(|r| super::work::shown(&r.work, &r.typing, &store::app_conversation(&bot.id))).map(|mut w| {
                    // A turn that ended inside a running job is not the end of the work: the next turn starts by itself.
                    w.continues = job_running;
                    w
                }),
                partial: rt.and_then(|r| r.partial.get(&store::app_conversation(&bot.id)).filter(|t| !t.is_empty()).cloned()),
                mood: rt.and_then(|r| r.mood.clone()),
                provider: rt.and_then(|r| r.provider.clone()),
                pc_agent,
                pc_blocked: self.pc_agent(&bot.id).filter(|a| self.pc_state(a) != "ready").map(|_| self.acp_blocked_words(&bot.id)),
                unread,
                last_line: last.map(|m| m.text.chars().take(80).collect()),
                last_at: last.map(|m| m.at),
                used_today_nano: used,
                limit_cents: settings.daily_limit_cents,
                limit_off: settings.daily_limit_off,
                open_cards: (self.open_card_ids(&bot.id).len() + crate::potato::cards::open_cards(&self.root, &bot.id).iter().filter(|c| !crate::potato::cards::in_room(c)).count()) as u32,
                id: bot.id,
            };
            drop(g);
            bots.push(view);
        }
        Ok(PotatoState { enabled: self.brains.enabled(), settings, key, node, bots })
    }

    /// The process id of the bot's running brain, if it has one.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn brain_pid(&self, bot: &str) -> Option<u32> {
        self.inner.lock().bots.get(bot).and_then(|rt| rt.session.as_ref()).map(|s| s.child.pid())
    }

    /// One line the app itself writes into the bot's log (who answered a card, why the brain stopped, how long a reply took).
    /// Never call this with the service lock held.
    pub(super) fn log_note(&self, bot: &str, line: &str) {
        if let Some(rt) = self.inner.lock().bots.get(bot) {
            rt.log.lock().push(line, &[]);
        }
    }

    /// The cleaned lines of the brain's log (200 at most).
    pub fn log_lines(&self, bot: &str) -> Vec<String> {
        self.inner.lock().bots.get(bot).map(|rt| rt.log.lock().lines()).unwrap_or_default()
    }

    // ---- hooks for the helpers (helpers.rs) ---------------------------------------------------

    /// Puts one item into the live brain's inbox. False when the bot has no running brain (or one that is
    /// leaving): the item is not kept, because a brain that starts later knows nothing of the request.
    pub(super) fn push_to_brain(&self, bot: &str, item: Value) -> bool {
        let mut g = self.inner.lock();
        match g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()) {
            Some(session) if session.shutdown_at.is_none() => {
                session.inbox.push(item);
                self.cv.notify_all();
                true
            }
            _ => false,
        }
    }

    /// Whether the brain may be given a turn of its own now: it is not paused for the day's limit and the
    /// day's cost is under the limit.
    pub(super) fn brain_may_take_a_turn(&self, bot: &str) -> bool {
        let Ok(settings) = store::load_settings(&self.root) else { return false };
        let day = self.host.local_day(self.host.now_ms());
        let used = cost::day_of(&self.root, &day, bot).map(|d| d.cost_nano()).unwrap_or(0);
        if cost::budget_with(used, settings.daily_limit()) == Budget::Over {
            return false;
        }
        !self.inner.lock().bots.get(bot).is_some_and(|rt| rt.paused_for_limit.is_some())
    }

    /// A helper is still working: the idle timer of that bot's brain does not run out.
    pub(super) fn keep_awake(&self, bot: &str) {
        let now = self.host.now_ms();
        if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
            rt.keeper.touch(now);
        }
    }

    /// The brain the bot's last run was started on, and the key it was given.
    pub(super) fn ran_with(&self, bot: &str) -> Option<(BrainKind, Option<String>)> {
        self.inner.lock().bots.get(bot).and_then(|rt| rt.ran.map(|kind| (kind, rt.key_used.clone())))
    }

    pub(super) fn host(&self) -> &Arc<dyn Host> {
        &self.host
    }

    pub(super) fn changed(&self, bot: &str) {
        self.host.changed(bot);
    }

    // ---- keeper actions ------------------------------------------------------------------------

    fn run_actions(&self, g: &mut Inner, bot: &str, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Spawn => self.spawn(g, bot),
                Action::Shutdown => {
                    let now = self.host.now_ms();
                    if let Some(session) = g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()) {
                        if session.shutdown_at.is_none() {
                            session.shutdown_at = Some(now);
                            session.inbox.push(protocol::shutdown_item());
                            self.cv.notify_all();
                        }
                    }
                }
                Action::Kill => {
                    if let Some(rt) = g.bots.get_mut(bot) {
                        rt.log.lock().push("the brain did not say hello in time", &[]);
                        rt.stop_reason = Some("no_hello".into());
                    }
                    if let Some(session) = g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()) {
                        session.child.kill_tree();
                    }
                    self.end_session(g, bot, false);
                }
                Action::RaiseStopped => {
                    let name = self.name_of(bot);
                    let lines = g.bots.get(bot).map(|rt| rt.log.lock().lines()).unwrap_or_default();
                    let line = log::stopped_note(&name, &lines);
                    self.note(bot, &line);
                    self.note_waiting_rooms(g, bot, &line);
                }
            }
        }
    }

    /// A bot that cannot start leaves its reason in every group that has a line waiting for it, so a person who wrote
    /// in a group is never left with silence.
    fn note_waiting_rooms(&self, g: &Inner, bot: &str, text: &str) {
        let Some(rt) = g.bots.get(bot) else { return };
        let mut seen: Vec<&str> = Vec::new();
        for item in &rt.queued {
            let Some(conversation) = item.get("conversationId").and_then(Value::as_str) else { continue };
            if store::app_room_of(conversation).is_none() || seen.contains(&conversation) {
                continue;
            }
            seen.push(conversation);
            self.conversation_note(bot, conversation, self.host.now_ms(), text);
        }
    }

    fn spawn(&self, g: &mut Inner, bot: &str) {
        let now = self.host.now_ms();
        let rt = g.bots.entry(bot.to_string()).or_insert_with(BotRt::new);
        match self.try_spawn(rt, bot) {
            Ok(()) => {
                rt.stop_reason = None;
                rt.keeper.spawned(now);
            }
            Err(Some(blocked)) => {
                // Not a crash: it waits for the person.
                rt.blocked = Some(blocked);
                rt.keeper.person_stop();
                let line = self.blocked_note(bot, blocked);
                self.note(bot, &line);
                self.note_waiting_rooms(g, bot, &line);
            }
            Err(None) => {
                let actions = rt.keeper.spawn_failed(now);
                self.run_actions(g, bot, actions);
            }
        }
    }

    /// Starts the process. `Err(Some(_))`: something the person must fix; `Err(None)`: it failed (a crash).
    fn try_spawn(&self, rt: &mut BotRt, bot: &str) -> std::result::Result<(), Option<Blocked>> {
        let settings = self.settings_for(bot, &store::load_settings(&self.root).map_err(fail)?);
        let bot_own = bot_settings::load(&self.root, bot).map_err(fail)?;
        if settings.brain == BrainKind::Agents {
            return Err(None);
        }
        if settings.brain == BrainKind::Acp {
            let fixed = self.pc_agent(bot).map(|a| self.pc_fixed(bot, a)).unwrap_or_default();
            let child = self.start_acp_brain(bot, &bot_own)?;
            rt.ran = Some(BrainKind::Acp);
            rt.key_used = None;
            rt.pc_fixed = fixed;
            self.attach_session(rt, bot, child, Vec::new());
            return Ok(());
        }
        let node = match self.launcher.node() {
            NodeState::Ready { path, .. } => path,
            _ => return Err(Some(Blocked::NeedsNode)),
        };
        let resources = self.host.resources();
        let script = super::sidecar::script_path(resources.as_deref()).ok_or(Some(Blocked::MissingProgram))?;
        let url = self.host.bridge_url().ok_or(Some(Blocked::NoBridge))?;
        let key = self.host.secret(SECRET_DEEPSEEK).filter(|k| !k.trim().is_empty());
        let provider_key = self.brain_key(bot, BrainKind::Custom);
        let chain = fallback::chain(settings.brain, &settings.fallbacks, key.is_some());
        rt.chain_step = rt.chain_step.min(chain.len() - 1);
        let kind = chain[rt.chain_step];
        rt.ran = Some(kind);
        let own_key = self.brain_key(bot, kind);
        rt.key_used = own_key.clone();
        let go_key = own_key.clone().filter(|_| kind == BrainKind::Go);
        let api_key = own_key.clone().filter(|_| kind == BrainKind::Anthropic);
        let plan_bin = (kind == BrainKind::AnthropicPlan).then(|| self.host.plan_program()).flatten();
        if kind == BrainKind::Deepseek && key.is_none() {
            return Err(Some(Blocked::NeedsKey));
        }
        if kind == BrainKind::Anthropic && api_key.is_none() {
            return Err(Some(Blocked::NeedsKey));
        }
        // The person's own program is missing: the same stop as a missing key, with its own plain sentence in the picker.
        if kind == BrainKind::AnthropicPlan && plan_bin.is_none() {
            return Err(Some(Blocked::NeedsKey));
        }
        if kind == BrainKind::Custom && (provider_key.is_none() || !settings.custom.ready()) {
            return Err(Some(Blocked::NeedsKey));
        }
        let pack = store::load_bots(&self.root).map_err(fail)?.into_iter().find(|b| b.id == bot).map(|b| b.talk_persona).ok_or(None::<Blocked>)?;
        let cwd = store::ensure_brain_dirs(&self.root, bot).map_err(fail)?;
        if let Some(persona) = resources.as_ref().map(|r| r.join("persona")).filter(|p| p.is_dir()) {
            store::seed_persona(&self.root, bot, &persona).map_err(fail)?;
        }
        let token = auth::mint_token();
        let host_env = self.host.host_env();
        let vault = store::vault_dir(&self.root, bot).map_err(fail)?;
        let persona_dir = store::persona_dir(&self.root, bot).map_err(fail)?;
        // The instructions in use travel the same way as the persona: a file in the persona folder.
        bot_settings::write_instructions_file(&persona_dir, &bot_own).map_err(fail)?;
        let state_dir = store::state_dir(&self.root, bot).map_err(fail)?;
        let share_dir = store::share_dir(&self.root, bot).map_err(fail)?;
        let brain_env = env::build(&env::Inputs {
            brain: match kind {
                BrainKind::Go => Brain::Go,
                BrainKind::Custom => Brain::Custom,
                BrainKind::Anthropic => Brain::Anthropic,
                BrainKind::AnthropicPlan => Brain::AnthropicPlan,
                _ => Brain::DeepSeek,
            },
            pack: &pack,
            model: match kind {
                BrainKind::Custom => Some(settings.custom.model.as_str()),
                BrainKind::Go => Some(settings.go_model.as_str()),
                BrainKind::Anthropic | BrainKind::AnthropicPlan => Some(anthropic_model_for(kind, &settings.anthropic_model)),
                _ => None,
            },
            vault: &vault,
            persona_dir: &persona_dir,
            state_dir: &state_dir,
            share_dir: &share_dir,
            url: &url,
            token: &token,
            bot,
            session_salt: &store::session_salt(&self.root),
            deepseek_key: key.as_deref(),
            go_key: go_key.as_deref(),
            custom_base_url: Some(settings.custom.base_url.as_str()),
            custom_key: provider_key.as_deref(),
            anthropic_key: api_key.as_deref(),
            plan_bin: plan_bin.as_ref().map(|p| p.to_string_lossy()).as_deref(),
            host: &host_env,
        });
        let secret_values = brain_env.secrets();
        self.brains.register(bot, &token);
        let ring = rt.log.clone();
        let hide = secret_values.clone();
        let sink: LineSink = Arc::new(move |line: &str| {
            let cleaned = ring.lock().push(line, &hide);
            if super::log::is_failure_line(&cleaned) {
                // Why a turn failed (a code, a short reason, numbers) is worth seeing without debug logging.
                tracing::info!(target: "potato_brain", "{cleaned}");
            } else {
                tracing::debug!(target: "potato_brain", "{cleaned}");
            }
        });
        let spec = SpawnSpec { node, script, cwd, env: brain_env };
        match self.launcher.spawn(&spec, sink) {
            Ok(child) => {
                self.brains.set_pid(bot, child.pid());
                self.attach_session(rt, bot, child, secret_values);
                Ok(())
            }
            Err(e) => {
                self.brains.unregister(bot);
                tracing::warn!(%bot, error = %e, "could not start the brain");
                rt.log.lock().push(&e, &[]);
                Err(None)
            }
        }
    }

    /// The key a brain of this kind is started with for this bot (`None`: it takes none, or none is saved).
    pub(super) fn brain_key(&self, bot: &str, kind: BrainKind) -> Option<String> {
        let saved = |name: &str| self.host.secret(name).filter(|k| !k.trim().is_empty());
        match kind {
            BrainKind::Deepseek => saved(SECRET_DEEPSEEK),
            BrainKind::Go => saved(SECRET_GO).or_else(|| self.host.go_key().filter(|k| !k.trim().is_empty())),
            BrainKind::Anthropic => saved(SECRET_ANTHROPIC),
            BrainKind::Custom => self.host.secret(&provider_secret_name(bot)).or_else(|| self.host.secret(SECRET_PROVIDER)).filter(|k| !k.trim().is_empty()),
            _ => None,
        }
    }

    /// A key was saved or removed: every brain that was started with another value of it has to start again.
    pub(super) fn restart_stale_brains(&self) {
        let mut g = self.inner.lock();
        let bots: Vec<String> = g.bots.keys().cloned().collect();
        for bot in bots {
            if let Some(rt) = g.bots.get_mut(&bot).filter(|rt| rt.session.is_some()) {
                rt.stale_key = rt.ran.is_some_and(|kind| self.brain_key(&bot, kind) != rt.key_used);
            }
            self.leave_if_stale(&mut g, &bot);
        }
    }

    /// Asks a brain with a replaced key to leave, once no turn of it is open. Lines that wait start the next one.
    fn leave_if_stale(&self, g: &mut Inner, bot: &str) {
        let now = self.host.now_ms();
        let Some(rt) = g.bots.get_mut(bot) else { return };
        // A line the brain has not read yet is not a turn in progress: it goes on to the next brain.
        let idle = rt.typing.is_empty() && rt.session.as_ref().is_some_and(|s| s.shutdown_at.is_none() && s.in_flight.keys().all(|id| rt.switching && s.send_index.get(id).is_some_and(|at| *at >= s.inbox.handed)));
        if !(rt.stale_key || rt.switching) || !idle {
            return;
        }
        rt.stop_reason = Some(if rt.switching { "brain_changed" } else { "key_changed" }.into());
        rt.keeper.person_stop();
        let actions = rt.keeper.step(now);
        self.run_actions(g, bot, actions);
        if let Some(rt) = g.bots.get_mut(bot).filter(|rt| !rt.queued.is_empty()) {
            rt.keeper.want_run(now);
        }
    }

    /// Makes the new process the bot's session: what waited for a brain is handed to it, in order.
    fn attach_session(&self, rt: &mut BotRt, bot: &str, child: Box<dyn Child>, secret_values: Vec<String>) {
        let mut inbox = Inbox::default();
        // An agent on this PC takes only the owner's own messages, holds no money and is never paused for a limit.
        let pc = self.pc_agent(bot).is_some();
        rt.pc_session = pc;
        if pc {
            let owners = &rt.owner_ids;
            rt.queued.retain(|i| i.get("id").and_then(Value::as_str).is_some_and(|id| owners.contains(id)));
            rt.reserved.clear();
        }
        // Paused for the daily limit: the new brain hears about it before any message it is given.
        if rt.paused_for_limit.is_some() && !pc {
            inbox.push(protocol::pause_item(PauseReason::DailyLimit));
        }
        // The brain keeps the chat only in its memory: a new one is first told the last turns, before any send.
        let pending: Vec<&str> = rt.queued.iter().filter_map(|i| i.get("id").and_then(Value::as_str)).collect();
        let turns = self.recent_turns(bot, &pending);
        if !turns.is_empty() {
            inbox.push(protocol::history_item(&store::app_conversation(bot), &turns));
        }
        let mut session = Session {
            child,
            inbox: Inbox::default(),
            secrets: secret_values,
            shutdown_at: None,
            in_flight: HashMap::new(),
            send_index: HashMap::new(),
        };
        // A send that comes back from a dead session holds its place on the limit again, once.
        let estimate = rt.reserve_estimate();
        for item in rt.queued.drain(..) {
            // A Space line that waited too long for a brain is history by now, not a question.
            // (handoff: a job the owner accepted is still wanted, and says so itself when it took too long.)
            if item.get("type").and_then(Value::as_str) == Some("space") && item.get("handoff").is_none() {
                let at = item.pointer("/line/at").and_then(Value::as_i64).unwrap_or(0);
                if self.host.now_ms() - at > SPACE_LINE_MAX_AGE_MS {
                    continue;
                }
            }
            if let (Some(id), Some(conversation)) = (item.get("id").and_then(Value::as_str), item.get("conversationId").and_then(Value::as_str)) {
                session.send_index.insert(id.to_string(), inbox.end());
                session.in_flight.insert(id.to_string(), conversation.to_string());
                if !pc && !rt.reserved.iter().any(|r| r.id == id) {
                    rt.reserved.push_back(Reservation { id: id.to_string(), nano: estimate });
                }
            }
            inbox.push(item);
        }
        session.inbox = inbox;
        rt.session = Some(session);
        rt.stale_key = false;
        rt.provider = None;
        self.cv.notify_all();
    }

    /// A helper's report is outside text: mark the private chat's turn like a page read, so nothing lasting follows from it.
    pub(super) fn lock_turn_for_helper_report(&self, bot: &str, request_id: &str) {
        let conversation = store::app_conversation(bot);
        if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
            if rt.helper_relays.len() > 50 {
                rt.helper_relays.clear();
            }
            rt.helper_relays.insert(request_id.to_string(), conversation.clone());
            rt.turn_tainted.insert(conversation.clone());
            rt.turn_read_history.insert(conversation);
        }
    }

    /// The owner's chat as `(role, text)`: his own lines and the bot's clean replies (never a sandbox agent's, a notification's or a crash's text), the last 20 turns (40 lines), without
    /// the lines still waiting to be sent. Notes, cards, other speakers and routine or job lines are left out.
    fn recent_turns(&self, bot: &str, pending: &[&str]) -> Vec<(&'static str, String)> {
        let rows = store::read_messages(&self.root, &store::app_conversation(bot), 40, self.home_of(bot).as_deref()).unwrap_or_default();
        let mut turns: Vec<(&'static str, String)> = Vec::new();
        // The newest line's own turn, while it has no answer: the history must not call it handled.
        let mark = self.last_turn(bot).filter(|t| !t.done);
        let waits = |id: &str| pending.contains(&id) || mark.as_ref().is_some_and(|t| t.covers(id) && pending.iter().any(|p| t.covers(p)));
        // A bot reply that is not kept was seen since the person's last line.
        let mut left_out = false;
        for (i, m) in rows.iter().enumerate().filter(|(_, m)| m.kind == MsgKind::Text && !waits(&m.id)) {
            let line = match m.from.kind {
                FromKind::You => ("user", m.text.clone()),
                FromKind::Bot if m.clean => ("assistant", m.text.clone()),
                FromKind::Bot => {
                    left_out = true;
                    continue;
                }
                _ => continue,
            };
            // A message with no kept reply (stopped, or answered by a line that is not kept) must not run into the next one.
            if line.0 == "user" && turns.last().is_some_and(|t| t.0 == "user") {
                turns.push(("assistant", if left_out { UNKEPT_REPLY } else { NO_REPLY_KEPT }.to_string()));
            }
            left_out = false;
            turns.push(line);
            if let Some(t) = mark.as_ref().filter(|t| m.from.kind == FromKind::You && t.covers(&m.id) && !answered_after(&rows[i + 1..])) {
                let text = if t.stopped { STOPPED_REPLY } else if t.steps > 0 || t.unknown { UNFINISHED_REPLY } else { NOT_ANSWERED_REPLY };
                turns.push(("assistant", text.to_string()));
            }
        }
        if turns.last().is_some_and(|t| t.0 == "user") {
            turns.push(("assistant", if left_out { UNKEPT_REPLY } else { NO_REPLY_KEPT }.to_string()));
        }
        turns
    }

    /// The session is over (the process left or was killed): forget its token, keep what was not
    /// handed to it for the next one, and say so for what it never answered.
    fn end_session(&self, g: &mut Inner, bot: &str, asked: bool) {
        let now = self.host.now_ms();
        let Some(rt) = g.bots.get_mut(bot) else { return };
        let Some(session) = rt.session.take() else { return };
        rt.clean_sends.clear();
        rt.helper_relays.clear();
        let mut older: Vec<String> = rt.turn_asked.drain(..).chain(rt.turn_lines.drain(..)).collect();
        let person_stopped = std::mem::take(&mut rt.person_stopped);
        let switching = std::mem::take(&mut rt.switching);
        // Why it ended, in the app log and in the bot's own log: a stop that nobody explained was a guess before.
        let reason = rt.stop_reason.take().unwrap_or_else(|| if rt.keeper.stopped_idle() { "idle".into() } else if asked { "stopped".into() } else { "crashed".into() });
        tracing::info!(%bot, reason = %reason, "brain stopped");
        rt.log.lock().push(&format!("brain stopped: {reason}"), &[]);
        // Whatever the dead session had in flight is not charged by it: its holds go back. A requeued send holds
        // its place again when it is handed to the next session.
        rt.reserved.retain(|r| !session.in_flight.contains_key(&r.id));
        self.brains.unregister(bot);
        let _ = &session.secrets;
        rt.typing.clear();
        rt.work.clear();
        let mut partial = std::mem::take(&mut rt.partial);
        self.calls.end_bot(self.port.lock().as_ref(), bot);
        let mut lost: Vec<(String, String)> = Vec::new();
        for (id, conversation) in &session.in_flight {
            let index = session.send_index.get(id).copied().unwrap_or(0);
            // The person's Stop cancels every message of theirs in the chat that is not answered yet, handed or not: none is answered later
            // unless sent again. Only what arrived after the Stop (it was queued, not in flight) goes on to the next brain.
            let cancelled = person_stopped && *conversation == store::app_conversation(bot);
            if index >= session.inbox.handed && !cancelled {
                // Never handed to the brain: it goes to the next one.
                if let Some(item) = session.inbox.items.get((index.saturating_sub(session.inbox.base)) as usize) {
                    rt.queued.push(item.clone());
                    if !rt.reserved.iter().any(|r| &r.id == id) {
                        rt.reserved.push_back(Reservation { id: id.clone(), nano: rt.reserve_estimate() });
                    }
                }
            } else {
                lost.push((id.clone(), conversation.clone()));
                rt.queued_ids.remove(id);
                if *conversation == store::app_conversation(bot) {
                    self.change_last_turn(bot, |t| t.cut |= t.covers(id));
                }
            }
        }
        // Older lines that die with this brain are asked again with the newest one. The brain had them, so they may have run.
        // Not after the person's Stop.
        let dm = store::app_conversation(bot);
        let died: Vec<String> = lost.iter().filter(|(_, conversation)| *conversation == dm).map(|(id, _)| id.clone()).collect();
        if !person_stopped && !died.is_empty() {
            older.extend(died);
            self.change_last_turn(bot, |t| {
                for line in &older {
                    if !t.done && !t.asks(line) {
                        t.missed.push(line.clone());
                        t.unknown = true;
                    }
                }
            });
        }
        // The job turn the dead brain was running is gone (unless it waits in the queue for the next brain): the job
        // starts its next turn again from its file (`job_flow.rs`).
        let queued_job_turn = matches!(&rt.job_turn, Some(JobTurn::Turn(id)) if rt.queued.iter().any(|i| i.get("id").and_then(Value::as_str) == Some(id.as_str())));
        if !queued_job_turn {
            rt.job_turn = None;
        }
        rt.job_after = None;
        if !lost.is_empty() {
            let name = self.name_of(bot);
            let mut noted: std::collections::HashSet<String> = std::collections::HashSet::new();
            for (id, conversation) in &lost {
                // wake-core: the next tick says it (`clean_lost_wakes`).
                if conversation.starts_with(store::WAKE_PREFIX) || conversation.starts_with(store::WF_PREFIX) {
                    continue;
                }
                if store::app_space_of(conversation).is_some() {
                    if let Some(port) = self.port_for(id) { // handoff: the port by delivery id (its `ended` only touches files)
                        port.ended(bot, id);
                    }
                }
                // What it had already written is kept, marked as cut short, so Stop does not throw the text away.
                let mut kept_text = false;
                // Taken, not copied: two lost messages in one chat must not each keep the same half answer. A tiny one (under 40
                // characters or fewer than two words: "#", "Vol") is no answer: it is dropped and only a short "Stopped." shows.
                let half = partial.remove(conversation).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
                let tiny = half.as_ref().is_some_and(|t| t.chars().count() < 40 || t.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count() < 2);
                if let Some(text) = half.as_ref().filter(|_| !tiny) {
                    let kept = Message::new(now, FromKind::Bot, Some(&name), MsgKind::Text, &format!("{text}

(Stopped before it finished.)"));
                    let kept = Message { mid: true, ..kept };
                    match self.save(bot, conversation, kept) {
                        Ok(_) => kept_text = true,
                        Err(e) => tracing::debug!(%e, "could not save a stopped reply"),
                    }
                }
                // One note per chat, however many of its messages were lost with the brain. "Before it answered" would contradict
                // a half answer that was just kept.
                if !kept_text && !switching && noted.insert(conversation.clone()) {
                    let line = if person_stopped && *conversation == store::app_conversation(bot) {
                        "You stopped this.".to_string()
                    } else if tiny {
                        "Stopped.".to_string()
                    } else {
                        format!("{name} stopped before it answered.")
                    };
                    self.conversation_note(bot, conversation, now, &line);
                }
            }
        }
        let actions = if rt.keeper.is_alive() { rt.keeper.exited(now, asked) } else { Vec::new() };
        // A change of brain: what the old one never read does not wait for the next message.
        if !person_stopped && !rt.queued.is_empty() && reason == "brain_changed" {
            rt.keeper.want_run(now);
        }
        // A stop that was asked for may still want a start (a new message came while it was leaving).
        let more = if asked { rt.keeper.step(now) } else { Vec::new() };
        let all: Vec<Action> = actions.into_iter().chain(more).collect();
        self.run_actions(g, bot, all);
        self.host.changed(bot);
    }

    /// The supervisor. Called every half second by the live thread; the tests call it by hand.
    pub fn tick(&self) {
        self.watch_helpers();
        let now = self.host.now_ms();
        let day = self.host.local_day(now);
        let bots: Vec<String> = self.inner.lock().bots.keys().cloned().collect();
        for bot in bots {
            let mut g = self.inner.lock();
            // A new day: yesterday's holds are not for today's limit.
            if let Some(rt) = g.bots.get_mut(&bot) {
                if rt.reserved_day.is_empty() {
                    rt.reserved_day = day.clone();
                } else if rt.reserved_day != day {
                    rt.reserved.clear();
                    rt.reserved_day = day.clone();
                }
            }
            self.leave_if_stale(&mut g, &bot);
            let exited = g.bots.get_mut(&bot).and_then(|rt| rt.session.as_mut()).and_then(|s| s.child.try_wait().map(|code| (code, s.shutdown_at.is_some())));
            if let Some((code, asked)) = exited {
                if !asked {
                    if let Some(rt) = g.bots.get_mut(&bot) {
                        rt.log.lock().push(&format!("the brain exited with code {code}"), &[]);
                        rt.stop_reason = Some(format!("crashed({code})"));
                    }
                }
                self.end_session(&mut g, &bot, asked);
            }
            // A brain that was asked to leave is killed after the grace.
            let overdue = g.bots.get(&bot).and_then(|rt| rt.session.as_ref()).is_some_and(|s| s.shutdown_at.is_some_and(|at| now - at >= SHUTDOWN_GRACE_MS));
            if overdue {
                if let Some(session) = g.bots.get_mut(&bot).and_then(|rt| rt.session.as_mut()) {
                    session.child.kill_tree();
                }
                self.end_session(&mut g, &bot, true);
            }
            let actions = g.bots.get_mut(&bot).map(|rt| rt.keeper.step(now)).unwrap_or_default();
            self.run_actions(&mut g, &bot, actions);
            // A new day lifts the daily pause.
            if let Some(rt) = g.bots.get_mut(&bot) {
                if rt.paused_for_limit.as_deref().is_some_and(|d| d != day) {
                    rt.paused_for_limit = None;
                    if let Some(session) = rt.session.as_mut() {
                        session.inbox.push(protocol::resume_item());
                        self.cv.notify_all();
                    }
                }
            }
        }
        self.job_tick(now);
        self.wake_tick(now); // wake-core
        self.today_tick(now);
    }

    /// A raised limit lifts the pause at once.
    fn recheck_limits(&self) {
        let Ok(settings) = store::load_settings(&self.root) else { return };
        let day = self.host.local_day(self.host.now_ms());
        let mut g = self.inner.lock();
        let bots: Vec<String> = g.bots.keys().cloned().collect();
        for bot in bots {
            let used = cost::day_of(&self.root, &day, &bot).map(|d| d.cost_nano()).unwrap_or(0);
            // A raised limit can be passed again: the warning and the pause note come once more.
            if let Err(e) = cost::rearm_limit_notes(&self.root, &day, &bot, settings.daily_limit()) {
                tracing::debug!(%bot, %e, "could not re-arm the limit notes");
            }
            if let Some(rt) = g.bots.get_mut(&bot) {
                if rt.paused_for_limit.is_some() && cost::budget_with(used, settings.daily_limit()) != Budget::Over {
                    rt.paused_for_limit = None;
                    if let Some(session) = rt.session.as_mut() {
                        session.inbox.push(protocol::resume_item());
                        self.cv.notify_all();
                    }
                }
            }
        }
    }

    // ---- the brain's side ----------------------------------------------------------------------

    /// `GET /potato/brain/inbox`: items from position `at`, waiting up to `wait_ms` when there are none.
    pub fn inbox_poll(&self, bot: &str, at: u64, wait_ms: u64) -> Value {
        let wait = Duration::from_millis(wait_ms.min(protocol::MAX_WAIT_MS));
        let deadline = std::time::Instant::now() + wait;
        let mut g = self.inner.lock();
        loop {
            let Some(session) = g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()) else {
                return serde_json::json!({ "v": 1, (wire_names::POLL_POSITION): at, "items": [] });
            };
            let (items, next) = session.inbox.since(at);
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if !items.is_empty() || left.is_zero() {
                return serde_json::json!({ "v": 1, (wire_names::POLL_POSITION): next, "items": items });
            }
            self.cv.wait_for(&mut g, left);
        }
    }

    /// `POST /potato/brain/events`.
    pub fn ingest(&self, bot: &str, events: Vec<Event>) {
        let now = self.host.now_ms();
        let mut changed = false;
        for event in events {
            changed |= self.on_event(bot, event, now);
        }
        if changed {
            self.host.changed(bot);
        }
    }

    /// A bot may post into its own DM, and into a group only when it is a member of that group. Any other
    /// conversation, or a group the bot is not in, is refused.
    fn own_conversation(&self, bot: &str, conversation: &str) -> bool {
        // A space channel: only while this bot owes the Space an answer for it.
        if store::app_space_of(conversation).is_some() {
            return self.own_space_turn(bot, conversation);
        }
        // wake-core: only this bot's own, and only while a wake runs.
        if conversation.starts_with(store::WAKE_PREFIX) {
            return self.own_wake(bot, conversation) || conversation.starts_with(&format!("{}{bot}:", store::WAKE_PREFIX));
        }
        // A workflow step's chat of this bot: a stale one is let in only to be refused with an answer (`workflow_chat_tool`).
        if conversation.starts_with(store::WF_PREFIX) {
            return conversation.starts_with(&format!("{}{bot}:", store::WF_PREFIX));
        }
        if let Some(room) = store::app_room_of(conversation) {
            return rooms::store::load_rooms(&self.root).map(|rooms| rooms.iter().any(|r| r.id == room && r.bot_ids.iter().any(|b| b == bot))).unwrap_or(false);
        }
        store::app_bot_of(conversation) == Some(bot)
    }

    fn on_event(&self, bot: &str, event: Event, now: i64) -> bool {
        // Only a bot that is known and running may post.
        if self.require_bot(bot).is_err() {
            return false;
        }
        // wake-core: what a wake conversation says is handled in one place.
        if let Some(changed) = self.on_wake_event(bot, &event, now) {
            return changed;
        }
        match event {
            Event::Hello { protocol: version, provider, .. } => {
                let mut g = self.inner.lock();
                let Some(rt) = g.bots.get_mut(bot) else { return false };
                if version == protocol::V {
                    rt.keeper.hello(now);
                    rt.provider = Some(provider);
                }
                true
            }
            Event::Typing { conversation_id, on } => {
                if !self.own_conversation(bot, &conversation_id) {
                    return false;
                }
                let mut g = self.inner.lock();
                let Some(rt) = g.bots.get_mut(bot) else { return false };
                rt.keeper.touch(now);
                if on {
                    rt.work.insert(conversation_id.clone(), super::work::WorkRun::new(now));
                    rt.typing.insert(conversation_id, now);
                } else {
                    // The list stays, folded, after the turn (a failed one keeps its X) until the next turn starts.
                    if let Some(w) = rt.work.get_mut(&conversation_id).filter(|w| !w.failed) {
                        w.finish(now);
                    }
                    rt.typing.remove(&conversation_id);
                    rt.partial.remove(&conversation_id);
                }
                true
            }
            Event::Partial { conversation_id, text } => {
                // Only a private chat streams: a group line or a Space answer is shown when it is whole.
                if store::app_bot_of(&conversation_id) != Some(bot) || !self.own_conversation(bot, &conversation_id) {
                    return false;
                }
                let mut g = self.inner.lock();
                let Some(rt) = g.bots.get_mut(bot) else { return false };
                // A late piece of a turn that has ended is not shown.
                if !rt.typing.contains_key(&conversation_id) {
                    return false;
                }
                rt.keeper.touch(now);
                if text.is_empty() {
                    rt.partial.remove(&conversation_id).is_some()
                } else {
                    rt.partial.insert(conversation_id, text);
                    true
                }
            }
            Event::Progress { conversation_id, id, tool, phase, ok, log, info } => {
                if !self.own_conversation(bot, &conversation_id) {
                    return false;
                }
                if matches!(phase, protocol::ProgressPhase::Start) && conversation_id == store::app_conversation(bot) {
                    // A line still waiting behind an earlier one did not run this step.
                    let behind = |id: &str| {
                        self.inner.lock().bots.get(bot).and_then(|rt| rt.session.as_ref()).is_some_and(|s| {
                            s.send_index.get(id).filter(|_| s.in_flight.contains_key(id)).is_some_and(|at| s.in_flight.iter().any(|(k, c)| *c == conversation_id && s.send_index.get(k).is_some_and(|other| other < at)))
                        })
                    };
                    self.change_last_turn(bot, |t| {
                        if !behind(&t.id) {
                            t.steps += 1;
                        }
                    });
                }
                let mut g = self.inner.lock();
                let Some(rt) = g.bots.get_mut(bot) else { return false };
                rt.keeper.touch(now);
                rt.typing.insert(conversation_id.clone(), now);
                // The round was a tool call: the text it wrote first is not the reply.
                rt.partial.remove(&conversation_id);
                rt.work.entry(conversation_id).or_insert_with(|| super::work::WorkRun::new(now)).apply_with(&id, &tool, phase, ok, log.as_deref(), &info, now);
                true
            }
            Event::Reply { conversation_id, in_reply_to, segments, kaomoji, note, status, .. } => {
                if !self.own_conversation(bot, &conversation_id) {
                    return false;
                }
                // A Space: the answer goes back to the Space only. Nothing is saved, pushed or put in a thread.
                if store::app_space_of(&conversation_id).is_some() {
                    return self.on_space_reply(bot, &conversation_id, &in_reply_to, segments, kaomoji, note, now);
                }
                // The brain saying it is retrying is not an answer: a note, so "Try again" still finds the owner's line.
                if note && status {
                    if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
                        rt.keeper.touch(now);
                    }
                    let message = Message::new(now, FromKind::Note, None, MsgKind::Note, &segments.join(" "));
                    if let Err(e) = self.save(bot, &conversation_id, Message { mid: true, ..message }) {
                        tracing::debug!(%e, "could not save a Potato Bot note");
                    }
                    return true;
                }
                // A group: the reply is a room line, passed on to the other bots (not a DM message).
                if let Some(room) = store::app_room_of(&conversation_id) {
                    return self.on_room_reply(bot, room, &in_reply_to, segments, kaomoji, note, now);
                }
                // A note (message_user) is still part of a running turn: the screen, the in-flight turn and the
                // pending routine stay as they are, and the final reply still ends them. The owner still gets it.
                if !note && !in_reply_to.is_empty() {
                    let key = format!("{in_reply_to}
{}
{}", segments.join("
"), kaomoji.as_deref().unwrap_or(""));
                    let mut g = self.inner.lock();
                    if let Some(rt) = g.bots.get_mut(bot) {
                        rt.recent_replies.retain(|(_, at)| now - at < 30_000);
                        if rt.recent_replies.iter().any(|(k, _)| *k == key) {
                            return false;
                        }
                        rt.recent_replies.push((key, now));
                    }
                }
                let name = self.name_of(bot);
                let mut routine_run: Option<String> = None;
                // A reply is `clean` only when it answers the owner's own message turn that read no outside text. Decided under
                // the same lock that takes the turn out of `in_flight`, so nothing can change between the two.
                let mut clean = false;
                // An agent on this PC may have read a web page or a file, and no tool call of ours marks it: its words are never `clean`.
                // Settings that cannot be read count the same.
                let by_pc = bot_settings::load(&self.root, bot).is_err() || self.pc_agent(bot).is_some();
                let mood = if note {
                    let mut g = self.inner.lock();
                    let Some(rt) = g.bots.get_mut(bot) else { return false };
                    rt.keeper.touch(now);
                    rt.mood.as_ref().map(|m| m.mood.clone())
                } else {
                    // The turn is over: the bot lets go of the screen (the person's hold is not touched).
                    self.calls.end_run(self.port.lock().as_ref(), bot, &conversation_id);
                    let mut g = self.inner.lock();
                    let Some(rt) = g.bots.get_mut(bot) else { return false };
                    rt.keeper.touch(now);
                    rt.last_error = None;
                    let was_open = rt.session.as_ref().is_some_and(|s| s.in_flight.contains_key(&in_reply_to));
                    rt.helper_relays.remove(&in_reply_to);
                    let owner_send = rt.clean_sends.remove(&in_reply_to);
                    if owner_send {
                        rt.job_left = None;
                        rt.turn_lines.clear();
                        rt.turn_asked.clear();
                    }
                    clean = !by_pc && !rt.pc_session && was_open && owner_send && !rt.turn_tainted.contains(&conversation_id) && !rt.wake_taint && !rt.read_back;
                    if let Some(session) = rt.session.as_mut() {
                        session.in_flight.remove(&in_reply_to);
                    }
                    // The final answer ends the turn. "typing off" comes in its own step, and a message sent in between must
                    // find the brain idle: a run made with other tools than the settings now give is replaced first.
                    if !note && !rt.session.as_ref().is_some_and(|s| s.in_flight.values().any(|c| *c == conversation_id)) {
                        rt.typing.remove(&conversation_id);
                    }
                    rt.queued_ids.remove(&in_reply_to);
                    rt.partial.remove(&conversation_id);
                    routine_run = super::routines::clear_pending(&self.root, &in_reply_to);
                    rt.mood.as_ref().map(|m| m.mood.clone())
                };
                if !note {
                    self.change_last_turn(bot, |t| {
                        if t.covers(&in_reply_to) {
                            (t.done, t.cut) = (true, false);
                        }
                    });
                    jobs::unqueue(&self.root, bot, &in_reply_to);
                    // A workflow step's reply is the app's own: silent. The runner goes on.
                    if self.workflow_turn_ended(bot, &in_reply_to) {
                        return true;
                    }
                }
                let said = crate::companion::view::scrub(&segments.join(" "), None);
                // `clean` (decided above): only the owner's own message turn, with no outside text, makes a reply the bot's own word (`history.rs`).
                let last = segments.len().saturating_sub(1);
                let mut last_id = None;
                for (i, mut segment) in segments.into_iter().enumerate() {
                    if i == last {
                        // No face after the "cut" line: the page finds it at the very end to translate it.
                        if let Some(face) = kaomoji.as_deref().filter(|k| !k.trim().is_empty() && !segment.ends_with(super::acp_brain::CUT_MARK.trim())) {
                            segment.push(' ');
                            segment.push_str(face.trim());
                        }
                    }
                    // `status` with no `note`: the app's own words where an answer would be
                    let mut message = if status && !note {
                        Message::new(now, FromKind::Note, None, MsgKind::Note, &segment)
                    } else {
                        Message::new(now, FromKind::Bot, Some(&name), MsgKind::Text, &segment)
                    };
                    message.clean = clean && !status;
                    message.mid = note;
                    if i == last {
                        message.mood = mood.clone();
                    }
                    match self.save(bot, &conversation_id, message) {
                        Ok(saved) if i == last => last_id = Some(saved.id),
                        Ok(_) => {}
                        Err(e) => tracing::debug!(%e, "could not save a reply"),
                    }
                }
                if routine_run.is_some() {
                    // The routine's history line links to the reply in the thread.
                    super::routines::record_reply(&self.root, &in_reply_to, last_id.as_deref());
                }
                // the app's notice ends the turn and nothing else: no push in the helper's name, no answer for a peer
                if status && !note {
                    self.job_turn_ended(bot, Some(&in_reply_to), true, now);
                    if let Some(routine) = routine_run.as_deref() {
                        self.host.routine_ended(bot, &name, routine, false, super::notify::pushes_replies(&self.root, bot));
                    }
                    return true;
                }
                if !note {
                    if let Some(rt) = self.inner.lock().bots.get_mut(bot) {
                        rt.last_reply_id = last_id;
                    }
                }
                if !note {
                    self.job_turn_ended(bot, Some(&in_reply_to), false, now);
                }
                if !note {
                    self.relay_peer_reply(bot, &in_reply_to, &said, now);
                }
                let on = super::notify::pushes_replies(&self.root, bot);
                match routine_run.as_deref() {
                    // One notification for a routine run: it names the routine and carries no reply text.
                    Some(routine) => self.host.routine_ended(bot, &name, routine, true, on),
                    None => self.host.reply_pushed(bot, &name, &said, on),
                }
                true
            }
            Event::Pass { conversation_id, in_reply_to, reason } => {
                // Only a group or a Space has a pass: the bot read a line and chose not to answer.
                if !self.own_conversation(bot, &conversation_id) || (store::app_room_of(&conversation_id).is_none() && store::app_space_of(&conversation_id).is_none()) {
                    return false;
                }
                if store::app_space_of(&conversation_id).is_some() {
                    return self.on_space_pass(bot, &conversation_id, &in_reply_to, now);
                }
                if reason == "failed" {
                    if let Some(w) = self.inner.lock().bots.get_mut(bot).and_then(|rt| rt.work.get_mut(&conversation_id)) {
                        w.fail(now);
                    }
                }
                self.on_room_pass(bot, &conversation_id, &in_reply_to, now)
            }
            Event::Mood { mood, intensity, energy, hunger } => {
                let mut g = self.inner.lock();
                let Some(rt) = g.bots.get_mut(bot) else { return false };
                rt.keeper.touch(now);
                rt.mood = Some(MoodNow { mood, intensity, energy, hunger });
                true
            }
            Event::Usage { model, prompt_tokens, completion_tokens, cache_hit_tokens, cache_miss_tokens, timing } => {
                self.on_usage(bot, now, &model, cost::Tokens { prompt: prompt_tokens, completion: completion_tokens, cache_hit: cache_hit_tokens, cache_miss: cache_miss_tokens }, &timing);
                // The turn that just ended is paid for: now the job can decide whether to go on.
                self.job_after_turn(bot, now);
                true
            }
            Event::Picked { conversation_id, ids } => {
                if !self.own_conversation(bot, &conversation_id) {
                    return false;
                }
                let turn: Vec<String>;
                let open: Option<String>;
                {
                    let mut g = self.inner.lock();
                    let Some(rt) = g.bots.get_mut(bot) else { return false };
                    rt.keeper.touch(now);
                    // The turn they join: its first line (the oldest still in flight) and what joined before.
                    let first = rt.session.as_ref().and_then(|s| s.in_flight.iter().filter(|(k, c)| **c == conversation_id && !ids.contains(k)).map(|(k, _)| k).min_by_key(|k| s.send_index.get(*k)).cloned());
                    open = first.clone();
                    turn = first.into_iter().chain(rt.turn_asked.iter().cloned()).chain(rt.turn_lines.iter().cloned()).chain(ids.iter().cloned()).collect();
                    rt.turn_lines.extend(ids.iter().cloned());
                    for id in &ids {
                        rt.queued_ids.remove(id);
                        // The message went into a turn that is already running (or starts one): that turn pays for it,
                        // so the hold for this send goes back.
                        rt.reserved.retain(|r| &r.id != id);
                        if let Some(session) = rt.session.as_mut() {
                            session.in_flight.remove(id);
                        }
                    }
                }
                let careful = open.is_some_and(|id| self.asked_of(bot, &id).is_none_or(|words| words.starts_with(CONTINUE_HEAD)));
                self.change_last_turn(bot, |t| {
                    if ids.contains(&t.id) {
                        t.unknown |= careful;
                        t.with = turn.iter().filter(|id| **id != t.id).cloned().collect();
                        t.steps = t.steps.max(t.before);
                    }
                });
                for id in &ids {
                    jobs::unqueue(&self.root, bot, id);
                }
                self.host.changed(bot);
                true
            }
            Event::HelperRequest { request_id, conversation_id, task, project } => self.on_helper_request(bot, now, request_id, conversation_id, task, project),
            Event::SandboxCall { call_id, conversation_id, tool, args, image } => self.on_sandbox_call(bot, now, call_id, conversation_id, tool, args, image),
            Event::Error { code, conversation_id, in_reply_to, steps } => {
                let asked = in_reply_to.as_deref().and_then(|id| self.asked_of(bot, id));
                if code == ErrorCode::ProviderAuth {
                    self.forget_rejected_key(bot);
                }
                // A Space turn that failed: ended quietly, no note anywhere, no job (`space_flow.rs`).
                if let Some(c) = conversation_id.as_deref().filter(|c| store::app_space_of(c).is_some()) {
                    if !self.own_conversation(bot, c) {
                        return false;
                    }
                    return self.on_space_error(bot, code, c, in_reply_to.as_deref(), steps, now);
                }
                // A turn that already did work is not started again on another brain: the files are on the computer.
                if !job_stopped(code, steps) && self.fall_back(bot, now, code, in_reply_to.as_deref(), steps) {
                    // Step 0 is the person's own choice: they switched brains mid-turn, so no backup is involved.
                    if self.inner.lock().bots.get(bot).is_some_and(|rt| rt.chain_step == 0) {
                        return true;
                    }
                    let name = self.name_of(bot);
                    let line = if code == ErrorCode::ProviderLimit {
                        format!("{name}'s model is busy or out of balance. Trying your next fallback.")
                    } else {
                        format!("{name}'s model is not answering. Trying your next fallback.")
                    };
                    let conversation = conversation_id.filter(|c| self.own_conversation(bot, c)).unwrap_or_else(|| store::app_conversation(bot));
                    self.conversation_note(bot, &conversation, now, &line);
                    return true;
                }
                let name = self.name_of(bot);
                let routine_run = in_reply_to.as_deref().and_then(|id| super::routines::clear_pending(&self.root, id));
                // Paused for the daily limit: the message is refused with the same note the pause gave.
                let paused = self.inner.lock().bots.get(bot).is_some_and(|rt| rt.paused_for_limit.is_some());
                let pc = self.pc_agent(bot);
                let plan = self.inner.lock().bots.get(bot).and_then(|rt| rt.plan_code(code));
                let line = match code {
                    ErrorCode::ProviderAuth if pc.is_some() => format!("{name} needs you to sign in. Open {} on this computer, sign in, then send again.", pc.map_or("", |a| a.label)),
                    ErrorCode::ProviderLimit if pc.is_some() => format!("Your {} plan is busy or used up. Try again later.", pc.map_or("", |a| a.label)),
                    ErrorCode::ProviderLimit if paused => {
                        let limit = store::load_settings(&self.root).map(|s| cost::dollars(s.daily_limit_cents)).unwrap_or_default();
                        format!("{name} has used today's limit ({limit}). Raise it in Settings or wait until tomorrow.")
                    }
                    ErrorCode::ProviderAuth if plan.is_some() => anthropic_cli::SIGNED_OUT_NOTE.to_string(),
                    ErrorCode::ProviderLimit if plan.is_some() => anthropic_cli::LIMIT_NOTE.to_string(),
                    ErrorCode::ProviderAuth => format!("{name} could not use the model key. Check it in Settings."),
                    // A job goes on by itself after a failed turn: it must not tell the person to say continue.
                    _ if job_stopped(code, steps) && jobs::load(&self.root, bot).is_some_and(|j| j.is_running()) => {
                        format!("{name} hit an error in the middle of the job. The job goes on by itself.")
                    }
                    _ if job_stopped(code, steps) => stopped_job_note(&name, steps),
                    ErrorCode::ProviderLimit => "The model is out of balance or too busy. Try again later.".to_string(),
                    ErrorCode::ProviderDown => "The model is not answering right now. Try again in a minute.".to_string(),
                    ErrorCode::Network => format!("{name} could not reach the internet."),
                    ErrorCode::PersonaTooBig => format!("{name}'s persona text is too long."),
                    ErrorCode::SurfaceAuth | ErrorCode::Internal => format!("Something went wrong while {name} was thinking."),
                };
                // Sent as a careful "continue": some of it may have run, however this attempt ended. The sent text is gone: the
                // same, as nothing says it was not one.
                let maybe_ran = asked.as_deref().is_none_or(|words| words.starts_with(CONTINUE_HEAD));
                // The lines of the failed turn, kept before they are forgotten below.
                let mut chain: Vec<String> = Vec::new();
                {
                    let mut g = self.inner.lock();
                    let Some(rt) = g.bots.get_mut(bot) else { return false };
                    rt.keeper.touch(now);
                    rt.set_error(code, steps, asked);
                    // The turn is over: what joined it does not follow into the next one.
                    if conversation_id.as_deref() == Some(store::app_conversation(bot).as_str()) {
                        chain = rt.turn_asked.drain(..).chain(rt.turn_lines.drain(..)).collect();
                    }
                    // The step the turn stopped at gets the X.
                    let own = conversation_id.clone().filter(|c| c.starts_with("app:")).unwrap_or_else(|| store::app_conversation(bot));
                    if let Some(w) = rt.work.get_mut(&own) {
                        w.fail(now);
                    }
                    rt.partial.remove(&own);
                    if let (Some(session), Some(id)) = (rt.session.as_mut(), in_reply_to.as_deref()) {
                        session.in_flight.remove(id);
                    }
                    // A failed send is never charged: its hold on the limit goes back.
                    if let Some(id) = in_reply_to.as_deref() {
                        rt.reserved.retain(|r| r.id != id);
                        rt.queued_ids.remove(id);
                    }
                }
                if let Some(id) = in_reply_to.as_deref() {
                    let shown = if job_stopped(code, steps) { JOB_STOPPED } else { plan.unwrap_or(code.as_str()) };
                    let failed = self.inner.lock().bots.get(bot).and_then(|rt| rt.ran);
                    self.change_last_turn(bot, |t| {
                        if t.covers(id) {
                            t.code = Some(shown.to_string());
                            t.brain = failed;
                            t.steps = t.steps.max(steps);
                            t.unknown |= maybe_ran;
                        }
                    });
                    jobs::unqueue(&self.root, bot, id);
                    if self.workflow_turn_ended(bot, id) {
                        return true;
                    }
                }
                if let (Some(routine), Some(id)) = (routine_run.as_deref(), in_reply_to.as_deref()) {
                    super::routines::record_failure(&self.root, id, &line);
                    self.host.routine_ended(bot, &name, routine, false, super::notify::pushes_replies(&self.root, bot));
                }
                let conversation = conversation_id.filter(|c| self.own_conversation(bot, c)).unwrap_or_else(|| store::app_conversation(bot));
                // A line that failed while a newer one waited: its note says which, and that line's Try again takes it along.
                let dm = store::app_conversation(bot);
                let mut missed = None;
                if let Some(id) = in_reply_to.as_deref().filter(|_| steps == 0 && conversation == dm) {
                    self.change_last_turn(bot, |t| {
                        if t.done {
                            return;
                        }
                        for line in chain.iter().map(String::as_str).chain([id]) {
                            if !t.asks(line) {
                                t.missed.push(line.to_string());
                                t.unknown |= maybe_ran;
                                if line == id {
                                    missed = Some(id.to_string());
                                }
                            }
                        }
                    });
                }
                match missed {
                    Some(id) => {
                        let mut note = Message::new(now, FromKind::Note, None, MsgKind::Note, &line);
                        note.request_id = Some(id);
                        let _ = self.save(bot, &dm, note);
                    }
                    None => self.conversation_note(bot, &conversation, now, &line),
                }
                // A failed turn of a job is a turn without progress, not the end of the job.
                if store::app_room_of(&conversation).is_none() {
                    self.job_turn_ended(bot, in_reply_to.as_deref(), true, now);
                    self.job_after_turn(bot, now);
                }
                true
            }
            Event::Unknown(_) => false,
        }
    }

    fn on_usage(&self, bot: &str, now: i64, model: &str, tokens: cost::Tokens, timing: &protocol::ReplyTiming) {
        let Ok(settings) = store::load_settings(&self.root) else { return };
        let day = self.host.local_day(now);
        let surface = self.inner.lock().bots.get(bot).map(|rt| rt.last_surface.clone()).unwrap_or_else(|| "app".into());
        // The person's own plan pays for these turns: they are not counted toward the daily limit or a job's cap. The estimate is still shown.
        let ran = self.inner.lock().bots.get(bot).and_then(|rt| rt.ran);
        let on_plan = ran.unwrap_or_else(|| self.brain_of(bot)) == BrainKind::AnthropicPlan;
        let charged = if on_plan {
            cost::Charged { cost_nano: cost::price_tokens(model, tokens), used_nano: 0, budget: Budget::Under, warn_now: false, limit_now: false }
        } else {
            match cost::charge_with(&self.root, &day, bot, &surface, model, tokens, settings.daily_limit()) {
                Ok(charged) => charged,
                Err(e) => {
                    tracing::warn!(%bot, error = %e, "could not save usage");
                    return;
                }
            }
        };
        let shown_model = if on_plan { format!("{model} {}", anthropic_cli::PLAN_NOTE) } else { model.to_string() };
        // A running job is charged what the bot spends: its own turns and the person's messages in between.
        if !on_plan {
            jobs::add_spend(&self.root, bot, charged.cost_nano);
        }
        if charged.cost_nano > 0 && jobs::load(&self.root, bot).is_some_and(|j| matches!(j.status, jobs::Status::Running | jobs::Status::Waiting)) {
            self.host.changed(bot);
        }
        // The turn's real cost replaces its send's hold (the oldest one); the average for the next estimate follows it.
        let mut restart = false;
        let reply = self.inner.lock().bots.get_mut(bot).and_then(|rt| {
            rt.reserved.pop_front();
            // A change made in this turn that the brain reads at start (instructions, persona, model): it starts again now.
            restart = rt.restart_after_turn && rt.reserved.is_empty();
            if restart {
                rt.restart_after_turn = false;
            }
            rt.recent_turn_nano.push_back(if on_plan { 0 } else { charged.cost_nano });
            while rt.recent_turn_nano.len() > RECENT_TURNS {
                rt.recent_turn_nano.pop_front();
            }
            rt.last_reply_id.take()
        });
        if restart {
            self.stop_bot(bot);
        }
        // The turn's reply (saved just before this usage) carries the turn's cost: an estimate, shown as "about".
        if let Some(id) = reply {
            if let Err(e) = reply_cost::record_with(&self.root, &id, charged.cost_nano, &reply_cost::Detail { model: shown_model, timing: timing.clone() }) {
                tracing::debug!(%e, "could not save a reply's cost");
            }
        }
        if timing.total_ms.is_some() {
            let ms = |v: Option<u64>| v.map_or_else(|| "-".to_string(), |v| v.to_string());
            tracing::info!(%bot, model, first_token_ms = ?timing.first_token_ms, total_ms = ?timing.total_ms, temperature = ?timing.temperature, backup = ?timing.backup_model, "reply timing");
            let temp = timing.temperature.map_or_else(|| "-".to_string(), |t| t.to_string());
            self.log_note(bot, &format!("reply timing: model={model} first_token_ms={} total_ms={} temperature={temp}", ms(timing.first_token_ms), ms(timing.total_ms)));
        }
        let name = self.name_of(bot);
        let limit = cost::dollars(settings.daily_limit_cents);
        if charged.limit_now {
            self.note(bot, &format!("{name} has used today's limit ({limit}). Raise it in Settings or wait until tomorrow."));
            let mut g = self.inner.lock();
            if let Some(rt) = g.bots.get_mut(bot) {
                rt.paused_for_limit = Some(day);
                if let Some(session) = rt.session.as_mut() {
                    session.inbox.push(protocol::pause_item(PauseReason::DailyLimit));
                    self.cv.notify_all();
                }
            }
        } else if charged.warn_now {
            self.note(bot, &format!("{name} has used 80% of today's limit ({limit})."));
        }
    }

    /// A provider error on a message that has a fallback brain left: the brain that failed is stopped, the message it
    /// failed on goes back to the queue, and the next brain starts for it (`fallback.rs` decides the brain). Returns
    /// true when it switched; false leaves the error to be shown as before.
    /// What the turn `id` was asked: a job's goal for its own turn, else the words handed to the brain.
    fn asked_of(&self, bot: &str, id: &str) -> Option<String> {
        let goal = jobs::load(&self.root, bot).map(|j| j.goal);
        let g = self.inner.lock();
        let rt = g.bots.get(bot)?;
        if matches!(&rt.job_turn, Some(JobTurn::Turn(turn)) if turn == id) {
            return goal;
        }
        let session = rt.session.as_ref()?;
        let at = session.send_index.get(id)?.checked_sub(session.inbox.base)?;
        session.inbox.items.get(at as usize)?.get("text")?.as_str().map(str::to_string)
    }

    fn fall_back(&self, bot: &str, now: i64, code: ErrorCode, in_reply_to: Option<&str>, steps: u64) -> bool {
        let Some(id) = in_reply_to else { return false };
        // What the owner told an agent on this PC is not handed on to a paid brain.
        if self.pc_agent(bot).is_some() {
            return false;
        }
        let Ok(settings) = store::load_settings(&self.root) else { return false };
        // The chain starts from the brain this bot runs on: its own choice when it has one, else the Settings brain.
        let settings = self.settings_for(bot, &settings);
        let chain = fallback::chain(settings.brain, &settings.fallbacks, self.has_key());
        // Steps that ran, or may have: the next brain goes on from them, it is not asked the whole thing.
        let dm = store::app_conversation(bot);
        let mark = self.last_turn(bot).filter(|t| t.covers(id));
        let ran = mark.as_ref().map_or(steps, |t| steps.max(t.steps).max(u64::from(t.unknown)));
        // Lines that joined the failed turn were taken into it: they go with its first line, or they are lost.
        let joined = self.inner.lock().bots.get(bot).map(|rt| rt.turn_lines.clone()).unwrap_or_default();
        let joined: Vec<Message> = if joined.is_empty() {
            Vec::new()
        } else {
            store::read_messages(&self.root, &dm, 200, self.home_of(bot).as_deref()).unwrap_or_default().into_iter().filter(|m| m.id != id && joined.contains(&m.id)).collect()
        };
        let mut g = self.inner.lock();
        let Some(rt) = g.bots.get_mut(bot) else { return false };
        // Paused for the daily limit: a fallback brain would answer past the cap, so the message is refused instead.
        if rt.paused_for_limit.is_some() && code == ErrorCode::ProviderLimit {
            return false;
        }
        let step = rt.chain_step.min(chain.len() - 1);
        // After a switch the next turn starts at the brain the person chose, not at its backup.
        let switched = rt.switching && matches!(code, ErrorCode::ProviderLimit | ErrorCode::ProviderDown);
        let Some(next) = switched.then_some(0).or_else(|| fallback::next_step(chain.len(), step, code)) else { return false };
        let Some(session) = rt.session.as_mut() else { return false };
        if session.shutdown_at.is_some() || !session.in_flight.contains_key(id) {
            return false;
        }
        // The message is needed again: it must still be in the inbox this brain was given.
        let Some(&index) = session.send_index.get(id) else { return false };
        let Some(offset) = index.checked_sub(session.inbox.base).map(|o| o as usize) else { return false };
        let Some(mut item) = session.inbox.items.get(offset).cloned() else { return false };
        if ran > 0 || !joined.is_empty() {
            // Only the private chat's lines can be told apart this way: elsewhere the error is shown instead.
            if session.in_flight.get(id) != Some(&dm) {
                return false;
            }
            let mut words = item["text"].as_str().unwrap_or_default().to_string();
            for m in &joined {
                words = format!("{words}\n\n{}", m.text);
            }
            if ran > 0 && !words.starts_with(CONTINUE_HEAD) {
                words = continue_note(Some(ran), &words);
            }
            item["text"] = Value::String(words);
        }
        session.in_flight.remove(id);
        session.send_index.remove(id);
        session.child.kill_tree();
        rt.stop_reason = Some("turn_stopped".into());
        // The hold goes and comes back once: the message waits for the next brain, so it keeps its place on the limit.
        rt.reserved.retain(|r| r.id != id);
        rt.queued.push(item);
        let estimate = rt.reserve_estimate();
        rt.reserved.push_back(Reservation { id: id.to_string(), nano: estimate });
        rt.chain_step = next;
        rt.last_error = None;
        rt.keeper.touch(now);
        // The joined lines go on inside the requeued message: they do not die with this brain.
        rt.turn_lines.clear();
        rt.turn_asked.clear();
        // Asked to leave (not a crash): the keeper still wants a run, so the next brain starts at once.
        self.end_session(&mut g, bot, true);
        true
    }

    /// Settings > Potato Bot > Usage: the last 30 days per bot and in total, read only.
    pub fn usage_report(&self) -> Result<UsageReport> {
        let settings = store::load_settings(&self.root)?;
        let today = self.host.local_day(self.host.now_ms());
        let bots: Vec<(String, String)> = store::load_bots(&self.root)?.into_iter().map(|b| (b.id.clone(), self.name_of(&b.id))).collect();
        usage::build(&self.root, &today, &bots, settings.daily_limit_cents, settings.daily_limit_off, settings.sandbox_actions_per_day).map_err(|e| err("POTATO_STORE_INVALID", e))
    }

    /// Runs a check for a wait or a watching routine (`checks.rs`). The same switches as the bot's own tools: the app and the
    /// Sandbox switch are on, a sandbox is set up, and the bot's own Computer switch (a command) or Web switch (an address) is on.
    /// A refusal ends the wait or the watch; it is never turned into a card.
    pub(super) fn run_check(&self, bot: &str, check: &super::checks::Check) -> std::result::Result<sandbox_calls::CheckRun, sandbox_calls::CallError> {
        use sandbox_calls::CallError;
        if !self.brains.enabled() {
            return Err(CallError::new("POTATO_OFF", "Potato Bot is switched off."));
        }
        if !self.sandbox_on.load(Ordering::SeqCst) {
            return Err(CallError::new("SANDBOX_OFF", "The bot's computer is switched off."));
        }
        let tools = bot_settings::load(&self.root, bot)
            .map_err(|_| CallError::new("TOOL_OFF", "The bot's settings could not be read, so the check was not run."))?
            .tools;
        let tool = if check.kind == super::checks::CheckKind::Url { "web_fetch" } else { "run_terminal" };
        if !bot_settings::sandbox_tool_on(&tools, tool) {
            return Err(CallError::new("TOOL_OFF", "The tool this check needs is switched off for this bot."));
        }
        let port = self.port.lock().clone().ok_or_else(|| CallError::new("SANDBOX_NOT_SET_UP", "The bot's computer is not set up."))?;
        self.calls.run_check(&port, bot, check)
    }

    /// A `sandbox_call`: checked and run on another thread, answered with a `sandbox_result` in the inbox. The
    /// trust of the turn is the one Puppet Master recorded when it sent the message, never anything the brain says.
    #[allow(clippy::too_many_arguments)]
    fn on_sandbox_call(&self, bot: &str, now: i64, call_id: String, conversation_id: String, tool: String, args: Value, image: bool) -> bool {
        if !self.own_conversation(bot, &conversation_id) {
            return false;
        }
        let trust = {
            let mut g = self.inner.lock();
            let Some(rt) = g.bots.get_mut(bot) else { return false };
            rt.keeper.touch(now);
            let trust = rt.turn_trust.get(&conversation_id).copied().unwrap_or(Trust::Others);
            if wake_flow::only_a_wake(rt, bot, &conversation_id) { Trust::Others } else { trust } // wake-core
        };
        let Some(me) = self.me.upgrade() else { return false };
        let ctx = sandbox_calls::Context { bot: bot.to_string(), conversation: conversation_id, trust, want_image: image };
        let spawn = self.spawner.lock().clone();
        spawn(Box::new(move || me.run_sandbox_call(ctx, call_id, tool, args)));
        false
    }

    fn run_sandbox_call(&self, ctx: sandbox_calls::Context, call_id: String, tool: String, args: Value) {
        // wake-core: THE gate. A wake conversation has an allow list of its own and never reaches anything below.
        // A step's own chat (`app:wf:..`, or `app:wake:<bot>:<token>`); a stale id that names no open step gets a refusal here and never
        // reaches the notification tools.
        if ctx.conversation.starts_with(store::WF_PREFIX) || (ctx.conversation.starts_with(store::WAKE_PREFIX) && store::app_wake_of(&ctx.conversation).is_none()) {
            let item = self.workflow_chat_tool(&ctx, &call_id, &tool, &args);
            self.push_to_brain(&ctx.bot, item);
            self.keep_awake(&ctx.bot);
            return;
        }
        if ctx.conversation.starts_with(store::WAKE_PREFIX) {
            let item = self.wake_tool_item(&ctx, &call_id, &tool, &args);
            self.push_to_brain(&ctx.bot, item);
            self.keep_awake(&ctx.bot);
            return;
        }
        // handoff: a job handed over by another AI has no tool at all (checked before any other branch).
        if let Some(item) = self.handoff_tool_refusal(&ctx, &call_id, &tool) {
            self.push_to_brain(&ctx.bot, item);
            return;
        }
        // A Space turn: a guest has no tool, an owner has the computer's tools only (`space_flow.rs`).
        if store::app_space_of(&ctx.conversation).is_some() {
            if let Some(item) = self.space_tool_refusal(&ctx, &call_id, &tool) {
                self.push_to_brain(&ctx.bot, item);
                return;
            }
        }
        // A lent app is the owner's private chat only (`lend_flow.rs`).
        if let Some(item) = self.lent_app_refusal(&ctx, &call_id, &tool, &args) {
            self.push_to_brain(&ctx.bot, item);
            return;
        }
        // A tool that brings in text from outside the chat marks the turn: it can no longer change the bot's own settings.
        if sandbox_calls::Tool::parse(&tool).is_some_and(sandbox_calls::Tool::reads_outside) {
            if let Some(rt) = self.inner.lock().bots.get_mut(&ctx.bot) {
                rt.turn_tainted.insert(ctx.conversation.clone());
            }
        }
        // wake-core: work that comes from a notification sets nothing up for later, and its cards carry its mark.
        let from_wake = self.is_wake_work(&ctx);
        let _mark = super::cards::WakeMark::set(from_wake, self.has_read_back(&ctx));
        // The to-do tools (`scratchpad_*`) are not the bot's computer: they need the owner's turn, no switch and no lab.
        let item = if from_wake && wake_flow::LASTING_TOOLS.contains(&tool.as_str()) {
            protocol::sandbox_result_err(&call_id, "TOOL_NOT_ALLOWED", wake_flow::LASTING_REFUSED, false)
        } else if open_work::is_tool(&tool) {
            if !ctx.trust.is_owner() {
                protocol::sandbox_result_err(&call_id, "TOOL_NOT_ALLOWED", "Only the owner can use the to-do list in this chat.", false)
            } else {
                let args = if from_wake || self.has_read_back(&ctx) { wake_flow::marked_todo(args) } else { args }; // wake-core
                match open_work::call(&self.root, &ctx.bot, &tool, &args) {
                    Ok(result) => protocol::sandbox_result_ok(&call_id, result),
                    Err(e) => protocol::sandbox_result_err(&call_id, e.code, &e.message, false),
                }
            }
        } else if jobs::is_tool(&tool) {
            self.job_tool_item(&ctx, &call_id, &tool, &args)
        } else if tool == super::login::TOOL {
            self.login_tool_item(&ctx, &call_id, &args)
        } else if tool == super::pay::TOOL || tool == vault_flow::IDENTITY_TOOL {
            self.vault_tool_item(&ctx, &call_id, &tool, &args)
        } else if matches!(tool.as_str(), "request_approval" | "ask_user" | mcp::CONNECTOR_TOOL) {
            self.card_tool_item(&ctx, &call_id, &tool, &args)
        } else if routines::is_tool(&tool) {
            // The schedule tools: owner only, and never from a routine's own run (a routine must not add routines).
            let from_routine = self.inner.lock().bots.get(&ctx.bot).is_some_and(|rt| rt.turn_routine.contains(&ctx.conversation));
            if !ctx.trust.is_owner() {
                protocol::sandbox_result_err(&call_id, "TOOL_NOT_ALLOWED", "Only the owner can change this bot's routines in this chat.", false)
            } else if from_routine {
                protocol::sandbox_result_err(&call_id, "TOOL_NOT_ALLOWED", "A routine cannot change routines. Only the owner can.", false)
            } else {
                match routines::call(&self.root, &ctx.bot, &tool, &args, self.host.now_ms()) {
                    Ok(result) => protocol::sandbox_result_ok(&call_id, result),
                    Err(e) => protocol::sandbox_result_err(&call_id, e.code, &e.message, false),
                }
            }
        } else if super::life::is_tool(&tool) {
            self.life_tool_item(&ctx, &call_id, &tool, &args)
        } else if super::watch::is_tool(&tool) || wake_flow::WAKE_ONLY.contains(&tool.as_str()) {
            // life-base: wake-up tools (owner: wake-core).
            self.watch_tool_item(&ctx, &call_id, &tool, &args)
        } else if super::handoff::is_tool(&tool) {
            // life-base: handoff tools (owner: handoff).
            super::handoff::tool_item(&call_id, &tool)
        } else if waits::is_tool(&tool) {
            self.wait_tool_item(&ctx, &call_id, &tool, &args)
        } else if super::workflow::is_tool(&tool) {
            self.workflow_tool_item(&ctx, &call_id, &tool, &args)
        } else if chart::is_tool(&tool) {
            // render_plot: a chart in the owner's private chat. No card at any level (it reads and sends nothing).
            if !ctx.trust.is_owner() {
                protocol::sandbox_result_err(&call_id, "TOOL_NOT_ALLOWED", "Only the owner can have this bot draw a chart.", false)
            } else {
                let profile = self.host.profile(&ctx.bot);
                let who = profile.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| ctx.bot.clone());
                let home = profile.and_then(|p| p.folder);
                match chart::call(&self.root, &ctx.bot, &ctx.conversation, &who, home.as_deref(), &args, self.host.now_ms()) {
                    Ok(result) => protocol::sandbox_result_ok(&call_id, result),
                    Err(e) => protocol::sandbox_result_err(&call_id, e.code, &e.message, false),
                }
            }
        } else if tool == "hand_off" {
            self.hand_off_item(&ctx, &call_id, &args)
        } else if tool == "message_bot" {
            self.message_bot_item(&ctx, &call_id, &args)
        } else if super::self_settings::is_tool(&tool) {
            self.self_setting_item(&ctx, &call_id, &args)
        } else if history::is_tool(&tool) {
            // The owner's chat with this bot, read only: owner turns (a routine's run may read it too, a stranger's may not).
            if !ctx.trust.is_owner() {
                protocol::sandbox_result_err(&call_id, "TOOL_NOT_ALLOWED", "Only the owner can search this bot's chats.", false)
            } else {
                match history::call(&self.root, &ctx.bot, &tool, &args) {
                    Ok((result, outside)) => {
                        // Any history read locks the turn for settings, peers, life and wake. A line that is not the owner's own or
                        // this bot's clean reply also locks workflow_save (`turn_tainted`).
                        if let Some(rt) = self.inner.lock().bots.get_mut(&ctx.bot) {
                            rt.turn_read_history.insert(ctx.conversation.clone());
                            if outside {
                                rt.turn_tainted.insert(ctx.conversation.clone());
                            }
                        }
                        protocol::sandbox_result_ok(&call_id, result)
                    }
                    Err(e) => protocol::sandbox_result_err(&call_id, e.code, &e.message, false),
                }
            }
        } else if tool == mcp::ADD_TOOL && args.get("url").is_some_and(|u| !u.is_null()) {
            // A tool server by link is only ever suggested: a card the owner confirms. It never takes a secret.
            self.mcp_link_card(&ctx, &call_id, &args)
        } else if tool == mcp::ADD_TOOL {
            // A tool server: the owner's own chat only, never a routine's run, with the computer on and its switch on.
            let from_routine = self.inner.lock().bots.get(&ctx.bot).is_some_and(|rt| rt.turn_routine.contains(&ctx.conversation));
            let tools = bot_settings::load(&self.root, &ctx.bot).unwrap_or_default().tools;
            let switched_on = self.sandbox_on.load(Ordering::SeqCst) && self.brains.enabled();
            let port = self.port.lock().clone();
            if !ctx.trust.is_owner() || from_routine {
                protocol::sandbox_result_err(&call_id, "TOOL_NOT_ALLOWED", "Only the owner can add a tool server in this chat.", false)
            } else if !switched_on {
                protocol::sandbox_result_err(&call_id, "SANDBOX_OFF", "The bot's computer is switched off. Turn on Sandbox in Settings > General > Labs.", false)
            } else if !bot_settings::sandbox_tool_on(&tools, "mcp_call_tool") {
                protocol::sandbox_result_err(&call_id, "TOOL_OFF", "This tool is off for this bot. Turn it on in its panel, under Advanced.", false)
            } else {
                match port {
                    None => protocol::sandbox_result_err(&call_id, "SANDBOX_NOT_SET_UP", "The bot's computer is not set up yet. Set it up in Settings > Potato Bot.", false),
                    Some(port) => match mcp::call_add(&self.root, &ctx.bot, &args, port.sandbox.as_ref()) {
                        Ok(result) => protocol::sandbox_result_ok(&call_id, result),
                        Err(e) => protocol::sandbox_result_err(&call_id, e.code, &e.message, false),
                    },
                }
            }
        } else if !bot_settings::sandbox_tool_on(&bot_settings::load(&self.root, &ctx.bot).unwrap_or_default().tools, &tool) {
            protocol::sandbox_result_err(&call_id, "TOOL_OFF", "This tool is off for this bot. Turn it on in its panel, under Advanced.", false)
        } else {
            let gates = Gates { bot_on: self.brains.enabled(), sandbox_on: self.sandbox_on.load(Ordering::SeqCst) };
            let port = self.port.lock().clone();
            match self.calls.execute(port.as_ref(), gates, &ctx, &tool, &args) {
                Ok(result) => {
                    self.warn_actions_nearly_used(&ctx.bot);
                    protocol::sandbox_result_ok(&call_id, result)
                }
                Err(e) => protocol::sandbox_result_err(&call_id, e.code, &e.message, e.needs_you),
            }
        };
        self.mark_read_back(&ctx, &tool, &item); // wake-core
        let item = protocol::with_outside(item, self.is_wake_work(&ctx) || self.has_read_back(&ctx));
        // A brain that left meanwhile does not get it: a new brain knows nothing of the call.
        self.push_to_brain(&ctx.bot, item);
        self.keep_awake(&ctx.bot);
    }

    fn on_helper_request(&self, bot: &str, now: i64, request_id: String, conversation_id: String, task: String, project: Option<String>) -> bool {
        if !self.own_conversation(bot, &conversation_id) {
            return false;
        }
        // A helper card is a line in a thread: a Space conversation never has one, whoever asks.
        if store::app_space_of(&conversation_id).is_some() || conversation_id.starts_with(store::WAKE_PREFIX) /* wake-core */ || conversation_id.starts_with(store::WF_PREFIX) {
            let mut g = self.inner.lock();
            if let Some(session) = g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()) {
                session.inbox.push(protocol::helper_update_item(&request_id, HelperStatus::Refused, ""));
                self.cv.notify_all();
            }
            return false;
        }
        let trust = self.inner.lock().bots.get(bot).filter(|rt| !wake_flow::only_a_wake(rt, bot, &conversation_id) /* wake-core */).and_then(|rt| rt.turn_trust.get(&conversation_id).copied()).unwrap_or(Trust::Others);
        let refuse = |status: HelperStatus, summary: &str| {
            let mut g = self.inner.lock();
            if let Some(session) = g.bots.get_mut(bot).and_then(|rt| rt.session.as_mut()) {
                session.inbox.push(protocol::helper_update_item(&request_id, status, summary));
                self.cv.notify_all();
            }
        };
        if !rules::tool_access(trust).helpers {
            refuse(HelperStatus::Refused, "");
            return false;
        }
        if !bot_settings::load(&self.root, bot).unwrap_or_default().tools.helpers {
            refuse(HelperStatus::Declined, "Helpers are off for this bot. Turn them on in its panel, under Advanced.");
            return false;
        }
        if self.open_card_ids(bot).len() >= MAX_OPEN_CARDS {
            refuse(HelperStatus::Declined, "There are already too many open helper cards.");
            return false;
        }
        let mut card = Message::new(now, FromKind::Bot, Some(&self.name_of(bot)), MsgKind::HelperCard, &task);
        card.request_id = Some(request_id);
        card.project = self.card_folder(project.as_deref().and_then(project_name));
        self.save(bot, &conversation_id, card).is_ok()
    }
}

/// A start that failed for a reason that is not the person's to fix: a crash.
fn fail<E>(_: E) -> Option<Blocked> {
    None
}

/// What a bot asked for as a folder, reduced to a name: the last part of whatever it wrote, with no
/// slash and no dots-only part. A path the model wrote is never used, only matched by name later.
fn project_name(raw: &str) -> Option<String> {
    let name = raw.split(['/', '\\']).map(str::trim).rfind(|part| !part.is_empty())?;
    if name.chars().all(|c| c == '.') {
        return None;
    }
    Some(store::clean_text(name, None).chars().take(protocol::MAX_PROJECT).collect())
}

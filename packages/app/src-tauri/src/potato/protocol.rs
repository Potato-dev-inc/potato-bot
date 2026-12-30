//! Channel protocol v1, the Puppet Master side (spec section 2). The brain is an HTTP client of the
//! bridge: it long-polls the inbox and posts events. The fixed wire format is written down in
//! `packages/potato-brain/src/channels/potato.ts`; this file reads and writes exactly that.
//!
//! - Every item and event carries `"v":1`. An unknown `type` is ignored on both sides.
//! - Reading is forgiving about what it does not know and strict about sizes: a post has at most 32
//!   events and 64 KB, a reply at most 8 segments of 2000 characters, and so on.
//! - An event that is known but malformed is dropped on its own, it never fails the whole post.
//!
//! Nothing here names an agent or a chat app. Pure: no files, no clock, no network.

use serde_json::{json, Map, Value};

pub const V: u64 = 1;
pub const MAX_EVENTS: usize = 32;
pub const MAX_POST_BYTES: usize = 64 * 1024;
pub const MAX_SEND_TEXT: usize = 4000;
pub const MAX_CONTEXT: usize = 6000;
pub const MAX_SUMMARY: usize = 1500;
pub const MAX_SEGMENTS: usize = 8;
pub const MAX_SEGMENT_CHARS: usize = 2000;
pub const MAX_TASK: usize = 600;
pub const MAX_PROJECT: usize = 120;
/// The longest `args` of a `sandbox_call` (its JSON text). Bigger is refused with an error result, never run.
pub const MAX_SANDBOX_ARGS_BYTES: usize = 24 * 1024;
/// The longest the inbox long-poll holds a request.
pub const MAX_WAIT_MS: u64 = 25_000;

/// The moods the brain may report (`MOODS` in `persona/mood.ts`).
pub const MOODS: [&str; 4] = ["sleepy", "hungry", "genki", "tsundere"];

/// Why a post was refused as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostError {
    /// More than 64 KB: HTTP 413.
    TooBig,
    /// Not JSON, not `{"v":1,"events":[...]}`, or more than 32 events: HTTP 400.
    Invalid,
}

/// The error codes a brain may report. The response body of a failed model call never leaves the brain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    ProviderAuth,
    ProviderLimit,
    ProviderDown,
    Network,
    PersonaTooBig,
    SurfaceAuth,
    Internal,
}

impl ErrorCode {
    pub fn parse(raw: &str) -> ErrorCode {
        match raw {
            "PROVIDER_AUTH" => ErrorCode::ProviderAuth,
            "PROVIDER_LIMIT" => ErrorCode::ProviderLimit,
            "PROVIDER_DOWN" => ErrorCode::ProviderDown,
            "NETWORK" => ErrorCode::Network,
            "PERSONA_TOO_BIG" => ErrorCode::PersonaTooBig,
            "SURFACE_AUTH" => ErrorCode::SurfaceAuth,
            _ => ErrorCode::Internal,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::ProviderAuth => "PROVIDER_AUTH",
            ErrorCode::ProviderLimit => "PROVIDER_LIMIT",
            ErrorCode::ProviderDown => "PROVIDER_DOWN",
            ErrorCode::Network => "NETWORK",
            ErrorCode::PersonaTooBig => "PERSONA_TOO_BIG",
            ErrorCode::SurfaceAuth => "SURFACE_AUTH",
            ErrorCode::Internal => "INTERNAL",
        }
    }
}

/// What a `progress` event says happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressPhase {
    Start,
    End,
    Retry,
}

/// What a `progress` event says about the step, beyond its tool name: a plain description, the full command, the model's
/// own reason, and (on the end) the last lines of output, the exit code and the error line. The brain scrubs all of it;
/// the app scrubs it again before it keeps or shows any.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StepInfo {
    pub detail: Option<String>,
    pub full: Option<String>,
    pub why: Option<String>,
    pub tail: Option<String>,
    pub error: Option<String>,
    pub exit: Option<i64>,
    /// A retry only: which try this is and how many there can be. An older brain sends neither.
    pub attempt: Option<u64>,
    pub attempts: Option<u64>,
}

/// How long a reply took and which model gave it. Every field is optional: an older brain sends none of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplyTiming {
    pub first_token_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub temperature: Option<f64>,
    /// Set only when the backup model answered instead of the main one.
    pub backup_model: Option<String>,
}

/// One event from the brain.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Hello { protocol: u64, version: String, provider: String, packs: Vec<String>, surfaces: Vec<String> },
    Typing { conversation_id: String, on: bool },
    Reply { conversation_id: String, in_reply_to: String, segments: Vec<String>, kaomoji: Option<String>, tone: Option<String>, note: bool, status: bool },
    Mood { mood: String, intensity: u64, energy: u64, hunger: u64 },
    Usage { model: String, prompt_tokens: u64, completion_tokens: u64, cache_hit_tokens: u64, cache_miss_tokens: u64, timing: ReplyTiming },
    HelperRequest { request_id: String, conversation_id: String, task: String, project: Option<String> },
    /// `steps`: tool calls the turn had run before it failed (0 for a turn that did no work, or an older brain).
    Error { code: ErrorCode, conversation_id: Option<String>, in_reply_to: Option<String>, steps: u64 },
    /// The brain asks for one use of the bot's computer. Answered later with a `sandbox_result` inbox item.
    /// `image` says the model can look at a picture (so the answer may carry one). `args` is checked by the
    /// dispatcher, not here: a call that does not make sense still gets an error result, so the brain never waits.
    SandboxCall { call_id: String, conversation_id: String, tool: String, args: Value, image: bool },
    /// The bot read a line in a group and chose not to answer (or its turn gave nothing). Nothing is saved; the turn is over.
    /// `reason` is a pass reason word from the brain (`own_line`, `low_score`, `no_reply`, `failed`, ...), kept as text.
    Pass { conversation_id: String, in_reply_to: String, reason: String },
    /// One tool started or ended inside a running turn (or the model call is being asked again). Never carries
    /// arguments or results: the tool's name, whether it worked, and one short safe line.
    Progress { conversation_id: String, id: String, tool: String, phase: ProgressPhase, ok: bool, log: Option<String>, info: StepInfo },
    /// The reply text so far of the turn running now (the whole text each time, "" clears it). Shown live, never saved.
    Partial { conversation_id: String, text: String },
    /// The brain started working on these sends (read into the running turn, or began a turn for them). Clears "Queued".
    Picked { conversation_id: String, ids: Vec<String> },
    /// A type this version does not know (a later surface's `inbound`, or anything newer). Ignored.
    Unknown(String),
}

fn text(value: &Value, key: &str, max: usize) -> Option<String> {
    value.get(key)?.as_str().map(|s| s.chars().take(max).collect())
}

/// A token count: a non-negative number, never more than ten million (a bigger one is a bug or a lie).
fn count(value: &Value, key: &str) -> u64 {
    const CEILING: f64 = 10_000_000.0;
    value.get(key).and_then(Value::as_f64).filter(|n| n.is_finite() && *n > 0.0).map(|n| n.min(CEILING) as u64).unwrap_or(0)
}

/// `count`, but None when the key is missing or not a number.
fn opt_count(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0).map(|n| n.min(86_400_000.0) as u64)
}

fn strings(value: &Value, key: &str, max_items: usize, max_chars: usize) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).take(max_items).map(|s| s.chars().take(max_chars).collect()).collect())
        .unwrap_or_default()
}

/// Reads one event. `None` for a malformed event of a known type (it is dropped) or a wrong `v`.
pub fn parse_event(value: &Value) -> Option<Event> {
    if value.get("v").and_then(Value::as_u64) != Some(V) {
        return None;
    }
    let kind = value.get("type")?.as_str()?;
    Some(match kind {
        "hello" => Event::Hello {
            protocol: value.get("protocol").and_then(Value::as_u64).unwrap_or(0),
            version: text(value, "version", 40).unwrap_or_default(),
            provider: text(value, "provider", 40).unwrap_or_default(),
            packs: strings(value, "packs", 8, 40),
            surfaces: strings(value, "surfaces", 8, 40),
        },
        "typing" => Event::Typing { conversation_id: text(value, "conversationId", 200)?, on: value.get("on")?.as_bool()? },
        "reply" => {
            let segments: Vec<String> = strings(value, "segments", MAX_SEGMENTS, MAX_SEGMENT_CHARS)
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .collect();
            if segments.is_empty() {
                return None;
            }
            Event::Reply {
                conversation_id: text(value, "conversationId", 200)?,
                in_reply_to: text(value, "inReplyTo", 128).unwrap_or_default(),
                segments,
                kaomoji: text(value, "kaomoji", 40),
                tone: text(value, "tone", 24),
                // A mid-turn note (message_user): the turn is still running, so it does not end it.
                note: value.get("note").and_then(Value::as_bool).unwrap_or(false),
                status: value.get("status").and_then(Value::as_bool).unwrap_or(false),
            }
        }
        "mood" => {
            let mood = text(value, "mood", 24)?;
            if !MOODS.contains(&mood.as_str()) {
                return None;
            }
            Event::Mood { mood, intensity: count(value, "intensity").min(3), energy: count(value, "energy").min(100), hunger: count(value, "hunger").min(100) }
        }
        "usage" => Event::Usage {
            model: text(value, "model", 80).unwrap_or_default(),
            prompt_tokens: count(value, "promptTokens"),
            completion_tokens: count(value, "completionTokens"),
            cache_hit_tokens: count(value, "cacheHitTokens"),
            cache_miss_tokens: count(value, "cacheMissTokens"),
            timing: ReplyTiming {
                first_token_ms: opt_count(value, "firstTokenMs"),
                total_ms: opt_count(value, "totalMs"),
                temperature: value.get("temperature").and_then(Value::as_f64).filter(|t| t.is_finite() && (0.0..=2.0).contains(t)),
                backup_model: text(value, "backupModel", 80).filter(|m| !m.trim().is_empty()),
            },
        },
        "helper_request" => {
            let task = text(value, "task", MAX_TASK)?;
            if task.trim().is_empty() {
                return None;
            }
            Event::HelperRequest {
                request_id: text(value, "requestId", 128).filter(|s| !s.is_empty())?,
                conversation_id: text(value, "conversationId", 200)?,
                task,
                project: text(value, "project", MAX_PROJECT).filter(|s| !s.trim().is_empty()),
            }
        }
        "error" => Event::Error {
            code: ErrorCode::parse(value.get("code").and_then(Value::as_str).unwrap_or("")),
            conversation_id: text(value, "conversationId", 200),
            in_reply_to: text(value, "inReplyTo", 128),
            steps: count(value, "steps"),
        },
        "sandbox_call" => Event::SandboxCall {
            call_id: text(value, "callId", 128).filter(|s| !s.is_empty())?,
            conversation_id: text(value, "conversationId", 200)?,
            tool: text(value, "tool", 40)?,
            args: value.get("args").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({})),
            image: value.get("image").and_then(Value::as_bool).unwrap_or(false),
        },
        "pass" => Event::Pass {
            conversation_id: text(value, "conversationId", 200)?,
            in_reply_to: text(value, "inReplyTo", 128).filter(|s| !s.is_empty())?,
            reason: text(value, "reason", 40).unwrap_or_default(),
        },
        "progress" => Event::Progress {
            conversation_id: text(value, "conversationId", 200)?,
            id: text(value, "id", 64).filter(|s| !s.is_empty())?,
            tool: text(value, "tool", 40).unwrap_or_default(),
            phase: match value.get("phase").and_then(Value::as_str)? {
                "start" => ProgressPhase::Start,
                "end" => ProgressPhase::End,
                "retry" => ProgressPhase::Retry,
                _ => return None,
            },
            ok: value.get("ok").and_then(Value::as_bool).unwrap_or(true),
            log: text(value, "log", 120).filter(|s| !s.trim().is_empty()),
            info: StepInfo {
                detail: text(value, "detail", 200).filter(|s| !s.trim().is_empty()),
                full: text(value, "full", 800).filter(|s| !s.trim().is_empty()),
                why: text(value, "why", 200).filter(|s| !s.trim().is_empty()),
                tail: text(value, "tail", 1200).filter(|s| !s.trim().is_empty()),
                error: text(value, "error", 240).filter(|s| !s.trim().is_empty()),
                exit: value.get("exit").and_then(Value::as_i64),
                attempt: value.get("attempt").and_then(Value::as_u64),
                attempts: value.get("attempts").and_then(Value::as_u64),
            },
        },
        "partial" => Event::Partial { conversation_id: text(value, "conversationId", 200)?, text: text(value, "text", 4000).unwrap_or_default() },
        "picked" => Event::Picked { conversation_id: text(value, "conversationId", 200)?, ids: strings(value, "ids", 32, 128) },
        other => Event::Unknown(other.chars().take(40).collect()),
    })
}

/// Reads the body of `POST /potato/brain/events`: `{"v":1,"events":[...]}`, at most 32 events and 64 KB.
pub fn parse_post(body: &[u8]) -> Result<Vec<Event>, PostError> {
    if body.len() > MAX_POST_BYTES {
        return Err(PostError::TooBig);
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| PostError::Invalid)?;
    if value.get("v").and_then(Value::as_u64) != Some(V) {
        return Err(PostError::Invalid);
    }
    let events = value.get("events").and_then(Value::as_array).ok_or(PostError::Invalid)?;
    if events.len() > MAX_EVENTS {
        return Err(PostError::Invalid);
    }
    Ok(events.iter().filter_map(parse_event).collect())
}

/// How one trust level is written on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    OwnerPc,
    OwnerRemote,
    Others,
}

impl Trust {
    pub fn as_str(self) -> &'static str {
        match self {
            Trust::OwnerPc => "owner_pc",
            Trust::OwnerRemote => "owner_remote",
            Trust::Others => "others",
        }
    }

    pub fn is_owner(self) -> bool {
        self != Trust::Others
    }
}

/// What memory a turn may touch (`tools` on a `send`). The brain treats a missing field as `no_memory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tools {
    Full,
    NoMemory,
}

impl Tools {
    pub fn as_str(self) -> &'static str {
        match self {
            Tools::Full => "full",
            Tools::NoMemory => "no_memory",
        }
    }
}

/// Why a brain pauses.
/// Some reasons are first used by later pieces (a stopped bot, a missing key); the wire words are fixed now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum PauseReason {
    DailyLimit,
    StoppedByYou,
    KeyMissing,
}

impl PauseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            PauseReason::DailyLimit => "daily_limit",
            PauseReason::StoppedByYou => "stopped_by_you",
            PauseReason::KeyMissing => "key_missing",
        }
    }
}

/// What a helper did, told to the brain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperStatus {
    Started,
    Declined,
    Finished,
    Failed,
    Stopped,
    Refused,
}

impl HelperStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            HelperStatus::Started => "started",
            HelperStatus::Declined => "declined",
            HelperStatus::Finished => "finished",
            HelperStatus::Failed => "failed",
            HelperStatus::Stopped => "stopped",
            HelperStatus::Refused => "refused",
        }
    }
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn item(kind: &str, fields: Value) -> Value {
    let mut map = Map::new();
    map.insert("v".into(), json!(V));
    map.insert("type".into(), json!(kind));
    if let Value::Object(fields) = fields {
        map.extend(fields);
    }
    Value::Object(map)
}

/// The facts of one `send`. `text` and `context` must already be redacted by the caller.
pub struct SendFacts<'a> {
    pub id: &'a str,
    pub conversation_id: &'a str,
    pub surface: &'a str,
    pub from_id: &'a str,
    pub from_name: &'a str,
    pub trust: Trust,
    pub text: &'a str,
    pub context: Option<&'a str>,
    pub tools: Tools,
}

pub fn send_item(s: &SendFacts) -> Value {
    let mut fields = json!({
        "id": s.id,
        "conversationId": s.conversation_id,
        "surface": s.surface,
        "from": { "id": s.from_id, "name": s.from_name, "trust": s.trust.as_str() },
        "text": cut(s.text, MAX_SEND_TEXT),
        "tools": s.tools.as_str(),
    });
    if let (Some(context), Value::Object(map)) = (s.context, &mut fields) {
        map.insert("context".into(), json!(cut(context, MAX_CONTEXT)));
    }
    item("send", fields)
}

/// Adds the pictures the owner attached to a `send` item (`images`: `[{mimeType, data}]`, base64). Nothing is added for
/// none, so a send without pictures is the same as before; an older brain ignores the field.
pub fn with_images(mut item: Value, images: &[super::attachment_images::ImagePart]) -> Value {
    if images.is_empty() {
        return item;
    }
    if let Value::Object(map) = &mut item {
        map.insert("images".into(), Value::Array(images.iter().take(super::attachment_images::MAX_IMAGES).map(|i| i.to_json()).collect()));
    }
    item
}

/// A new line in a group, for one bot's brain. `fields` is built by `rooms::fanout::inbox_item`.
pub fn room_item(fields: Value) -> Value {
    item("room", fields)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn persona_item(pack: &str) -> Value {
    item("persona", json!({ "pack": pack }))
}

/// `summary` must already be redacted.
pub fn helper_update_item(request_id: &str, status: HelperStatus, summary: &str) -> Value {
    item("helper_update", json!({ "requestId": request_id, "status": status.as_str(), "summary": cut(summary, MAX_SUMMARY) }))
}

/// Tells a brain what its computer can do right now. Added to a `send` item as `capabilities`; an older brain
/// ignores the field. `sandbox: true` means the Labs switches are on and the sandbox tools will be answered.
pub fn with_capabilities(mut item: Value, sandbox: bool) -> Value {
    if let Value::Object(map) = &mut item {
        map.insert("capabilities".into(), json!({ "sandbox": sandbox }));
    }
    item
}

/// Adds `capabilities.lend`: the owner's lent Windows apps may be used on this turn (Lend an App Labs flag on, the owner talking).
/// Independent of `sandbox`: the apps need no sandbox computer. Call after `with_capabilities`.
/// The key is added only when `lend` is true: a missing `lend` means off, so payloads are unchanged with Lend off.
pub fn with_lend(mut item: Value, lend: bool) -> Value {
    if !lend {
        return item;
    }
    if let Some(Value::Object(caps)) = item.get_mut("capabilities") {
        caps.insert("lend".into(), json!(true));
    }
    item
}

/// Adds `capabilities.life`: the Life notebook tools are offered on this turn (Labs on, the owner's own private chat, not a
/// routine). Only added when true, like `lend`. Call after `with_capabilities`.
pub fn with_life(mut item: Value, life: bool) -> Value {
    if !life {
        return item;
    }
    if let Some(Value::Object(caps)) = item.get_mut("capabilities") {
        caps.insert("life".into(), json!(true));
    }
    item
}

/// Adds `capabilities.watch`: wake-ups are on, for an owner's turn or a wake turn. Like `with_lend`, only added when true. wake-core
pub fn with_watch(mut item: Value, watch: bool) -> Value {
    if !watch {
        return item;
    }
    if let Some(Value::Object(caps)) = item.get_mut("capabilities") {
        caps.insert("watch".into(), json!(true));
    }
    item
}

/// Adds `capabilities.workflow`: this turn is one step of a workflow, so the brain offers `workflow_step` (and nothing that sets
/// things up). Like `with_watch`, only added when true.
pub fn with_workflow(mut item: Value, on: bool) -> Value {
    if !on {
        return item;
    }
    if let Some(Value::Object(caps)) = item.get_mut("capabilities") {
        caps.insert("workflow".into(), json!(true));
    }
    item
}

/// Adds `capabilities.orders`: the owner gave orders for the app of this wake turn, so it may say "this is what they are about". wake-core
pub fn with_orders(mut item: Value, orders: bool) -> Value {
    if let Some(Value::Object(caps)) = item.get_mut("capabilities").filter(|_| orders) {
        caps.insert("orders".into(), json!(true));
    }
    item
}

/// Adds `outside: true` to a `send` or a `sandbox_result`: the turn has read text that came from a notification, so the brain's own
/// lasting tools (its persona notes, skills, what it thinks of people) are shut for it. Only added when true.
pub fn with_outside(mut item: Value, outside: bool) -> Value {
    if outside {
        item["outside"] = json!(true);
    }
    item
}

/// The answer to a `sandbox_call`. `result` is JSON the dispatcher already cleaned.
pub fn sandbox_result_ok(call_id: &str, result: Value) -> Value {
    item("sandbox_result", json!({ "callId": call_id, "ok": true, "result": result }))
}

/// A refused or failed `sandbox_call`: a short code and one plain sentence. `needs_you` says the person has the
/// screen, so the bot should wait for it or say so.
pub fn sandbox_result_err(call_id: &str, code: &str, message: &str, needs_you: bool) -> Value {
    let mut error = json!({ "code": code, "message": cut(message, 400) });
    if needs_you {
        error["needsYou"] = json!(true);
    }
    item("sandbox_result", json!({ "callId": call_id, "ok": false, "error": error }))
}

pub fn pause_item(reason: PauseReason) -> Value {
    item("pause", json!({ "reason": reason.as_str() }))
}

/// The last turns of the owner's chat for a brain that just started: `(role, text)` pairs, role `user` or `assistant`.
pub fn history_item(conversation_id: &str, turns: &[(&str, String)]) -> Value {
    let turns: Vec<Value> = turns.iter().map(|(role, text)| json!({ "role": role, "text": cut(text, MAX_SEND_TEXT) })).collect();
    item("history", json!({ "conversationId": conversation_id, "turns": turns }))
}

pub fn resume_item() -> Value {
    item("resume", json!({}))
}

pub fn shutdown_item() -> Value {
    item("shutdown", json!({}))
}

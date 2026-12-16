//! Phone-notification wake-ups (contract in the Life contract note). The phone sends its notifications; a filter
//! without AI decides (`store.rs`); a passed event joins a 20 second group; the group starts one wake turn. This file holds
//! the wire types, the Tauri commands and the phone routes. Text from the phone is data from outside: it is checked here and
//! never logged.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::json;

use super::phone::gate::{Caller, Ctx};
use super::phone::http::{Request, Response};
use super::store::{StoreError, StoreResult};

use super::labs;

pub mod live;
pub mod store;
pub use store::*;

#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod route_tests;
#[cfg(test)]
mod store_tests;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhoneEvent {
    pub id: String,
    pub package: String,
    pub app_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub posted_at: i64,
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    pub catch_up: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct Watch {
    pub id: String,
    pub bot: String,
    pub package: String,
    pub app_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notebook: Option<String>,
    pub keywords: Vec<String>,
    /// What an older watch was set up with. It guides the look, and the bot always asks first. New watches leave it empty.
    pub job: String,
    /// The owner's standing orders, word for word. Empty: the bot only dismisses or asks. Otherwise a notification that is
    /// what the orders are about starts the work at once, with exactly this text.
    pub orders: String,
    /// A group instead of one bot (`bot` is empty then): one of its bots looks, and the group's chat gets the card or the work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    /// Filled when the list is read, never kept: the group's name. A `room` without it: the group is gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_name: Option<String>,
    /// Looks per day. `store::DEFAULT_PER_DAY`.
    pub max_per_day: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_to: Option<String>,
    pub enabled: bool,
    pub woke_today: u32,
    /// What today's looks ended in. Numbers only, never the words.
    pub dismissed_today: u32,
    pub asked_today: u32,
    pub worked_today: u32,
    /// Notifications today that a rule of the owner dropped before any card (`live.rs`). Only counted.
    #[serde(skip_serializing_if = "is_zero")]
    pub ignored_today: u32,
    /// "Stop waking me for ..." rules the owner approved. Checked before any card.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<live::Rule>,
    /// Filled when the list is read: nobody can look (the bot or the group is gone, or no bot in the group may).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub nobody: bool,
    /// Filled when the list is read: the bot has used its looks for today, all its watches together.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bot_limit: bool,
    /// Looks in a row without half an hour of calm between them (`store::ready_at`).
    #[serde(skip_serializing_if = "is_zero")]
    pub streak: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_woke_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<i64>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Default for Watch {
    fn default() -> Self {
        Watch { id: String::new(), bot: String::new(), package: String::new(), app_name: String::new(), notebook: None, keywords: Vec::new(), job: String::new(), orders: String::new(), room: None, room_name: None, max_per_day: store::DEFAULT_PER_DAY, quiet_from: None, quiet_to: None, enabled: true, woke_today: 0, dismissed_today: 0, asked_today: 0, worked_today: 0, ignored_today: 0, rules: Vec::new(), nobody: false, bot_limit: false, streak: 0, last_woke_at: None, last_seen_at: None }
    }
}

/// The local day `YYYY-MM-DD` and the minute of the day (0..1439) of an instant.
pub fn local_now(now_ms: i64) -> (String, u32) {
    use chrono::{Datelike, Timelike};
    let t = chrono::DateTime::from_timestamp_millis(now_ms).unwrap_or_default().with_timezone(&chrono::Local);
    (format!("{:04}-{:02}-{:02}", t.year(), t.month(), t.day()), t.hour() * 60 + t.minute())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn gate() -> Result<std::path::PathBuf, String> {
    if !labs::watch_on() {
        return Err(labs::off_error("watch"));
    }
    super::live::service().map(|s| s.root().to_path_buf()).ok_or_else(|| "POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.".to_string())
}

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> StoreResult<T> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(job).await.map_err(|e| format!("INTERNAL: {e}"))?.map_err(|e| e.to_string())
}

// ---- commands -------------------------------------------------------------------------------------------------------

#[tauri::command]
pub async fn potato_watch_list(bot: Option<String>) -> Result<Vec<Watch>, String> {
    let root = gate()?;
    blocking(move || store::list(&root, bot.as_deref(), &local_now(now_ms()).0)).await
}

/// An empty `id` makes a new watch; otherwise every field of that watch is replaced (an empty notebook or quiet time clears it).
#[tauri::command]
pub async fn potato_watch_save(watch: Value) -> Result<Watch, String> {
    let root = gate()?;
    // Only the fields that were changed are sent: an old list on this screen must not bring back orders the owner changed on the phone.
    let id = watch.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_string);
    blocking(move || store::save(&root, &watch, id.as_deref(), now_ms(), &local_now(now_ms()).0)).await
}

#[tauri::command]
pub async fn potato_watch_remove(id: String) -> Result<(), String> {
    let root = gate()?;
    blocking(move || store::remove(&root, &id)).await
}

// ---- brain tools (wake-core: tools a wake turn may use are decided in `service`, not here) -----------------------

/// The tool of the owner's private chat. `wake_card` is not here: it exists only in a wake turn (`service/wake_flow.rs`).
pub const TOOL_NAMES: [&str; 1] = ["watch_propose"];

/// How a to-do kept from a notification starts on the bot's own list. It was written by an AI that had read the notification.
pub fn todo_mark(app: &str) -> String {
    format!("(from a {app} notification) ")
}

pub fn has_todo_mark(text: &str) -> bool {
    text.starts_with("(from a ") && text.contains(" notification) ")
}

/// Does the answer of a tool that reads the bot's own lists hold a line that came from a notification? `life_*` lines carry it
/// in their `source`. Looked for at any depth, so it does not depend on the shape of the answer.
pub fn reads_back(tool: &str, result: &Value) -> bool {
    fn any(v: &Value) -> bool {
        match v {
            Value::String(s) => has_todo_mark(s),
            Value::Array(list) => list.iter().any(any),
            Value::Object(map) => map.iter().any(|(k, v)| (k == "source" && v.as_str().is_some_and(|s| super::life::is_outside(s))) || any(v)),
            _ => false,
        }
    }
    matches!(tool, "scratchpad_list" | "life_list" | "life_open") && any(result)
}

pub fn is_tool(name: &str) -> bool {
    labs::watch_on() && TOOL_NAMES.contains(&name)
}

// ---- phone routes: GET/POST /watches, POST/DELETE /watches/:id, POST /events (caps in phone/api.rs `need`) --------

fn fail(e: StoreError) -> Response {
    let status = if e.code.contains("NOT_FOUND") { 404 } else { 400 };
    Response::json(status, &json!({ "error": e.code.to_ascii_lowercase(), "message": e.message }))
}

fn bad_request() -> Response {
    Response::error(400, "bad_request", "That is not the JSON this server expects.")
}

/// One event of the phone. A wrong shape is skipped, but its id (when it has a usable one) is accepted so the phone stops
/// sending it.
fn read_event(v: Value, skipped: &mut Vec<String>) -> Option<PhoneEvent> {
    match serde_json::from_value::<PhoneEvent>(v.clone()) {
        Ok(e) => Some(e),
        Err(_) => {
            if let Some(id) = v.get("id").and_then(Value::as_str).filter(|i| !i.is_empty() && i.chars().count() <= store::MAX_ID) {
                skipped.push(id.to_string());
            }
            None
        }
    }
}

pub fn phone_route(ctx: &Ctx, req: &Request, seg: &[&str], who: &Caller) -> Response {
    if !labs::watch_on() {
        return Response::error(404, "not_found", "There is no such route.");
    }
    let now = ctx.env.now_ms() as i64;
    let (day, _) = local_now(now);
    let service = ctx.env.service();
    if let ("POST", ["events"]) = (req.method.as_str(), seg) {
        // Paused or off: nothing is stored, and nothing is accepted, so the phone keeps them.
        let Some(s) = service.filter(|_| !ctx.env.paused()) else { return Response::json(200, &json!({ "accepted": [] })) };
        let Some(list) = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("events").and_then(Value::as_array).cloned()) else { return bad_request() };
        if list.len() > store::MAX_EVENTS_PER_CALL {
            return Response::error(400, "bad_request", &format!("Send at most {} events at a time.", store::MAX_EVENTS_PER_CALL));
        }
        let mut accepted = Vec::new();
        let events: Vec<PhoneEvent> = list.into_iter().filter_map(|v| read_event(v, &mut accepted)).collect();
        return match store::intake(s.root(), &who.device_id, events, now, &day) {
            Ok(done) => {
                accepted.extend(done.accepted);
                if done.waiting {
                    s.watch_wake_soon();
                }
                Response::json(200, &json!({ "accepted": accepted }))
            }
            Err(e) => fail(e),
        };
    }
    let Some(s) = service else { return Response::error(503, "not_ready", "Potato Bot is not ready yet. Try again in a moment.") };
    let root = s.root();
    let body = || if req.body.is_empty() { Ok(json!({})) } else { serde_json::from_slice::<Value>(&req.body).map_err(|_| bad_request()) };
    let changed = |r: Response| {
        ctx.changes.bump();
        r
    };
    match (req.method.as_str(), seg) {
        ("GET", ["watches"]) => match (store::list(root, None, &day), store::packages(root)) {
            (Ok(watches), Ok(packages)) => Response::json(200, &json!({ "watches": watches, "packages": packages })),
            (Err(e), _) | (_, Err(e)) => fail(e),
        },
        ("POST", ["watches"]) | ("POST", ["watches", _]) => {
            let patch = match body() {
                Ok(p) => p,
                Err(r) => return r,
            };
            let id = seg.get(1).copied();
            match store::save(root, &patch, id, now, &day) {
                Ok(w) => changed(Response::json(200, &json!(w))),
                Err(e) => fail(e),
            }
        }
        ("DELETE", ["watches", id]) => match store::remove(root, id) {
            Ok(()) => changed(Response::json(200, &json!({ "ok": true }))),
            Err(e) => fail(e),
        },
        _ => Response::error(404, "not_found", "There is no such route."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_wire_is_camel_case() {
        let e: PhoneEvent = serde_json::from_str(r#"{"id":"1","package":"p","appName":"A","postedAt":5,"hidden":true,"catchUp":false}"#).unwrap();
        assert_eq!(e.app_name, "A");
        assert_eq!(serde_json::to_value(&e).unwrap()["catchUp"], false);
    }
}

//! The phone API, version 1: every route a signed-in phone may call. Plain JSON, camelCase, errors as
//! `{ "error": "code", "message": "plain sentence" }`. Documented in `docs/PHONE-API.md`.
//!
//! No page logic lives in the server: it hands out what the desktop shows (cut down to what a phone needs) and
//! passes a phone's actions to the same engine calls the desktop uses. A readable secret never passes through here:
//! `answer` can only dismiss a sign-in card, `sign_in.rs` takes a password only sealed by the Android app to this PC's key;
//! "Always allow" is not offered.

use std::time::Duration;

use serde_json::{json, Value};

use super::gate::{Caller, Ctx};
use super::http::Request;
use super::http::Response;
use crate::mobile_pairing::Cap;
use crate::potato::cards::{Card, Kind};
use crate::potato::sandbox::screen::{Audience, Mode, ScreenError, LINK_TTL_MS};
use crate::potato::rooms::store as rstore;
use crate::potato::service::{BotView, BrainState, Service};
use crate::potato::store::{self, Message, StoreError};

const MAX_TEXT: usize = 8000;

/// The ability a route needs. `None`: any signed-in phone. Unknown routes need `control` (fail closed).
pub fn need(method: &str, seg: &[&str]) -> Option<Cap> {
    match (method, seg) {
        ("GET", ["me"]) | ("DELETE", ["me"]) | ("GET", ["changes"]) => None,
        ("POST", ["push", "presence"]) | ("DELETE", ["push", "subscribe"]) | ("GET", ["push", "prefs"]) | ("POST", ["push", "prefs"]) => None,
        ("GET", ["bots"]) | ("GET", ["bots", _]) | ("GET", ["rooms", _]) | ("GET", ["push", "key"]) | ("POST", ["push", "subscribe"]) | ("POST", ["push", "native"]) | ("GET", ["push", "inbox"]) => Some(Cap::Watch),
        ("POST", ["bots", _, "read"]) | ("GET", ["bots", _, "persona"]) | ("GET", ["bots", _, "model"]) | ("GET", ["today"]) => Some(Cap::Watch),
        // Workflows: reading a list or a run needs `watch`; stopping a run (a POST) falls to `control`.
        ("GET", ["bots", _, "workflows"]) | ("GET", ["bots", _, "runs"]) | ("GET", ["bots", _, "runs", _]) => Some(Cap::Watch),
        // A picture in a chat (one the person sent, or one the bot made): the same ability as reading the chat.
        ("GET", ["bots", _, "attachment", _]) | ("GET", ["bots", _, "artifact", _]) | ("GET", ["bots", _, "file", _]) => Some(Cap::Watch),
        ("POST", ["bots", _, "send"]) | ("POST", ["bots", _, "retry"]) | ("POST", ["rooms", _, "send"]) => Some(Cap::Type),
        ("POST", ["bots", _, "live", _, _]) => Some(Cap::Answer),
        ("POST", ["bots", _, "cards", _, "answer"]) | ("POST", ["bots", _, "cards", _, "login"]) | ("POST", ["bots", _, "cards", _, "login", "start"]) => Some(Cap::Answer),
        // Spaces on the phone: read and send only (no invites, kicks, bots or leaving from a phone).
        ("GET", ["spaces"]) | ("GET", ["spaces", _, "channels", _, "messages"]) | ("POST", ["spaces", _, "channels", _, "read"]) => Some(Cap::Watch),
        ("POST", ["spaces", _, "channels", _, "send"]) => Some(Cap::Type),
        // A screen link: watching needs `watch`; the body's `control` mode needs more (`need_for`, and `type` in the route).
        ("POST", ["bots", _, "screen"]) => Some(Cap::Watch),
        // Handing the screen back and keeping a taken screen are control actions.
        ("POST", ["bots", _, "screen", "release"]) | ("POST", ["bots", _, "screen", "keep"]) => Some(Cap::Control),
        // life-base: Life notebooks (life-core) and wake-up watches (wake-core). Anything else under them needs `control`.
        ("GET", ["bots", _, "life"]) | ("GET", ["bots", _, "life", _]) | ("GET", ["watches"]) => Some(Cap::Watch),
        ("POST", ["bots", _, "life", _, "ops"]) | ("POST", ["bots", _, "life", _, "undo"]) | ("POST", ["events"]) => Some(Cap::Type),
        _ => Some(Cap::Control),
    }
}

/// The ability a request needs: `need`, raised to `control` when a screen link asks for `control` mode.
pub fn need_for(req: &Request, seg: &[&str]) -> Option<Cap> {
    let base = need(req.method.as_str(), seg);
    if let ("POST", ["bots", _, "screen"]) = (req.method.as_str(), seg) {
        let mode = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("mode").and_then(Value::as_str).map(str::to_string));
        if mode.as_deref() != Some("view") {
            // "control", and anything we cannot read as "view", is held to the stricter ability (fail closed).
            return Some(Cap::Control);
        }
    }
    base
}

pub(super) fn err(status: u16, code: &str, message: &str) -> Response {
    Response::error(status, code, message)
}

pub(super) fn store_err(e: StoreError) -> Response {
    let status = if e.code.contains("NOT_FOUND") { 404 } else { 400 };
    Response::json(status, &json!({ "error": e.code.to_ascii_lowercase(), "message": e.message }))
}

pub(super) fn body(req: &Request) -> Result<Value, Response> {
    if req.body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&req.body).map_err(|_| err(400, "bad_request", "That is not the JSON this server expects."))
}

pub(super) fn service(ctx: &Ctx) -> Result<std::sync::Arc<Service>, Response> {
    ctx.env.service().ok_or_else(|| err(503, "not_ready", "Potato Bot is not ready yet. Try again in a moment."))
}

// ---- shapes ---------------------------------------------------------------------------------------------------

fn state_of(b: &BotView) -> (&'static str, &'static str) {
    if b.open_cards > 0 {
        return ("needs_you", "Needs you");
    }
    let running = b.work.as_ref().is_some_and(|w| w.ended_ms.is_none() && !w.failed);
    if b.typing || running || matches!(b.brain_state, BrainState::Starting) {
        return ("working", "Working");
    }
    match b.brain_state {
        _ if b.last_error.as_deref() == Some(crate::potato::service::STOPPED_BY_PERSON) => ("idle", "You stopped this"),
        BrainState::Off => ("offline", "Off"),
        // Its agent's chat or terminal is on the PC; a message from here does not reach it.
        BrainState::Agents => ("idle", "Chats on the PC"),
        BrainState::NeedsKey => ("problem", "Needs a key"),
        BrainState::NeedsNode => ("problem", "Needs Node.js"),
        BrainState::MissingProgram => ("problem", "Broken install"),
        BrainState::NeedsAgent => ("problem", "Needs set up"),
        BrainState::DailyLimit => ("problem", "Daily limit reached"),
        BrainState::Stopped => ("problem", "Stopped"),
        _ if b.last_error.is_some() => ("problem", "Had an error"),
        _ => ("idle", "Ready"),
    }
}

/// Whether the bot uses the sandbox computer: Potato Bot and the Sandbox switch are on, a sandbox is set up, and the bot's
/// own Computer tool switch is on (the same conditions under which its brain is told it has a computer).
fn has_computer(s: &Service, bot: &str) -> bool {
    s.sandbox_offered() && crate::potato::bot_settings::load(s.root(), bot).map(|b| b.tools.computer).unwrap_or(false)
}

pub fn bot_json(b: &BotView, computer: bool) -> Value {
    let (state, text) = state_of(b);
    let mut v = json!({
        "id": b.id, "name": b.name, "state": state, "stateText": text,
        "lastLine": b.last_line, "lastAt": b.last_at, "unread": b.unread,
        "openCards": b.open_cards, "typing": b.typing,
    });
    if computer {
        v["computer"] = json!(true);
    }
    v
}

fn message_json(m: &Message) -> Value {
    let mut v = serde_json::to_value(m).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        for key in ["paneId", "costNano"] {
            o.remove(key);
        }
    }
    v
}

const SENT_FILE: &str = "Sent a file: ";

/// A chat row for the phone. A file the bot sent carries `file.id`; an older row (before the card existed) only says
/// "Sent a file: name", so it is matched to the newest kept file of that name. `file.gone` is true when the file is no
/// longer in the bot's artifacts, so the phone says so instead of offering a button that fails.
fn file_message_json(root: &std::path::Path, bot: &str, m: &Message) -> Value {
    let mut v = message_json(m);
    let (id, name) = match (&m.file, m.text.strip_prefix(SENT_FILE)) {
        (Some(f), _) => (Some(f.id.clone()), f.name.clone()),
        (None, Some(rest)) if m.from.kind == store::FromKind::Bot => (None, rest.lines().next().unwrap_or("").trim().to_string()),
        _ => return v,
    };
    let found = match id {
        Some(id) => crate::potato::artifacts::locate(root, bot, &id).ok().map(|(a, _)| a),
        None => crate::potato::artifacts::latest_named(root, bot, &name, m.at).filter(|a| crate::potato::artifacts::locate(root, bot, &a.id).is_ok()),
    };
    let file = match found {
        Some(a) => json!({ "id": a.id, "name": a.name, "kind": a.kind, "size": a.size }),
        None => json!({ "name": name, "gone": true }),
    };
    if let Some(o) = v.as_object_mut() {
        o.insert("file".into(), file);
    }
    v
}

fn card_json(c: &Card) -> Value {
    let mut v = serde_json::to_value(c).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        for key in ["commandHash", "conversation", "job", "classes"] {
            o.remove(key);
        }
        // The page shows the notebook's title; its id, the watch's job and the line's id stay here.
        if let Some(w) = &c.wake {
            o.insert("wake".into(), serde_json::to_value(w.view()).unwrap_or(Value::Null));
        }
    }
    v
}

fn room_json(s: &Service, r: &rstore::Room) -> Value {
    json!({
        "id": r.id, "name": r.name, "bots": r.bot_ids.iter().map(|b| s.bot_name(b)).collect::<Vec<_>>(), "botIds": r.bot_ids,
        "lastMs": r.last_ms, "unread": r.unread, "typing": s.room_typing(&r.id),
    })
}

// ---- routes ---------------------------------------------------------------------------------------------------

pub fn route(ctx: &Ctx, req: &Request, seg: &[&str], who: &Caller) -> Response {
    match (req.method.as_str(), seg) {
        ("GET", ["me"]) => me(ctx, who),
        ("DELETE", ["me"]) => {
            let revoked = ctx.pairing.lock().revoke_phone_device(&who.device_id);
            super::control::clear(&ctx.env.screen_hub(), &who.device_id);
            ctx.changes.bump();
            match revoked {
                Ok(_) => Response::json(200, &json!({ "ok": true })),
                Err(_) => err(500, "internal", "Could not sign this phone out. Try again."),
            }
        }
        ("GET", ["changes"]) => changes(ctx, req),
        (_, ["spaces", ..]) => super::spaces_routes::route(ctx, req, seg),
        // life-base: one hook each. They answer 404 while their Labs switch is off, then `not_ready` until built.
        (_, ["bots", _, "life", ..]) => crate::potato::life::phone::route(ctx, req, seg), // life-core
        (_, ["watches", ..]) | ("POST", ["events"]) => crate::potato::watch::phone_route(ctx, req, seg, who), // wake-core
        ("GET", ["bots"]) => bots(ctx),
        ("GET", ["bots", _, "persona"]) | ("POST", ["bots", _, "persona"]) | ("POST", ["bots", _, "mood", "reset"]) => super::persona_routes::route(ctx, req, seg),
        ("GET", ["bots", _, "model"]) | ("POST", ["bots", _, "model"]) => super::model_routes::route(ctx, req, seg),
        ("GET", ["today"]) => super::today_routes::route(ctx, req, seg),
        ("GET", ["bots", _, "workflows"]) | ("GET", ["bots", _, "runs"]) | ("GET", ["bots", _, "runs", _]) | ("POST", ["bots", _, "runs", _, "stop"]) => super::workflow_routes::route(ctx, req, seg),
        ("GET", ["bots", id]) => bot(ctx, req, id),
        ("GET", ["bots", id, "attachment", file]) => chat_image(ctx, id, Pic::Attachment(file)),
        ("GET", ["bots", id, "artifact", file]) => chat_image(ctx, id, Pic::Artifact(file)),
        ("GET", ["bots", id, "file", file]) => chat_file(ctx, req, id, file),
        ("POST", ["bots", id, "read"]) => read(ctx, id),
        ("POST", ["bots", id, "send"]) => send(ctx, req, id),
        ("POST", ["bots", id, "retry"]) => retry(ctx, id),
        ("POST", ["bots", id, "cards", card, "answer"]) => answer(ctx, req, id, card),
        ("POST", ["bots", id, "live", card, act]) => live_act(ctx, id, card, act),
        (_, ["bots", id, "cards", card, "login", ..]) => super::sign_in::route(ctx, req, seg, id, card, who),
        ("POST", ["bots", id, "stop"]) => stop(ctx, id),
        ("POST", ["bots", id, "screen"]) => screen_link(ctx, req, id, who),
        ("POST", ["bots", _, "screen", "release"]) => screen_release(ctx, who),
        ("POST", ["bots", _, "screen", "keep"]) => screen_keep(ctx, who),
        ("POST", ["pause-all"]) => {
            let hold = ctx.env.pause_all();
            ctx.changes.bump();
            Response::json(200, &json!({ "paused": hold.held }))
        }
        ("POST", ["resume-all"]) => match ctx.env.resume_all() {
            Ok(hold) => {
                ctx.changes.bump();
                Response::json(200, &json!({ "paused": hold.held }))
            }
            Err(e) => err(500, "internal", &e),
        },
        ("GET", ["rooms", id]) => room(ctx, id),
        ("POST", ["rooms", id, "send"]) => room_send(ctx, req, id),
        ("GET", ["push", "key"]) | ("POST", ["push", "subscribe"]) | ("DELETE", ["push", "subscribe"]) | ("POST", ["push", "presence"]) | ("GET", ["push", "prefs"]) | ("POST", ["push", "prefs"]) | ("POST", ["push", "native"]) | ("GET", ["push", "inbox"]) => super::push_routes::route(ctx, req, seg, who),
        _ => err(404, "not_found", "There is no such route."),
    }
}

fn me(ctx: &Ctx, who: &Caller) -> Response {
    let name = ctx.pairing.lock().device_name(&who.device_id).unwrap_or_default();
    let mut v = json!({
        "deviceId": who.device_id, "name": name, "pcName": ctx.env.pc_name(), "theme": ctx.env.theme(), "version": env!("CARGO_PKG_VERSION"),
        "caps": who.caps.list(), "groups": ctx.env.groups_on(), "paused": ctx.env.paused(),
        "candidates": ctx.env.candidates(),
        // The PC's yes, read live from the hub the screen routes enforce (the page only follows it).
        "canControl": ctx.env.screen_hub().phone_may_control(&who.device_id),
    });
    if ctx.env.spaces_on() {
        v["spaces"] = json!(true);
    }
    // life-base: the PC's Labs switches, so the phone page shows its Life and watch screens only when they are on.
    if crate::potato::labs::life_on() {
        v["life"] = json!(true);
    }
    if crate::potato::labs::watch_on() {
        v["watch"] = json!(true);
    }
    if crate::potato::labs::life_on() || crate::potato::labs::watch_on() {
        v["today"] = json!(true);
    }
    Response::json(200, &v)
}

fn changes(ctx: &Ctx, req: &Request) -> Response {
    let since = req.query_param("since").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let wait = req.query_param("wait_ms").and_then(|v| v.parse::<u64>().ok()).unwrap_or(20_000).min(25_000);
    let rev = ctx.changes.wait(since, Duration::from_millis(wait));
    Response::json(200, &json!({ "rev": rev }))
}

fn bots(ctx: &Ctx) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let state = match s.state() {
        Ok(state) => state,
        Err(e) => return store_err(e),
    };
    let mut rooms = Vec::new();
    if ctx.env.groups_on() {
        if let Ok(list) = rstore::load_rooms(s.root()) {
            rooms = list.iter().map(|r| room_json(&s, r)).collect();
        }
    }
    Response::json(
        200,
        &json!({
            "rev": ctx.changes.rev(), "paused": ctx.env.paused(),
            "bots": state.bots.iter().filter(|b| !b.archived).map(|b| {
                let mut v = bot_json(b, has_computer(&s, &b.id));
                // "Notify me" is not "When it replies": the phone page shows no reply notification for it either.
                if !crate::potato::notify::pushes_replies(s.root(), &b.id) {
                    v["quiet"] = json!(true);
                }
                v
            }).collect::<Vec<_>>(),
            "rooms": rooms,
        }),
    )
}

fn bot(ctx: &Ctx, req: &Request, id: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let limit = req.query_param("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(200).clamp(1, 500);
    let state = match s.state() {
        Ok(state) => state,
        Err(e) => return store_err(e),
    };
    let Some(view) = state.bots.iter().find(|b| b.id == id) else {
        return err(404, "potato_bot_not_found", "No bot has that name.");
    };
    let messages = match s.messages(id, limit) {
        Ok(m) => m,
        Err(e) => return store_err(e),
    };
    // A card in a group's chat is drawn there (`room`).
    let mut cards = s.open_cards(id).unwrap_or_default();
    cards.retain(|c| !crate::potato::cards::in_room(c));
    let job = s.job_view(id).ok().flatten();
    Response::json(
        200,
        &json!({
            "rev": ctx.changes.rev(),
            "bot": bot_json(view, has_computer(&s, id)),
            "messages": messages.iter().map(|m| file_message_json(s.root(), id, m)).collect::<Vec<_>>(),
            "cards": cards.iter().map(card_json).collect::<Vec<_>>(),
            "live": s.live_cards(id),
            "job": job.map(|j| serde_json::to_value(j).unwrap_or(Value::Null)),
            "work": view.work.as_ref().map(|w| serde_json::to_value(w).unwrap_or(Value::Null)),
            "typing": view.typing,
            "partial": view.partial,
        }),
    )
}

enum Pic<'a> {
    /// A file the person attached: `<stamp>-<n>-<name>` in the bot's attachments folder.
    Attachment(&'a str),
    /// A file the bot sent: an artifact id.
    Artifact(&'a str),
}

/// The biggest picture the phone is sent (the PC keeps attachments to 2 MB; a bot's own file can be bigger).
const MAX_PIC_BYTES: u64 = 6 * 1024 * 1024;

/// `%20` and the like back to characters (the router does not do it); `None` for a broken escape or bytes that are not UTF-8.
fn unescape(raw: &str) -> Option<String> {
    let b = raw.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(raw.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// One picture of a chat, so the phone can show it in the bubble. Only png, jpg, gif and webp, judged by the first bytes
/// (never svg or html, which could run); the name is checked to be a plain file name, so no path can be reached.
fn chat_image(ctx: &Ctx, id: &str, pic: Pic) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let gone = || err(404, "not_found", "That picture is gone.");
    let path = match pic {
        Pic::Attachment(file) => {
            let Some(file) = unescape(file) else { return gone() };
            let file = file.as_str();
            // The same characters `attachments::safe_name` keeps (letters of any language, digits, `.-_` and space): no separator, no colon.
            let plain = !file.is_empty() && file.chars().count() <= 120 && !file.starts_with('.') && !file.contains("..")
                && file.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '));
            let Ok(dir) = store::brain_dir(s.root(), id) else { return gone() };
            if !plain {
                return gone();
            }
            dir.join(crate::potato::attachments::FOLDER).join(file)
        }
        Pic::Artifact(file) => match crate::potato::artifacts::locate(s.root(), id, file) {
            Ok((a, path)) if a.kind == crate::potato::artifacts::Kind::Image => path,
            _ => return gone(),
        },
    };
    if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_PIC_BYTES) {
        return gone();
    }
    let Ok(bytes) = std::fs::read(&path) else { return gone() };
    let mime = match crate::potato::attachments::image_ext(&bytes) {
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => return gone(),
    };
    Response::bytes(200, mime, bytes)
}

/// A file the bot sent, any kind, as a download (`?dl=1`) or to play in the page. Only a kept artifact of this bot can be named
/// (`artifacts::locate` accepts a plain id and reads the path from the bot's own index), so no path can be reached.
/// Never sent as a page: html and svg are served as plain bytes the browser will not run.
fn chat_file(ctx: &Ctx, req: &Request, id: &str, file: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let gone = || err(404, "not_found", "This file is no longer on your PC.");
    let Some(file) = unescape(file) else { return gone() };
    let Ok((a, path)) = crate::potato::artifacts::locate(s.root(), id, &file) else { return gone() };
    if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= crate::potato::artifacts::MAX_SAVE_BYTES as u64) {
        return gone();
    }
    let Ok(bytes) = std::fs::read(&path) else { return gone() };
    let ext = a.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let mime = match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    };
    let safe: String = a.name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).collect();
    let mut r = Response::bytes(200, mime, bytes).with("content-security-policy", "sandbox; default-src 'none'");
    if req.query_param("dl").is_some() {
        r = r.with("content-disposition", &format!("attachment; filename=\"{}\"", if safe.is_empty() { "file" } else { &safe }));
    }
    r
}

fn read(ctx: &Ctx, id: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match s.mark_read(id) {
        Ok(()) => Response::json(200, &json!({ "ok": true })),
        Err(e) => store_err(e),
    }
}

fn send(ctx: &Ctx, req: &Request, id: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let v = match body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let text = v.get("text").and_then(Value::as_str).unwrap_or("");
    if text.chars().count() > MAX_TEXT {
        return err(400, "too_long", "That message is too long.");
    }
    let files: Vec<crate::potato::attachments::Incoming> = match v.get("files") {
        Some(f) if !f.is_null() => match serde_json::from_value(f.clone()) {
            Ok(files) => files,
            Err(_) => return err(400, "bad_request", "Those files are not in the shape the server expects."),
        },
        _ => Vec::new(),
    };
    if text.trim().is_empty() && files.is_empty() {
        return err(400, "empty", "Write something first.");
    }
    if s.needs_pc_confirm(id) {
        return err(409, "open_on_pc", OPEN_ON_PC);
    }
    let outcome = if files.is_empty() {
        s.send(id, text)
    } else {
        let root = s.root().to_path_buf();
        if !store::load_bots(&root).map(|b| b.iter().any(|b| b.id == id)).unwrap_or(false) {
            return err(404, "potato_bot_not_found", "No bot has that name.");
        }
        let stamp = ctx.env.now_ms() as i64;
        let computer = crate::potato::attachments::running_computer(&s, id);
        match crate::potato::attachments::prepare(&root, id, text, &files, stamp, computer.as_deref()) {
            Err(e) => return store_err(e),
            Ok(prepared) => {
                let sent = s.send_with_files(id, &prepared);
                if sent.is_err() {
                    crate::potato::attachments::forget(&root, id, &prepared.saved);
                }
                sent
            }
        }
    };
    match outcome {
        Ok(o) => {
            ctx.changes.bump();
            Response::json(200, &json!({ "id": o.id, "delivered": o.delivered, "state": serde_json::to_value(o.state).unwrap_or(Value::Null) }))
        }
        Err(e) => store_err(e),
    }
}

/// A bot on an agent of this PC that nobody at the PC has started.
const OPEN_ON_PC: &str = "On your PC, pick an agent for this helper once. Then you can use it from your phone.";

/// "Try again" / "Continue" in the person's own chat: `Service::retry` decides what is sent, as on the desktop.
fn retry(ctx: &Ctx, id: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if s.needs_pc_confirm(id) {
        return err(409, "open_on_pc", OPEN_ON_PC);
    }
    match s.retry(id) {
        Ok(o) => {
            ctx.changes.bump();
            Response::json(200, &json!({ "id": o.id, "delivered": o.delivered, "state": serde_json::to_value(o.state).unwrap_or(Value::Null) }))
        }
        Err(e) => store_err(e),
    }
}

/// What a phone may answer. Secrets and standing changes stay on the PC:
/// - a sign-in card can only be dismissed here (its last button, "Not now"); the Android app signs in through `sign_in.rs`;
/// - a connector card's first button opens PC settings, so it is not answerable here;
/// - "Always allow" is never offered (it is a different command and not routed).
fn answer(ctx: &Ctx, req: &Request, bot: &str, card_id: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let v = match body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let given = v.get("answer").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let Some(card) = s.open_cards(bot).unwrap_or_default().into_iter().find(|c| c.id == card_id) else {
        return err(404, "card_not_open", "That card is not waiting any more.");
    };
    if card.kind == Kind::Question {
        let index = given.parse::<usize>().ok();
        if card.login.is_some() && index != card.choices.len().checked_sub(1) {
            return err(403, "pc_only", "Sign in on your PC.");
        }
        if card.wf_save.is_some() && index == Some(0) {
            return err(403, "pc_only", "Open Potato Bot on your PC to save.");
        }
        if card.connector.is_some() && index == Some(0) {
            return err(403, "pc_only", "Connect this on your PC.");
        }
    }
    match s.answer_card_from(bot, card_id, &given, "phone") {
        Ok(o) => {
            ctx.changes.bump();
            Response::json(200, &json!({ "ok": true, "answer": o.answer }))
        }
        Err(e) => store_err(e),
    }
}

/// A button of a live card (`watch::live`). Only the fixed set is accepted; the service refuses the rest.
fn live_act(ctx: &Ctx, bot: &str, card: &str, act: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    match s.live_act(bot, card, act) {
        Ok(v) => {
            ctx.changes.bump();
            Response::json(200, &v)
        }
        Err(e) => store_err(e),
    }
}

fn stop(ctx: &Ctx, id: &str) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if let Err(e) = s.require_bot_exists(id) {
        return store_err(e);
    }
    s.stop_bot_by_person(id);
    ctx.changes.bump();
    Response::json(200, &json!({ "ok": true }))
}

fn room(ctx: &Ctx, id: &str) -> Response {
    if !ctx.env.groups_on() {
        return err(404, "groups_off", "Bot groups are off on the PC.");
    }
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !store::valid_room_id(id) {
        return err(400, "bad_request", "That is not a group.");
    }
    let Some(room) = rstore::load_rooms(s.root()).ok().and_then(|rooms| rooms.into_iter().find(|r| r.id == id)) else {
        return err(404, "not_found", "No group has that name.");
    };
    let lines = match s.room_lines(id, 200) {
        Ok(l) => l,
        Err(e) => return err(400, "room_error", &format!("{e:?}")),
    };
    // wake-core: open questions about a notification, each with the bot that asks. The line with the same id shows where.
    let place = store::app_room_conversation(id);
    let cards: Vec<Value> = room
        .bot_ids
        .iter()
        .flat_map(|b| s.open_cards(b).unwrap_or_default().into_iter().filter(|c| c.conversation == place).map(|c| json!({ "bot": b, "card": card_json(&c) })).collect::<Vec<_>>())
        .collect();
    Response::json(
        200,
        &json!({
            "rev": ctx.changes.rev(), "room": room_json(&s, &room), "lines": lines, "cards": cards,
            "work": s.room_work(id).into_iter().map(|(bot, run)| json!({ "bot": bot, "run": run })).collect::<Vec<_>>(),
            "typing": s.room_typing(id),
        }),
    )
}

fn room_send(ctx: &Ctx, req: &Request, id: &str) -> Response {
    if !ctx.env.groups_on() {
        return err(404, "groups_off", "Bot groups are off on the PC.");
    }
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !store::valid_room_id(id) {
        return err(400, "bad_request", "That is not a group.");
    }
    let v = match body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let text = v.get("text").and_then(Value::as_str).unwrap_or("");
    if text.trim().is_empty() || text.chars().count() > MAX_TEXT {
        return err(400, "bad_request", "Write something short first.");
    }
    match s.send_room(id, text) {
        Ok(_) => {
            ctx.changes.bump();
            Response::json(200, &json!({ "ok": true }))
        }
        Err(e) => err(400, "room_error", &format!("{e:?}")),
    }
}

// ---- the bot's computer screen ---------------------------------------------------------------------------------

/// A screen error as the phone API says it: `{ error: code, message }`, the code in lower case, no secret in either.
fn screen_err(e: &ScreenError) -> Response {
    let status = match e {
        ScreenError::Off => 409,
        other => other.status(),
    };
    err(status, &e.code().to_ascii_lowercase(), &e.message())
}

/// `POST /api/bots/{id}/screen` `{ "mode": "view" | "control" }`: a link to this bot's computer screen for THIS phone.
/// The same hub, claims, one hour, lease and "the person said yes at the PC" rules as the desktop's Computer panel; the
/// link is only good for this phone, on this server (`/screen/<sealed>/embed.html`). The VNC password is in the `#`
/// fragment of `src` and nowhere else.
fn screen_link(ctx: &Ctx, req: &Request, id: &str, who: &Caller) -> Response {
    let v = match body(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some(mode) = v.get("mode").and_then(Value::as_str).and_then(Mode::parse) else {
        return err(400, "bad_request", "mode is view or control.");
    };
    // Control is typing and clicking on the PC's computer: it needs both abilities (the gate already asked for `control`).
    if mode == Mode::Control && !(who.caps.has(Cap::Control) && who.caps.has(Cap::Type)) {
        return err(403, "not_allowed", "This phone is not allowed to do that (control). You can change it on your PC: Settings > Phone.");
    }
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if let Err(e) = s.require_bot_exists(id) {
        return store_err(e);
    }
    if !has_computer(&s, id) {
        return err(409, "no_computer", "This bot does not use a computer.");
    }
    let hub = ctx.env.screen_hub();
    let audience = Audience::Device(who.device_id.clone());
    if mode == Mode::Control {
        // Refuse before anything is taken: the switch, a running sandbox, and the person's yes at the PC.
        if let Err(e) = hub.ensure_running() {
            return screen_err(&e);
        }
        if !hub.phone_may_control(&who.device_id) {
            return screen_err(&ScreenError::PhoneNeedsDesktopYes);
        }
        // The person takes the screen exactly as the PC's "Take over" does (the bot is displaced, not fought). When the
        // person already holds it (at the PC), nothing is taken again: that would end their own control link.
        if hub.state().phase != "you" {
            if let Err(e) = hub.take_over() {
                return screen_err(&e);
            }
            ctx.changes.bump();
        }
    }
    let query = if mode == Mode::Control { "?path=websockify&control=1" } else { "?path=websockify" };
    match hub.link_at(id, mode, &audience, super::screen_routes::ROUTE_ROOT, query) {
        Ok(src) => Response::json(200, &json!({ "src": src.into_inner(), "mode": mode, "expiresAtMs": hub.now_ms() + LINK_TTL_MS })),
        Err(e) => screen_err(&e),
    }
}

/// `POST /api/bots/{id}/screen/release`: "I'm done": the phone that was allowed to take control gives the screen back
/// (what the PC's "Hand back" does; the bot may take a lease again).
fn screen_release(ctx: &Ctx, who: &Caller) -> Response {
    let hub = ctx.env.screen_hub();
    if !hub.phone_may_control(&who.device_id) {
        return screen_err(&ScreenError::PhoneNeedsDesktopYes);
    }
    match hub.hand_back() {
        Ok(state) => {
            if let Ok(s) = service(ctx) {
                s.login_cards_after_hand_back(None);
            }
            ctx.changes.bump();
            Response::json(200, &json!({ "ok": true, "phase": state.phase }))
        }
        Err(e) => screen_err(&e),
    }
}

/// `POST /api/bots/{id}/screen/keep`: the person is still working: the lease lasts 15 more minutes.
fn screen_keep(ctx: &Ctx, who: &Caller) -> Response {
    let hub = ctx.env.screen_hub();
    if !hub.phone_may_control(&who.device_id) {
        return screen_err(&ScreenError::PhoneNeedsDesktopYes);
    }
    match hub.keep() {
        Ok(()) => Response::json(200, &json!({ "ok": true })),
        Err(e) => screen_err(&e),
    }
}

//! The seven brain tools of Life notebooks, as a pure function of the files and a small `Ctx` (who is asking), so the
//! rules can be tested without the engine. `service/life_flow.rs` fills the `Ctx` from the turn.
//!
//! Rules: every tool needs the owner's own private chat, never a routine. A turn that read text from outside the chat
//! (`tainted`) may still file to-dos, dates and notes, but may not change `rules`, `sources` or a title, and may not
//! offer a notebook, save or forget a fact, or save an app address: those are what an injected page would want. The
//! source word on every written line (`chat`) is the app's, never taken from the model's arguments.

use std::path::Path;

use serde_json::{json, Value};

use super::{facts, propose, store, LifeError, LifeOp};
use crate::potato::cards::{self, Kind};
use crate::potato::store::{files_lock, StoreError, StoreResult};

pub const TOOL_NAMES: [&str; 7] = ["life_list", "life_open", "life_write", "life_propose", "fact_save", "fact_forget", "app_site_save"];

/// Who is asking, and what the app knows about the turn.
pub struct Ctx<'a> {
    pub owner: bool,
    pub in_dm: bool,
    pub routine: bool,
    pub tainted: bool,
    /// The turn goes on from a phone notification (the owner pressed Yes): what it writes keeps that mark as its source.
    pub from_wake: bool,
    /// The turn has read a line from a notification back: what it writes may be a copy of it.
    pub read_back: bool,
    pub conversation: &'a str,
    /// The bot's name, for a card's row.
    pub speaker: &'a str,
    pub home: Option<&'a str>,
    /// The local day, `YYYY-MM-DD`.
    pub today: &'a str,
    pub now: i64,
}

fn refuse(message: &str) -> StoreError {
    StoreError::new("TOOL_NOT_ALLOWED", message)
}

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or("")
}

fn notebook_id(args: &Value) -> StoreResult<&str> {
    Some(text(args, "id")).filter(|id| store::is_id(id)).ok_or_else(|| LifeError::NotFound.err("Give the id of the notebook, from life_list."))
}

pub fn call(root: &Path, bot: &str, tool: &str, args: &Value, ctx: &Ctx) -> StoreResult<Value> {
    if !ctx.owner || !ctx.in_dm {
        return Err(refuse("Only the owner's own private chat can use the Life notebooks."));
    }
    if ctx.routine {
        return Err(refuse("A routine cannot use the Life notebooks. Only the owner can."));
    }
    let may_not_when_tainted = matches!(tool, "life_propose" | "fact_save" | "fact_forget" | "app_site_save");
    if ctx.tainted && may_not_when_tainted {
        return Err(refuse("This turn read text from outside the chat, so it cannot do that. Ask your owner in the chat first."));
    }
    match tool {
        "life_list" => Ok(json!({ "notebooks": store::list(root, bot, ctx.today)?, "facts": facts::list(root, bot)?, "appSites": super::app_sites::list(root, bot)? })),
        "life_open" => Ok(json!({ "notebook": store::get(root, bot, notebook_id(args)?)? })),
        "life_write" => write(root, bot, args, ctx),
        "life_propose" => propose_notebook(root, bot, args, ctx),
        "fact_save" => {
            let fact = facts::save(root, bot, text(args, "text"), text(args, "kind"), "chat", ctx.today, ctx.now)?;
            Ok(json!({ "fact": fact }))
        }
        "fact_forget" => {
            facts::forget(root, bot, text(args, "id"))?;
            Ok(json!({ "forgotten": true }))
        }
        "app_site_save" => propose_site(root, bot, args, ctx),
        _ => Err(StoreError::new("UNKNOWN_TOOL", "There is no such Life tool.")),
    }
}

fn write(root: &Path, bot: &str, args: &Value, ctx: &Ctx) -> StoreResult<Value> {
    let id = notebook_id(args)?;
    let section = args.get("section").and_then(Value::as_str).map(str::to_string);
    let op_name = text(args, "op").to_string();
    if ctx.tainted && (matches!(section.as_deref(), Some("rules" | "sources")) || matches!(op_name.as_str(), "set_title" | "set_summary")) {
        return Err(refuse("This turn read text from outside the chat, so it cannot change rules, sources, a title or the summary. Ask your owner in the chat first."));
    }
    // What a notification started stays small: lines the owner sees marked, and a tick.
    if ctx.from_wake && !(matches!(op_name.as_str(), "add" | "edit") && matches!(section.as_deref(), Some("todos" | "dates" | "notes")) || op_name == "set_done") {
        return Err(refuse("This work comes from a phone notification, so it may only add or change a to-do, a date or a note, or tick a to-do."));
    }
    let mut fields = args.get("fields").cloned();
    // `guess: true` says the bot inferred this; the store keeps it as a mark on the line.
    if args.get("guess").and_then(Value::as_bool) == Some(true) && op_name == "add" && matches!(section.as_deref(), Some("todos" | "notes")) {
        if let Some(Value::Object(map)) = fields.as_mut() {
            map.entry("guess").or_insert(json!(true));
        }
    }
    let op = LifeOp { op: op_name, section, id: args.get("itemId").and_then(Value::as_str).map(str::to_string), fields };
    let who = if ctx.from_wake { "notification: phone" } else if ctx.read_back { super::AFTER_OUTSIDE } else { "chat" };
    Ok(saved(&store::apply(root, bot, id, &op, who, ctx.today)?, &op))
}

/// The answer to a write: the line's id, never the notebook's text (it may hold words from outside, and this answer is not
/// marked as data like `life_open`'s).
pub fn saved(nb: &super::LifeNotebook, op: &LifeOp) -> Value {
    let added = match op.section.as_deref() {
        Some("todos") => nb.todos.last().map(|l| &l.id),
        Some("people") => nb.people.last().map(|l| &l.id),
        Some("dates") => nb.dates.last().map(|l| &l.id),
        Some("notes") => nb.notes.last().map(|l| &l.id),
        Some("sources") => nb.sources.last().map(|l| &l.id),
        Some("rules") => nb.rules.last().map(|l| &l.id),
        _ => None,
    };
    let item = if op.op == "add" { added } else { op.id.as_ref() };
    json!({ "saved": true, "id": nb.id, "itemId": item })
}

fn raise_card(root: &Path, bot: &str, ctx: &Ctx, action: String, why: String, yes: &str) -> StoreResult<String> {
    let new = cards::New {
        kind: Kind::Question,
        action,
        why,
        choices: vec![yes.to_string(), "No thanks".to_string()],
        conversation: ctx.conversation.to_string(),
        command_hash: None,
        classes: Vec::new(),
        keep_going: None,
        connector: None,
        login: None,
        mcp_add: None,
        vault: None,
        speaker: ctx.speaker.to_string(),
        home: ctx.home.map(str::to_string),
    };
    Ok(cards::raise(root, bot, new, ctx.now)?.card.id)
}

const CARD_NOTE: &str = "A card is waiting in the chat. Your turn ends now; the owner's answer comes as your next message. Nothing is made before that.";

fn propose_notebook(root: &Path, bot: &str, args: &Value, ctx: &Ctx) -> StoreResult<Value> {
    let _files = files_lock();
    match propose::offer_notebook(root, bot, text(args, "title"), text(args, "summary"), ctx.today)? {
        propose::Offer::Exists(id) => Ok(json!({ "exists": true, "id": id })),
        propose::Offer::Already => Ok(json!({ "already_offered": true, "note": "Your owner was already asked about this notebook. Do not ask again." })),
        propose::Offer::Fresh(p) => {
            let why = if p.summary.is_empty() { "It keeps the to-dos, dates and notes for it in one place.".to_string() } else { p.summary.clone() };
            let card = raise_card(root, bot, ctx, format!("{} would like to start a notebook: {}", ctx.speaker, p.title), why, "Yes, make it")?;
            propose::record(root, bot, p, &card, ctx.now)?;
            Ok(json!({ "card": true, "cardId": card, "note": CARD_NOTE }))
        }
    }
}

fn propose_site(root: &Path, bot: &str, args: &Value, ctx: &Ctx) -> StoreResult<Value> {
    let _files = files_lock();
    match propose::offer_app_site(root, bot, text(args, "app"), text(args, "label"), text(args, "site"))? {
        propose::Offer::Exists(app) => Ok(json!({ "exists": true, "app": app })),
        propose::Offer::Already => Ok(json!({ "already_offered": true, "note": "Your owner was already asked about this address. Do not ask again." })),
        propose::Offer::Fresh(p) => {
            // The whole address is in the card, so the owner sees exactly what would be kept.
            let card = raise_card(root, bot, ctx, format!("{} would like to save a web address for {}", ctx.speaker, p.title), format!("{} ({})", p.site, p.label), "Yes, save it")?;
            propose::record(root, bot, p, &card, ctx.now)?;
            Ok(json!({ "card": true, "cardId": card, "note": CARD_NOTE }))
        }
    }
}

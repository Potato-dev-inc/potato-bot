//! Life notebooks (owner: session `life-core`). life-base ships only the wire types (contract in
//! the Life contract note), stub commands, a phone route stub and an empty brain tool list.
//! Everything marked `// life-core:` is theirs to fill.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

use super::labs;

mod doc;
#[cfg(test)]
mod doc_tests;
mod ops;
pub mod store;
#[cfg(test)]
mod store_tests;
use super::store::{StoreError, StoreResult};

pub mod app_sites;
pub mod facts;
pub mod phone;
pub mod propose;
pub mod tools;
#[cfg(test)]
mod e2e_tests;
#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod facts_tests;
#[cfg(test)]
mod phone_tests;
#[cfg(test)]
mod tools_tests;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    pub id: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    pub done: bool,
    pub source: String,
    pub guess: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    pub name: String,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    /// Read by the app only (is it outside text?); the screens do not show it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DateItem {
    pub id: String,
    pub date: String,
    pub text: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub at: String,
    pub text: String,
    pub source: String,
    pub guess: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: String,
    /// `app`, `site` or `folder`.
    pub kind: String,
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LifeNotebook {
    pub id: String,
    pub title: String,
    pub summary: String,
    /// `active` or `archived`.
    pub status: String,
    pub updated_at: i64,
    pub todos: Vec<Todo>,
    pub people: Vec<Person>,
    pub dates: Vec<DateItem>,
    pub notes: Vec<Note>,
    pub sources: Vec<Source>,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LifeSummary {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub status: String,
    pub updated_at: i64,
    pub open_todos: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_due: Option<String>,
}

/// `op`: set_summary | set_title | add | edit | remove | set_done | archive | restore.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LifeOp {
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Value>,
}

/// A dated hint, never proof. `kind`: school | city | work | other.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    pub id: String,
    pub text: String,
    pub kind: String,
    pub source: String,
    pub saved_at: i64,
}

/// Saved only after the owner said yes to that address.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSite {
    pub app: String,
    pub label: String,
    pub site: String,
    pub confirmed_at: i64,
}

/// The `POTATO_LIFE_*` codes the facts, app-sites, offers, tools and phone routes answer with (the store has its own).
#[derive(Debug, Clone, Copy)]
pub enum LifeError {
    Secret,
    Empty,
    Full,
    NotFound,
    Damaged,
    BadSite,
}

impl LifeError {
    pub fn err(self, message: impl Into<String>) -> StoreError {
        let code = match self {
            LifeError::Secret => "POTATO_LIFE_SECRET",
            LifeError::Empty => "POTATO_LIFE_EMPTY",
            LifeError::Full => "POTATO_LIFE_FULL",
            LifeError::NotFound => "POTATO_LIFE_NOT_FOUND",
            LifeError::Damaged => "POTATO_LIFE_DAMAGED",
            LifeError::BadSite => "POTATO_LIFE_BAD_SITE",
        };
        StoreError::new(code, message)
    }
}

/// The source of a line whose words came from a phone notification (`notification: <app> <day>`). Outside text: a turn that
/// reads it back is marked, and it never goes into the turn's index line.
pub const OUTSIDE: &str = "notification:";

/// The source of a line the bot wrote in the owner's chat after it had read such a line: it may be a copy of it.
pub const AFTER_OUTSIDE: &str = "chat after a notification";

pub fn is_outside(source: &str) -> bool {
    source.starts_with(OUTSIDE) || source.starts_with(AFTER_OUTSIDE)
}

impl LifeNotebook {
    pub fn source_of(&self, item: &str) -> Option<&str> {
        let todos = self.todos.iter().map(|l| (&l.id, &l.source));
        let people = self.people.iter().map(|l| (&l.id, &l.source));
        let dates = self.dates.iter().map(|l| (&l.id, &l.source));
        let notes = self.notes.iter().map(|l| (&l.id, &l.source));
        todos.chain(people).chain(dates).chain(notes).find(|(id, _)| *id == item).map(|(_, s)| s.as_str())
    }
}

// ---- commands (the PC's own screen; the source word is `PC`) ------------------------------------------------------

/// Off: the plain `POTATO_LIFE_OFF` error. On: runs the call off the UI thread with the service host's clock (`now`, `today`).
async fn run<T: Send + 'static>(call: impl FnOnce(&Path, i64, &str) -> StoreResult<T> + Send + 'static) -> Result<T, String> {
    if !labs::life_on() {
        return Err(labs::off_error("life"));
    }
    let service = super::live::service().ok_or_else(|| "POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let (now, today) = service.life_clock();
        call(service.root(), now, &today).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("INTERNAL: {e}"))?
}

/// A notebook change made on this PC: the phone's open screens hear of it.
async fn write<T: Send + 'static>(bot: String, call: impl FnOnce(&Path, &str, i64, &str) -> StoreResult<T> + Send + 'static) -> Result<T, String> {
    let id = bot.clone();
    let done = run(move |root, now, today| call(root, &id, now, today)).await?;
    if let Some(service) = super::live::service() {
        service.life_changed(&bot);
    }
    Ok(done)
}

#[tauri::command]
pub async fn potato_life_list(bot: String) -> Result<Vec<LifeSummary>, String> {
    run(move |root, _, today| store::list(root, &bot, today)).await
}
#[tauri::command]
pub async fn potato_life_get(bot: String, id: String) -> Result<LifeNotebook, String> {
    run(move |root, _, _| store::get(root, &bot, &id)).await
}
#[tauri::command]
pub async fn potato_life_create(bot: String, title: String) -> Result<LifeNotebook, String> {
    write(bot, move |root, bot, now, _| store::create(root, bot, &title, now)).await
}
#[tauri::command]
pub async fn potato_life_apply(bot: String, id: String, op: LifeOp) -> Result<LifeNotebook, String> {
    write(bot, move |root, bot, _, today| store::apply(root, bot, &id, &op, "PC", today)).await
}
#[tauri::command]
pub async fn potato_life_undo(bot: String, id: String) -> Result<LifeNotebook, String> {
    write(bot, move |root, bot, _, _| store::undo(root, bot, &id)).await
}
#[tauri::command]
pub async fn potato_facts_list(bot: String) -> Result<Vec<Fact>, String> {
    run(move |root, _, _| facts::list(root, &bot)).await
}
#[tauri::command]
pub async fn potato_facts_save(bot: String, text: String, kind: String) -> Result<Fact, String> {
    run(move |root, now, today| facts::save(root, &bot, &text, &kind, "PC", today, now)).await
}
#[tauri::command]
pub async fn potato_facts_remove(bot: String, id: String) -> Result<(), String> {
    run(move |root, _, _| facts::forget(root, &bot, &id)).await
}
#[tauri::command]
pub async fn potato_app_sites_list(bot: String) -> Result<Vec<AppSite>, String> {
    run(move |root, _, _| app_sites::list(root, &bot)).await
}
#[tauri::command]
pub async fn potato_app_sites_remove(bot: String, app: String) -> Result<(), String> {
    run(move |root, _, _| app_sites::remove(root, &bot, &app)).await
}

// ---- brain tools (`tools.rs`; the engine side is `service/life_flow.rs`) ------------------------------------------

pub use tools::TOOL_NAMES;

pub fn is_tool(name: &str) -> bool {
    labs::life_on() && TOOL_NAMES.contains(&name)
}

/// Tests flip the one global switch: hold this while a test depends on it.
#[cfg(test)]
pub(super) fn labs_lock(on: bool) -> parking_lot::MutexGuard<'static, ()> {
    static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let guard = LOCK.lock();
    labs::set_life_for_test(on);
    guard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_answers_the_plain_error_and_offers_no_tool() {
        let _labs = labs_lock(false);
        let e = tauri::async_runtime::block_on(potato_life_list("nimbus".into())).unwrap_err();
        assert!(e.starts_with("POTATO_LIFE_OFF"), "{e}");
        assert!(!is_tool("life_list"));
        labs::set_life_for_test(true);
        assert!(TOOL_NAMES.iter().all(|t| is_tool(t)) && !is_tool("scratchpad_list"));
        labs::set_life_for_test(false);
    }

    #[test]
    fn op_wire_is_camel_case() {
        let op: LifeOp = serde_json::from_str(r#"{"op":"add","section":"todos","fields":{"text":"x"}}"#).unwrap();
        assert_eq!(op.section.as_deref(), Some("todos"));
        let s = LifeSummary { id: "a".into(), title: "t".into(), summary: String::new(), status: "active".into(), updated_at: 1, open_todos: 2, next_due: None };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["openTodos"], 2);
        assert!(v.get("nextDue").is_none());
    }
}

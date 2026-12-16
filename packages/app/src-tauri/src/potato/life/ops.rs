//! A `LifeOp` applied to the doc, with the inverse patches that undo it. Patches name lines by id or by the line
//! before, not by number, so a hand edit made after the change survives an undo; a patch whose target is gone is skipped.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::doc::{valid_date, valid_id, Doc, Row, Sec};
use super::facts::holds_secret;
use super::LifeOp;
use crate::potato::store::{self as pstore, StoreError, StoreResult};

pub const MAX_ITEMS: usize = 200;
const MAX_TEXT: usize = 300;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Patch {
    /// Undo of an add.
    Remove { sec: Sec, id: String },
    /// Undo of a remove: the exact line, back after the line that was before it.
    Put { sec: Sec, after: String, line: String },
    /// Undo of an edit or a done flag: the exact old line.
    Line { sec: Sec, id: String, old: String },
    Summary { old: Vec<String> },
    Title { old: String },
    Status { old: String },
}

pub struct Ctx<'a> {
    pub id: &'a str,
    /// `chat 2026-12-11`: made by the app, never by the model.
    pub src: &'a str,
    pub today: &'a str,
    /// Lower-case titles of the other notebooks (only for `set_title`).
    pub others: &'a [String],
}

fn bad(msg: &str) -> StoreError {
    StoreError::new("POTATO_LIFE_BAD_OP", msg)
}

pub fn secret() -> StoreError {
    StoreError::new("POTATO_LIFE_SECRET", "That looks like a password, a key or a card number, so it was not saved. Keep those in the Vault.")
}

fn empty() -> StoreError {
    StoreError::new("POTATO_LIFE_EMPTY", "Write what it says first.")
}

fn not_found() -> StoreError {
    StoreError::new("POTATO_LIFE_NOT_FOUND", "Nothing in this notebook has that id.")
}

/// One line of plain text: no `|` (it splits parts), no `^` (it starts an id), no control characters.
fn flat(s: &str) -> String {
    let one: String = s.chars().filter(|c| *c != '^').map(|c| if c == '|' { '/' } else if c.is_control() { ' ' } else { c }).collect();
    one.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Made one line, scrubbed of secrets and cut to `max` characters.
pub fn clean(raw: &str, max: usize) -> String {
    let scrubbed = flat(&pstore::clean_text(&flat(raw), None));
    scrubbed.chars().take(max).collect::<String>().trim_end().to_string()
}

/// A title or summary may not start like a heading or a list item.
pub fn clean_head(raw: &str, max: usize) -> String {
    clean(raw, max + 20).trim_start_matches(|c: char| c == '#' || c == '-' || c.is_whitespace()).chars().take(max).collect()
}

enum Slot {
    Pos(usize),
    Key(&'static str),
    Flag(&'static str),
    Done,
}

#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Text,
    Date,
    Bool,
    Kind,
}

struct F {
    name: &'static str,
    slot: Slot,
    ty: Ty,
    req: bool,
}

const fn f(name: &'static str, slot: Slot, ty: Ty, req: bool) -> F {
    F { name, slot, ty, req }
}

static TODOS: [F; 5] = [f("text", Slot::Pos(0), Ty::Text, true), f("due", Slot::Key("due"), Ty::Date, false), f("link", Slot::Key("link"), Ty::Text, false), f("done", Slot::Done, Ty::Bool, false), f("guess", Slot::Flag("guess"), Ty::Bool, false)];
static PEOPLE: [F; 3] = [f("name", Slot::Pos(0), Ty::Text, true), f("note", Slot::Key("note"), Ty::Text, false), f("waitingFor", Slot::Key("waiting"), Ty::Text, false)];
static DATES: [F; 2] = [f("date", Slot::Pos(0), Ty::Date, true), f("text", Slot::Pos(1), Ty::Text, true)];
static NOTES: [F; 2] = [f("text", Slot::Pos(1), Ty::Text, true), f("guess", Slot::Flag("guess"), Ty::Bool, false)];
static SOURCES: [F; 3] = [f("kind", Slot::Pos(0), Ty::Kind, true), f("value", Slot::Pos(1), Ty::Text, true), f("label", Slot::Pos(2), Ty::Text, false)];
static RULES: [F; 1] = [f("text", Slot::Pos(0), Ty::Text, true)];

/// The fields of each section, in the order they are written on the line.
fn spec(sec: Sec) -> &'static [F] {
    match sec {
        Sec::Todos => &TODOS,
        Sec::People => &PEOPLE,
        Sec::Dates => &DATES,
        Sec::Notes => &NOTES,
        Sec::Sources => &SOURCES,
        Sec::Rules => &RULES,
        Sec::Summary => &[],
    }
}

fn fields(op: &LifeOp) -> StoreResult<Map<String, Value>> {
    match &op.fields {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(m)) => Ok(m.clone()),
        _ => Err(bad("fields must be an object.")),
    }
}

/// Checks every field, then writes them into the row. `None` for a field clears it.
fn fill(row: &mut Row, fields: &Map<String, Value>, add: bool, cx: &Ctx) -> StoreResult<()> {
    let spec = spec(row.sec);
    if let Some(k) = fields.keys().find(|k| !spec.iter().any(|s| s.name == k.as_str())) {
        return Err(bad(&format!("The field {k} is not known in this section.")));
    }
    // Flags go last on the line, after `src`.
    for flags in [false, true] {
        if flags && add && row.sec.has_src() {
            row.set("src", Some(cx.src));
        }
        for s in spec.iter().filter(|s| matches!(s.slot, Slot::Flag(_)) == flags) {
            let Some(v) = fields.get(s.name) else { continue };
            if s.ty == Ty::Bool {
                let on = v.as_bool().ok_or_else(|| bad("done and guess are true or false."))?;
                match s.slot {
                    Slot::Done => row.done = on,
                    Slot::Flag(name) => row.set_flag(name, on),
                    _ => {}
                }
                continue;
            }
            let val = if v.is_null() && !s.req { None } else { Some(v.as_str().ok_or_else(|| bad("This field is text."))?) };
            let val = match (val, s.ty) {
                (None, _) => None,
                (Some(""), Ty::Date) if !s.req => None, // an emptied date box clears it, like an emptied text
                (Some(raw), Ty::Date) if valid_date(raw) => Some(raw.to_string()),
                (Some(_), Ty::Date) => return Err(StoreError::new("POTATO_LIFE_BAD_DATE", "A date must be a real day written YYYY-MM-DD.")),
                (Some(raw), Ty::Kind) if matches!(raw, "app" | "site" | "folder") => Some(raw.to_string()),
                (Some(_), Ty::Kind) => return Err(bad("A source is an app, a site or a folder.")),
                (Some(raw), _) => Some(clean(raw, MAX_TEXT)).filter(|t| !t.is_empty()),
            };
            if val.is_none() && s.req {
                return Err(empty());
            }
            match s.slot {
                Slot::Pos(i) => {
                    if row.parts.len() <= i {
                        row.parts.resize(i + 1, String::new());
                    }
                    row.parts[i] = val.unwrap_or_default();
                }
                Slot::Key(k) => row.set(k, val.as_deref()),
                _ => {}
            }
        }
    }
    let min = row.sec.min_parts();
    while row.parts.len() > min && row.parts.last().map_or(false, |p| p.is_empty()) {
        row.parts.pop();
    }
    Ok(())
}

fn find(doc: &Doc, sec: Sec, id: Option<&str>) -> StoreResult<(usize, Row)> {
    let id = id.filter(|i| valid_id(sec.prefix(), i)).ok_or_else(not_found)?;
    doc.rows(sec).into_iter().find(|(_, r)| r.id == id).ok_or_else(not_found)
}

fn new_id(doc: &Doc, sec: Sec) -> String {
    loop {
        let id = format!("{}-{}", sec.prefix(), &uuid::Uuid::new_v4().simple().to_string()[..8]);
        if !doc.lines.iter().any(|l| l.contains(&id)) {
            return id;
        }
    }
}

pub fn apply(doc: &mut Doc, op: &LifeOp, cx: &Ctx) -> StoreResult<Vec<Patch>> {
    let sec = || op.section.as_deref().and_then(Sec::parse).ok_or_else(|| bad("Give a section: todos, people, dates, notes, sources or rules."));
    // Not `link`: a long number in an address is an order or a page, and the owner's links must stay whole.
    if op.fields.as_ref().and_then(Value::as_object).is_some_and(|f| f.iter().filter(|(k, _)| *k != "link").filter_map(|(_, v)| v.as_str()).any(holds_secret)) {
        return Err(secret());
    }
    match op.op.as_str() {
        "set_summary" => {
            let f = fields(op)?;
            let text = clean_head(f.get("text").and_then(Value::as_str).ok_or_else(|| bad("Give the text."))?, 600);
            let (s, e) = doc.ensure_section(Sec::Summary);
            let old = doc.lines[s..e].to_vec();
            let mut new = if text.is_empty() { vec![] } else { vec![text] };
            if e < doc.lines.len() {
                new.push(String::new());
            }
            doc.lines.splice(s..e, new);
            Ok(vec![Patch::Summary { old }])
        }
        "set_title" => {
            let f = fields(op)?;
            let title = clean_head(f.get("text").and_then(Value::as_str).ok_or_else(|| bad("Give the text."))?, 80);
            if title.is_empty() {
                return Err(empty());
            }
            if cx.others.iter().any(|t| *t == title.to_lowercase()) {
                return Err(StoreError::new("POTATO_LIFE_EXISTS", "Another notebook already has that title."));
            }
            let line = format!("# {title} ^{}", cx.id);
            let old = match doc.header() {
                Some(h) => std::mem::replace(&mut doc.lines[h], line),
                None => {
                    doc.lines.insert(0, line);
                    String::new()
                }
            };
            Ok(vec![Patch::Title { old }])
        }
        "archive" | "restore" => Ok(vec![Patch::Status { old: doc.set_status(if op.op == "archive" { "archived" } else { "active" }) }]),
        "add" => {
            let s = sec()?;
            if doc.rows(s).len() >= MAX_ITEMS {
                return Err(StoreError::new("POTATO_LIFE_FULL", format!("This section is full ({MAX_ITEMS} items). Remove some first.")));
            }
            let mut row = Row { sec: s, done: false, parts: vec![String::new(); s.min_parts()], id: new_id(doc, s) };
            if s == Sec::Notes {
                row.parts[0] = cx.today.to_string();
            }
            fill(&mut row, &fields(op)?, true, cx)?;
            if row.parts.iter().take(s.min_parts()).any(|p| p.is_empty()) {
                return Err(empty());
            }
            let (start, end) = doc.ensure_section(s);
            let mut at = end;
            while at > start && doc.lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            doc.lines.insert(at, row.render());
            Ok(vec![Patch::Remove { sec: s, id: row.id }])
        }
        "edit" => {
            let s = sec()?;
            let (idx, mut row) = find(doc, s, op.id.as_deref())?;
            fill(&mut row, &fields(op)?, false, cx)?;
            // New words from outside must not keep the old line's trusted source.
            if s.has_src() && super::is_outside(cx.src) {
                row.set("src", Some(cx.src));
            }
            let old = std::mem::replace(&mut doc.lines[idx], row.render());
            Ok(vec![Patch::Line { sec: s, id: row.id, old }])
        }
        "set_done" => {
            if op.section.as_deref().map_or(false, |s| s != "todos") {
                return Err(bad("Only a to-do can be done."));
            }
            let f = fields(op)?;
            if f.keys().any(|k| k != "done") {
                return Err(bad("set_done only takes done."));
            }
            let done = match f.get("done") {
                None => true,
                Some(v) => v.as_bool().ok_or_else(|| bad("done is true or false."))?,
            };
            let (idx, mut row) = find(doc, Sec::Todos, op.id.as_deref())?;
            row.done = done;
            let old = std::mem::replace(&mut doc.lines[idx], row.render());
            Ok(vec![Patch::Line { sec: Sec::Todos, id: row.id, old }])
        }
        "remove" => {
            let s = sec()?;
            let (idx, _) = find(doc, s, op.id.as_deref())?;
            let after = if idx > 0 { doc.lines[idx - 1].clone() } else { String::new() };
            let line = doc.lines.remove(idx);
            Ok(vec![Patch::Put { sec: s, after, line }])
        }
        _ => Err(bad("Unknown op.")),
    }
}

/// Applies the inverse patches. A patch whose target was removed by hand is skipped.
pub fn undo(doc: &mut Doc, patches: &[Patch]) {
    for p in patches {
        match p {
            Patch::Remove { sec, id } => {
                if let Some((i, _)) = doc.rows(*sec).into_iter().find(|(_, r)| r.id == *id) {
                    doc.lines.remove(i);
                }
            }
            Patch::Line { sec, id, old } => {
                if let Some((i, _)) = doc.rows(*sec).into_iter().find(|(_, r)| r.id == *id) {
                    doc.lines[i] = old.clone();
                }
            }
            Patch::Put { sec, after, line } => {
                if let Some((s, e)) = doc.section(*sec) {
                    let at = (s - 1..e).find(|&i| doc.lines[i] == *after).map_or(s, |i| i + 1);
                    doc.lines.insert(at, line.clone());
                }
            }
            Patch::Summary { old } => {
                if let Some((s, e)) = doc.section(Sec::Summary) {
                    doc.lines.splice(s..e, old.clone());
                }
            }
            Patch::Title { old } => {
                if let (false, Some(h)) = (old.is_empty(), doc.header()) {
                    doc.lines[h] = old.clone();
                }
            }
            Patch::Status { old } => {
                doc.set_status(old);
            }
        }
    }
}

//! Life notebooks on disk: `brain/<bot>/vault/nodes/life/<id>.md` (a person may edit it) and the undo stack
//! `brain/<bot>/life-undo/<id>.json`. Every read-modify-write takes `files_lock()`. A file that is not UTF-8 is
//! `POTATO_LIFE_DAMAGED`: it is never written, and `list` skips it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::doc::{valid_date, valid_id, Doc};
use super::ops::{self, Ctx, Patch};
use super::{LifeNotebook, LifeOp, LifeSummary};
use crate::potato::store::{self as pstore, files_lock, StoreError, StoreResult};
use crate::secure_file;

pub const MAX_NOTEBOOKS: usize = 30;
pub const MAX_BYTES: usize = 200_000;
const UNDO_DEPTH: usize = 20;
const INDEX_NOTEBOOKS: usize = 12;
const INDEX_CHARS: usize = 700;

fn err(code: &'static str, msg: &str) -> StoreError {
    StoreError::new(code, msg)
}

fn not_found() -> StoreError {
    err("POTATO_LIFE_NOT_FOUND", "No notebook has that id.")
}

fn io(e: impl std::fmt::Display) -> StoreError {
    StoreError::new("POTATO_LIFE_IO", format!("Could not save the notebook: {e}."))
}

/// `lf-` and eight lowercase hex digits, and nothing else.
pub fn is_id(id: &str) -> bool {
    valid_id("lf", id)
}

fn dir(root: &Path, bot: &str) -> StoreResult<PathBuf> {
    Ok(pstore::vault_dir(root, bot)?.join("nodes").join("life"))
}

fn path(root: &Path, bot: &str, id: &str) -> StoreResult<PathBuf> {
    if !is_id(id) {
        return Err(not_found());
    }
    Ok(dir(root, bot)?.join(format!("{id}.md")))
}

fn undo_path(root: &Path, bot: &str, id: &str) -> StoreResult<PathBuf> {
    Ok(pstore::brain_dir(root, bot)?.join("life-undo").join(format!("{id}.json")))
}

fn mtime(file: &Path) -> i64 {
    fs::metadata(file).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

fn read(file: &Path) -> StoreResult<Doc> {
    let bytes = fs::read(file).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { not_found() } else { io(e) })?;
    let text = String::from_utf8(bytes).map_err(|_| err("POTATO_LIFE_DAMAGED", "This notebook file is damaged. Fix or remove it by hand."))?;
    Ok(Doc::parse(&text))
}

/// The ids of the notebook files (a file with any other name is not a notebook).
fn ids(root: &Path, bot: &str) -> StoreResult<Vec<String>> {
    pstore::require_bot(root, bot)?;
    let Ok(entries) = fs::read_dir(dir(root, bot)?) else { return Ok(vec![]) };
    let mut ids: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".md").map(str::to_string))
        .filter(|id| is_id(id))
        .collect();
    ids.sort();
    Ok(ids)
}

/// Every notebook that can be read (a damaged one is left out).
fn load_all(root: &Path, bot: &str) -> StoreResult<Vec<LifeNotebook>> {
    let mut out = vec![];
    for id in ids(root, bot)? {
        let file = path(root, bot, &id)?;
        if let Ok(doc) = read(&file) {
            out.push(doc.notebook(&id, mtime(&file)));
        }
    }
    Ok(out)
}

fn open_dues<'a>(nb: &'a LifeNotebook) -> impl Iterator<Item = &'a str> {
    nb.todos.iter().filter(|t| !t.done).filter_map(|t| t.due.as_deref()).filter(|d| valid_date(d))
}

fn summary(nb: &LifeNotebook, today: &str) -> LifeSummary {
    LifeSummary {
        id: nb.id.clone(),
        title: nb.title.clone(),
        summary: nb.summary.clone(),
        status: nb.status.clone(),
        updated_at: nb.updated_at,
        open_todos: nb.todos.iter().filter(|t| !t.done).count() as u32,
        next_due: open_dues(nb).filter(|d| *d >= today).min().map(str::to_string),
    }
}

/// The notebooks of a bot, sorted by title, archived last.
pub fn list(root: &Path, bot: &str, today: &str) -> StoreResult<Vec<LifeSummary>> {
    let mut all: Vec<LifeSummary> = load_all(root, bot)?.iter().map(|nb| summary(nb, today)).collect();
    all.sort_by_key(|s| (s.status == "archived", s.title.to_lowercase(), s.id.clone()));
    Ok(all)
}

pub fn get(root: &Path, bot: &str, id: &str) -> StoreResult<LifeNotebook> {
    pstore::require_bot(root, bot)?;
    let file = path(root, bot, id)?;
    Ok(read(&file)?.notebook(id, mtime(&file)))
}

/// A new empty notebook. `now` is not stored: the update time is the file's own.
pub fn create(root: &Path, bot: &str, title: &str, _now: i64) -> StoreResult<LifeNotebook> {
    let _files = files_lock();
    if super::facts::holds_secret(title) {
        return Err(ops::secret());
    }
    let title = ops::clean_head(title, 80);
    if title.is_empty() {
        return Err(err("POTATO_LIFE_EMPTY", "Give the notebook a title first."));
    }
    let existing = ids(root, bot)?;
    if existing.len() >= MAX_NOTEBOOKS {
        return Err(err("POTATO_LIFE_FULL", "There are too many notebooks. Remove one first."));
    }
    if load_all(root, bot)?.iter().any(|nb| nb.title.to_lowercase() == title.to_lowercase()) {
        return Err(err("POTATO_LIFE_EXISTS", "A notebook with that title already exists."));
    }
    let id = loop {
        let id = format!("lf-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        if !existing.contains(&id) {
            break id;
        }
    };
    secure_file::write_private(&path(root, bot, &id)?, &Doc::new(&id, &title).render()).map_err(io)?;
    get(root, bot, &id)
}

fn read_undo(file: &Path) -> Vec<Vec<Patch>> {
    fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Applies one op and keeps its inverse for `undo`. `who` is `chat`, `PC` or `phone`; the source word is made here.
pub fn apply(root: &Path, bot: &str, id: &str, op: &LifeOp, who: &str, today: &str) -> StoreResult<LifeNotebook> {
    let _files = files_lock();
    pstore::require_bot(root, bot)?;
    let file = path(root, bot, id)?;
    let mut doc = read(&file)?;
    if doc.archived() && op.op != "restore" {
        return Err(err("POTATO_LIFE_ARCHIVED", "This notebook is archived. Restore it first."));
    }
    if !valid_date(today) {
        return Err(err("POTATO_LIFE_BAD_DATE", "Today is not a real date."));
    }
    let others: Vec<String> = if op.op == "set_title" {
        load_all(root, bot)?.into_iter().filter(|nb| nb.id != id).map(|nb| nb.title.to_lowercase()).collect()
    } else {
        vec![]
    };
    let src = format!("{} {today}", ops::clean(who, 40));
    let before = doc.render().len();
    let patches = ops::apply(&mut doc, op, &Ctx { id, src: &src, today, others: &others })?;
    let text = doc.render();
    if text.len() > MAX_BYTES && text.len() > before {
        return Err(err("POTATO_LIFE_FULL", "This notebook is too big. Remove some lines first."));
    }
    secure_file::write_private(&file, &text).map_err(io)?;
    let undo_file = undo_path(root, bot, id)?;
    let mut stack = read_undo(&undo_file);
    stack.push(patches);
    stack.drain(..stack.len().saturating_sub(UNDO_DEPTH));
    // The undo list is a help: failing to save it must not report the saved change as failed.
    let _ = secure_file::write_private(&undo_file, &serde_json::to_string(&stack).unwrap_or_default());
    Ok(doc.notebook(id, mtime(&file)))
}

/// Takes back the last `apply`.
pub fn undo(root: &Path, bot: &str, id: &str) -> StoreResult<LifeNotebook> {
    let _files = files_lock();
    pstore::require_bot(root, bot)?;
    let file = path(root, bot, id)?;
    let mut doc = read(&file)?;
    let undo_file = undo_path(root, bot, id)?;
    let mut stack = read_undo(&undo_file);
    let Some(patches) = stack.pop() else { return Err(err("POTATO_LIFE_NOTHING_TO_UNDO", "There is nothing to undo.")) };
    if doc.archived() && !patches.iter().all(|p| matches!(p, Patch::Status { .. })) {
        return Err(err("POTATO_LIFE_ARCHIVED", "This notebook is archived. Restore it first."));
    }
    ops::undo(&mut doc, &patches);
    secure_file::write_private(&file, &doc.render()).map_err(io)?;
    let _ = secure_file::write_private(&undo_file, &serde_json::to_string(&stack).unwrap_or_default());
    Ok(doc.notebook(id, mtime(&file)))
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// The short text the turn carries: titles, open counts, next due, and dates that clash. "" when no active notebook.
pub fn index(root: &Path, bot: &str, today: &str) -> StoreResult<String> {
    let mut nbs: Vec<LifeNotebook> = load_all(root, bot)?.into_iter().filter(|nb| nb.status != "archived").collect();
    nbs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
    nbs.truncate(INDEX_NOTEBOOKS);
    if nbs.is_empty() {
        return Ok(String::new());
    }
    let mut rows = vec![];
    // date -> (notebook number, "Title: what")
    let mut dates: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for (n, nb) in nbs.iter().enumerate() {
        let s = summary(nb, today);
        let mut row = format!("{} \"{}\" {} open", nb.id, cut(&nb.title, 40), s.open_todos);
        if let Some(d) = &s.next_due {
            row.push_str(&format!(", next due {d}"));
        }
        let overdue = open_dues(nb).filter(|d| *d < today).count();
        if overdue > 0 {
            row.push_str(&format!(", {overdue} overdue"));
        }
        rows.push(row);
        let todos = nb.todos.iter().filter(|t| !t.done && !super::is_outside(&t.source)).filter_map(|t| Some((t.due.as_deref().filter(|d| valid_date(d))?, &t.text)));
        let fixed = nb.dates.iter().filter(|d| valid_date(&d.date) && !super::is_outside(&d.source)).map(|d| (d.date.as_str(), &d.text));
        for (date, text) in todos.chain(fixed).filter(|(d, _)| *d >= today) {
            dates.entry(date.to_string()).or_default().push((n, format!("{}: {}", cut(&nb.title, 40), cut(text, 40))));
        }
    }
    let mut text = format!("Life notebooks: {}", rows.join("; "));
    let clashes: Vec<String> = dates
        .iter()
        .filter(|(_, v)| v.iter().any(|(n, _)| *n != v[0].0))
        .map(|(d, v)| format!("{d} ({})", v.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>().join("; ")))
        .collect();
    if !clashes.is_empty() {
        text.push_str(&format!("\nDates that clash: {}", clashes.join("; ")));
    }
    Ok(cut(&text, INDEX_CHARS))
}

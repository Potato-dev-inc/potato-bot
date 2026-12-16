//! The Today desk of the phone home: one card per helper (what it looked after, what needs a tap), the day's finished
//! work, and a close note. No AI. The functions here are pure (they take the facts as values); `service/today_flow.rs`
//! gathers the facts. The close note is built ONLY from counts and names the owner chose (helper, app, notebook, routine);
//! never from a job goal, a live card, a notification row or chat text.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::store::{self, StoreResult};

/// The note is frozen from 19:00 local.
pub const CLOSE_FROM_MINUTE: u32 = 19 * 60;
/// At most one rewrite of the day's file per ten minutes.
pub const TICK_MS: i64 = 10 * 60_000;
const KEEP_FILES: usize = 30;

#[derive(Debug, Clone, Default)]
pub struct WatchCount {
    pub app: String,
    pub woke: u32,
    pub dismissed: u32,
    pub asked: u32,
    pub worked: u32,
    pub ignored: u32,
}

#[derive(Debug, Clone, Default)]
pub struct HelperFacts {
    pub id: String,
    pub name: String,
    /// The first notebook title (Life on), else the first watched app, else "".
    pub area: String,
    pub at: i64,
    pub open_cards: u32,
    /// `watch::live::views` of this helper.
    pub cards: Vec<Value>,
    pub watches: Vec<WatchCount>,
    pub nano: u64,
    pub steps: u64,
    /// Jobs finished today: (goal as the brain wrote it, when). Phone rows only, never the note.
    pub jobs_done: Vec<(String, i64)>,
    /// Routines that ran today: (owner's title, when).
    pub ran: Vec<(String, i64)>,
}

fn has_rows(c: &Value) -> bool {
    c["dismissed"].is_null() && c["rows"].as_array().is_some_and(|r| !r.is_empty())
}

fn need_of(h: &HelperFacts) -> u32 {
    h.cards.iter().filter(|c| has_rows(c)).count() as u32 + h.open_cards
}

/// One card per helper: those that need you first (newest first), then the rest by last activity.
pub fn topics(facts: &[HelperFacts]) -> Vec<Value> {
    let mut rows: Vec<(u32, i64, Value)> = facts
        .iter()
        .map(|h| {
            let newest = h.cards.iter().filter(|c| c["dismissed"].is_null()).max_by_key(|c| c["updatedAt"].as_i64().unwrap_or(0));
            let at = h.cards.iter().filter_map(|c| c["updatedAt"].as_i64()).max().unwrap_or(0).max(h.at);
            let need = need_of(h);
            // shortcut: the line is the newest live card's headline only; an open ask's question is not read, upgrade when asks get their own field.
            let line = newest.and_then(|c| c["headline"].as_str()).filter(|s| !s.is_empty()).map(str::to_string);
            (need, at, json!({ "bot": h.id, "name": h.name, "area": h.area, "line": line, "need": need, "live": h.cards.iter().filter(|c| c["dismissed"].is_null()).count(), "quiet": need == 0, "at": at }))
        })
        .collect();
    rows.sort_by(|a, b| (b.0 > 0).cmp(&(a.0 > 0)).then(b.1.cmp(&a.1)));
    rows.into_iter().map(|r| r.2).collect()
}

/// A team's card: the owner-visible count only.
pub fn team_topic(room: &str, name: &str, unread: u32, at: i64) -> Value {
    json!({ "team": room, "name": name, "area": "", "line": null, "need": unread, "live": 0, "quiet": unread == 0, "at": at })
}

pub fn done(facts: &[HelperFacts]) -> Vec<Value> {
    let mut out: Vec<(i64, Value)> = Vec::new();
    for h in facts {
        for (goal, at) in &h.jobs_done {
            out.push((*at, json!({ "bot": h.id, "name": h.name, "text": goal, "at": at })));
        }
        for (title, at) in &h.ran {
            out.push((*at, json!({ "bot": h.id, "name": h.name, "text": title, "at": at })));
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.0));
    out.into_iter().map(|r| r.1).collect()
}

/// One line of the close note: a key the phone turns into words (`today.l.<k>`), and the numbers and owner-chosen names it fills in.
fn line(k: &str, args: Value) -> Value {
    json!({ "k": k, "a": args })
}

/// The close note. Only counts and owner-chosen names.
pub fn close_lines(facts: &[HelperFacts]) -> Vec<Value> {
    let mut out = Vec::new();
    let (mut nano, mut steps, mut need) = (0u64, 0u64, 0u32);
    for h in facts {
        for w in h.watches.iter().filter(|w| w.woke > 0) {
            let args = json!({ "name": h.name, "n": w.woke, "app": w.app, "asked": w.asked, "dropped": w.dismissed + w.ignored, "worked": w.worked });
            out.push(line(if w.worked > 0 { "looked_work" } else { "looked" }, args));
        }
        if !h.jobs_done.is_empty() {
            let n = h.jobs_done.len();
            out.push(line(if n == 1 { "job" } else { "jobs" }, json!({ "name": h.name, "n": n })));
        }
        for (title, _) in &h.ran {
            out.push(line("ran", json!({ "name": h.name, "title": title })));
        }
        nano += h.nano;
        steps += h.steps;
        need += need_of(h);
    }
    if nano > 0 || steps > 0 {
        out.push(line(if steps == 1 { "spent_one" } else { "spent" }, json!({ "usd": format!("{:.2}", nano as f64 / 1e9), "n": steps })));
    }
    out.push(match need {
        0 => line("wait0", json!({})),
        1 => line("wait1", json!({})),
        n => line("waitn", json!({ "n": n })),
    });
    out
}

// ---- the frozen day file ------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Close {
    pub day: String,
    /// Structured lines (see `close_lines`); an older file may hold plain strings.
    pub lines: Vec<Value>,
    pub summary: Option<String>,
    pub summary_asked: bool,
}

fn dir(root: &Path) -> PathBuf {
    root.join("today")
}

fn file(root: &Path, day: &str) -> PathBuf {
    dir(root).join(format!("{day}.json"))
}

pub fn save_close(root: &Path, close: &Close) -> StoreResult<()> {
    // The day becomes a file name: only a date shape is accepted.
    if close.day.len() != 10 || !close.day.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return Ok(());
    }
    let _ = std::fs::create_dir_all(dir(root));
    store::write_json(&file(root, &close.day), close, "today file")?;
    let mut names: Vec<String> = std::fs::read_dir(dir(root)).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".json")).collect();
    names.sort();
    while names.len() > KEEP_FILES {
        let _ = std::fs::remove_file(dir(root).join(names.remove(0)));
    }
    Ok(())
}

pub fn read_close(root: &Path, day: &str) -> Option<Close> {
    if day.len() != 10 || !day.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return None;
    }
    store::read_json::<Close>(&file(root, day), "today file").ok().flatten()
}

fn yesterday(day: &str) -> Option<String> {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    Some(d.pred_opt()?.format("%Y-%m-%d").to_string())
}

/// After 19:00: today's file (if it was written yet); before: yesterday's; else none. Only reads.
pub fn load_close(root: &Path, day: &str, minute: u32) -> Option<Close> {
    if minute >= CLOSE_FROM_MINUTE {
        read_close(root, day)
    } else {
        read_close(root, &yesterday(day)?)
    }
}

// ---- jobs finished today ------------------------------------------------------------------------------------------
// A bot has one job file, so a finished job is noted here when it finishes (`jobs::finish`): every job of the day counts.

const MAX_JOBS_NOTED: usize = 50;

fn jobs_file(root: &Path, day: &str) -> PathBuf {
    root.join("today-jobs").join(format!("{day}.json"))
}

pub fn note_job(root: &Path, bot: &str, goal: &str, now: i64) {
    let day = super::watch::local_now(now).0;
    let mut list = jobs_of(root, &day);
    list.push(json!({ "bot": bot, "goal": goal, "at": now }));
    let skip = list.len().saturating_sub(MAX_JOBS_NOTED);
    let list: Vec<Value> = list.into_iter().skip(skip).collect();
    let _ = std::fs::create_dir_all(root.join("today-jobs"));
    let _ = store::write_json(&jobs_file(root, &day), &list, "today jobs");
    let mut names: Vec<String> = std::fs::read_dir(root.join("today-jobs")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    names.sort();
    while names.len() > KEEP_FILES {
        let _ = std::fs::remove_file(root.join("today-jobs").join(names.remove(0)));
    }
}

/// The jobs finished on a day: `{ bot, goal, at }`.
pub fn jobs_of(root: &Path, day: &str) -> Vec<Value> {
    store::read_json::<Vec<Value>>(&jobs_file(root, day), "today jobs").ok().flatten().unwrap_or_default()
}

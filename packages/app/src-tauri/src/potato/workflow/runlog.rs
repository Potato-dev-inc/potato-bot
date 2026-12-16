//! One run = one append-only markdown file, `<folder>/runs/<run-id>.md`. The state of the run is only ever rebuilt by
//! replaying it. No JSON. Format:
//!
//! ```text
//! ---
//! workflow: New order or question
//! folder: new-order-or-question
//! version: 3
//! hash: <sha256 of workflow.md>
//! started: 1700000000000
//! start: watch Shopee Seller
//! ---
//! - 1700000000100 step from: 0 | to: 2 | label: Question | node: What is it | next: Draft a reply
//! - 1700000000200 fill slot: the notification
//! > text, one line per line, each starting with "> "
//! ```
//!
//! Only lines that start with `- ` are events. Slot text and outside text go on `> ` lines, so text can never fake an event.
//! A last line without its newline (a write that was cut off) is ignored. Node numbers are the order of the headings in the
//! workflow the run was started with; names are kept in the line for people to read and are never used to look anything up.
use super::step::Counts;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const KEEP_RUNS: usize = 50;
pub const MAX_SLOT_CHARS: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Waiting,
    NeedsYou,
    Done,
    Stopped,
    Failed,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Waiting => "waiting",
            State::NeedsYou => "needs you",
            State::Done => "done",
            State::Stopped => "stopped",
            State::Failed => "failed",
        }
    }
    pub fn finished(self) -> bool {
        matches!(self, State::Done | State::Stopped | State::Failed)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub workflow: String,
    pub folder: String,
    pub version: u32,
    pub hash: String,
    pub started_ms: i64,
    pub start: String,
    /// The run that called this one (a `call` node), and how deep this run is.
    pub parent: Option<String>,
    pub depth: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTurn {
    pub node: usize,
    pub token: String,
    pub since_ms: i64,
    /// When the brain actually began the step (it may wait behind another turn of the bot first).
    pub begun_ms: Option<i64>,
    /// What the bot had spent today (nano-dollars) when the turn began.
    pub base_nano: u64,
    /// `work` for a node's own job, `send` for the one turn that sends an approved text.
    pub kind: String,
}

/// The gate (a card) a run waits at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    pub card: String,
    pub node: usize,
    /// `ask`, `send` or `limit`.
    pub kind: String,
    /// For a send: sha256 of the text the card shows.
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRow {
    pub from: usize,
    pub to: usize,
    pub label: String,
    pub from_name: String,
    pub to_name: String,
    pub at_ms: i64,
}

#[derive(Clone, Debug)]
pub struct RunState {
    pub meta: Meta,
    pub at: usize,
    pub state: State,
    pub turn: Option<OpenTurn>,
    pub card: Option<Gate>,
    pub wait_until: Option<i64>,
    pub child: Option<String>,
    pub counts: Counts,
    pub ai_calls: u32,
    pub cents: u32,
    /// Seconds the bot used its computer.
    pub secs: u32,
    pub nodes: u32,
    /// After a limit card was answered "one more step": the node count at which the limits are not asked once.
    pub free_at: Option<u32>,
    pub sheet: BTreeMap<String, String>,
    pub steps: Vec<StepRow>,
    pub ended: Option<(String, String)>,
    pub last_ms: i64,
}

/// A value that fits on one line and cannot break the ` | ` field split (no `|` survives, so cleaning twice cannot make one).
pub fn clean(s: &str) -> String {
    s.replace(['\n', '\r'], " ").replace('|', "/")
}

pub fn head(meta: &Meta) -> String {
    let mut s = format!(
        "---\nworkflow: {}\nfolder: {}\nversion: {}\nhash: {}\nstarted: {}\nstart: {}\n",
        clean(&meta.workflow), clean(&meta.folder), meta.version, meta.hash, meta.started_ms, clean(&meta.start)
    );
    if let Some(p) = &meta.parent {
        s.push_str(&format!("parent: {}\ndepth: {}\n", clean(p), meta.depth));
    }
    s.push_str("---\n");
    s
}

pub fn event(ms: i64, kind: &str, fields: &[(&str, String)]) -> String {
    let f: Vec<String> = fields.iter().map(|(k, v)| format!("{k}: {}", clean(v))).collect();
    if f.is_empty() { format!("- {ms} {kind}\n") } else { format!("- {ms} {kind} {}\n", f.join(" | ")) }
}

/// A `fill` event with its text on `> ` lines.
pub fn fill(ms: i64, slot: &str, text: &str) -> String {
    let text: String = text.chars().take(MAX_SLOT_CHARS).collect();
    let mut s = event(ms, "fill", &[("slot", slot.to_string())]);
    for l in text.lines() {
        s.push_str("> ");
        s.push_str(l);
        s.push('\n');
    }
    if text.is_empty() {
        s.push_str("> \n");
    }
    s
}

fn fields(rest: &str) -> HashMap<&str, &str> {
    rest.split(" | ").filter_map(|p| p.split_once(": ")).collect()
}

fn num<T: std::str::FromStr + Default>(f: &HashMap<&str, &str>, k: &str) -> T {
    f.get(k).and_then(|v| v.parse().ok()).unwrap_or_default()
}

/// Rebuilds the state of a run. Never panics on bad text: unknown or broken lines are skipped.
pub fn replay(text: &str) -> Option<RunState> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if !text.ends_with('\n') {
        lines.pop(); // a last line that was cut off
    }
    let mut it = lines.into_iter();
    if it.next()? != "---" {
        return None;
    }
    let mut m = Meta::default();
    for l in it.by_ref() {
        if l == "---" {
            break;
        }
        let Some((k, v)) = l.split_once(": ") else { continue };
        match k {
            "workflow" => m.workflow = v.into(),
            "folder" => m.folder = v.into(),
            "version" => m.version = v.parse().unwrap_or(0),
            "hash" => m.hash = v.into(),
            "started" => m.started_ms = v.parse().unwrap_or(0),
            "start" => m.start = v.into(),
            "parent" => m.parent = Some(v.into()),
            "depth" => m.depth = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    let mut s = RunState {
        last_ms: m.started_ms,
        meta: m,
        at: 0,
        state: State::Running,
        turn: None,
        card: None,
        wait_until: None,
        child: None,
        counts: Counts::new(),
        ai_calls: 0,
        cents: 0,
        secs: 0,
        nodes: 0,
        free_at: None,
        sheet: BTreeMap::new(),
        steps: Vec::new(),
        ended: None,
        // (slot, text so far)
    };
    let mut open_fill: Option<(String, Vec<String>)> = None;
    let flush = |s: &mut RunState, f: &mut Option<(String, Vec<String>)>| {
        if let Some((slot, t)) = f.take() {
            s.sheet.insert(slot, t.join("\n"));
        }
    };
    for l in it {
        if let Some(t) = l.strip_prefix("> ").or((l == ">").then_some("")) {
            if let Some((_, buf)) = open_fill.as_mut() {
                buf.push(t.to_string());
            }
            continue;
        }
        let Some(ev) = l.strip_prefix("- ") else { continue };
        flush(&mut s, &mut open_fill);
        if s.ended.is_some() {
            continue; // nothing counts after the end
        }
        let Some((ms, rest)) = ev.split_once(' ') else { continue };
        let Ok(ms) = ms.parse::<i64>() else { continue };
        s.last_ms = ms;
        let (kind, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let f = fields(rest);
        match kind {
            "step" => {
                let (from, to): (usize, usize) = (num(&f, "from"), num(&f, "to"));
                if f.contains_key("arrow") && f.contains_key("n") {
                    s.counts.insert((from, num(&f, "arrow")), num(&f, "n"));
                }
                s.steps.push(StepRow {
                    from,
                    to,
                    label: f.get("label").unwrap_or(&"").to_string(),
                    from_name: f.get("node").unwrap_or(&"").to_string(),
                    to_name: f.get("next").unwrap_or(&"").to_string(),
                    at_ms: ms,
                });
                s.at = to;
                s.nodes += 1;
                (s.turn, s.card, s.wait_until, s.child, s.state) = (None, None, None, None, State::Running);
            }
            "turn" => {
                s.turn = Some(OpenTurn {
                    node: num(&f, "node"),
                    token: f.get("token").unwrap_or(&"").to_string(),
                    since_ms: ms,
                    begun_ms: None,
                    base_nano: num(&f, "base"),
                    kind: f.get("kind").unwrap_or(&"work").to_string(),
                });
                s.state = State::Running;
            }
            "begun" => {
                if let Some(t) = s.turn.as_mut() {
                    t.begun_ms.get_or_insert(ms);
                }
            }
            "ask" => {
                s.card = Some(Gate {
                    card: f.get("card").unwrap_or(&"").to_string(),
                    node: num(&f, "node"),
                    kind: f.get("kind").unwrap_or(&"ask").to_string(),
                    hash: f.get("hash").unwrap_or(&"").to_string(),
                });
                (s.turn, s.state) = (None, State::NeedsYou);
            }
            "wait" => {
                s.wait_until = Some(num(&f, "until"));
                s.state = State::Waiting;
            }
            "call" => {
                s.child = Some(f.get("child").unwrap_or(&"").to_string());
                s.state = State::Waiting;
            }
            "cost" => {
                s.ai_calls += num::<u32>(&f, "ai");
                s.cents += num::<u32>(&f, "cents");
                s.secs += num::<u32>(&f, "secs");
                s.nodes += num::<u32>(&f, "nodes");
            }
            "grant" => {
                s.free_at = Some(s.nodes);
                (s.card, s.state) = (None, State::Running);
            }
            "fill" => open_fill = Some((f.get("slot").unwrap_or(&"").to_string(), Vec::new())),
            "end" => {
                let how = f.get("how").unwrap_or(&"stopped").to_string();
                s.state = match how.as_str() {
                    "done" => State::Done,
                    "failed" => State::Failed,
                    _ => State::Stopped,
                };
                s.ended = Some((how, f.get("why").unwrap_or(&"").to_string()));
                (s.turn, s.card, s.wait_until, s.child) = (None, None, None, None);
            }
            _ => {}
        }
    }
    flush(&mut s, &mut open_fill);
    Some(s)
}

// ---- files -----------------------------------------------------------------------------------------------------------

pub fn runs_dir(workflow_dir: &Path) -> PathBuf {
    workflow_dir.join("runs")
}

pub fn new_id(now_ms: i64) -> String {
    format!("r-{now_ms:013}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6])
}

pub fn id_ok(id: &str) -> bool {
    id.len() <= 40 && id.starts_with("r-") && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn path(workflow_dir: &Path, id: &str) -> Option<PathBuf> {
    id_ok(id).then(|| runs_dir(workflow_dir).join(format!("{id}.md")))
}

/// Starts the file: the head, written once.
pub fn create(workflow_dir: &Path, id: &str, meta: &Meta) -> std::io::Result<()> {
    fs::create_dir_all(runs_dir(workflow_dir))?;
    let p = path(workflow_dir, id).ok_or_else(|| std::io::Error::other("bad run id"))?;
    fs::OpenOptions::new().write(true).create_new(true).open(p)?.write_all(head(meta).as_bytes())
}

/// Adds lines in ONE write, so a crash leaves a whole line or a cut one (which the reader ignores).
pub fn append(workflow_dir: &Path, id: &str, text: &str) -> std::io::Result<()> {
    let p = path(workflow_dir, id).ok_or_else(|| std::io::Error::other("bad run id"))?;
    fs::OpenOptions::new().append(true).open(p)?.write_all(text.as_bytes())
}

pub fn read(workflow_dir: &Path, id: &str) -> Option<RunState> {
    replay(&fs::read_to_string(path(workflow_dir, id)?).ok()?)
}

pub fn raw(workflow_dir: &Path, id: &str) -> Option<String> {
    fs::read_to_string(path(workflow_dir, id)?).ok()
}

/// Run ids of one workflow, oldest first.
pub fn ids(workflow_dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(runs_dir(workflow_dir))
        .map(|r| r.filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).filter_map(|n| n.strip_suffix(".md").map(String::from)).filter(|n| id_ok(n)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Keeps the last `KEEP_RUNS` runs; older ones are deleted only when finished and started more than a day ago (the runs-a-day
/// limit counts the files of the last day, so those must stay).
pub fn prune(workflow_dir: &Path, now_ms: i64) {
    let all = ids(workflow_dir);
    if all.len() <= KEEP_RUNS {
        return;
    }
    for id in &all[..all.len() - KEEP_RUNS] {
        if read(workflow_dir, id).is_none_or(|s| s.state.finished() && now_ms - s.meta.started_ms >= 86_400_000) {
            let _ = path(workflow_dir, id).map(fs::remove_file);
        }
    }
}

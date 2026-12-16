//! workflow.md: strict parser, pre-run checks, practice runner and folder loader.
//! Pure data and logic. No UI, no I/O beyond `load`, and nothing here can send, pay or open a site.
//! Node kinds, arrows, sites, limits and rules come ONLY from the parsed fixed lines and
//! front-matter. Hint text (free text under a node) is data and is never read for structure.

// Not wired into running bots yet, so the public API has no caller outside the tests.
#![allow(dead_code, unused_imports)]

pub mod files;
pub mod live;
mod check;
mod load;
pub mod runlog;
pub mod view;
mod parse;
mod run;
pub mod step;
pub mod graph;
pub mod write;

pub(crate) use check::until_secs;
pub use check::{time_start, validate, validate_calls, TimeStart, CAPS};
pub use load::{load_template, load_workflow_dir, text_hash, Loaded, Sample};
pub use parse::parse;
pub use run::{practice, Coverage, Outcome, PracticeRun, Report, RunTrace};

#[cfg(test)]
mod graph_tests;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod write_tests;
#[cfg(test)]
mod runlog_tests;
#[cfg(test)]
mod tests;

/// The brain's two workflow tools: `workflow_step` (inside a workflow step only) and `workflow_save` (the owner's chat only).
pub const TOOL_NAMES: [&str; 2] = ["workflow_step", "workflow_save"];

pub fn is_tool(name: &str) -> bool {
    TOOL_NAMES.contains(&name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Decide,
    Job,
    Check,
    Ask,
    Wait,
    Computer,
    Send,
    Call,
    Done,
}

impl Kind {
    const ALL: [(&'static str, Kind); 9] = [
        ("decide", Kind::Decide),
        ("job", Kind::Job),
        ("check", Kind::Check),
        ("ask", Kind::Ask),
        ("wait", Kind::Wait),
        ("computer", Kind::Computer),
        ("send", Kind::Send),
        ("call", Kind::Call),
        ("done", Kind::Done),
    ];
    pub fn from_name(s: &str) -> Option<Kind> {
        Self::ALL.iter().find(|(n, _)| *n == s).map(|(_, k)| *k)
    }
    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(_, k)| *k == self).map(|(n, _)| *n).unwrap_or("")
    }
}

/// "(at most N, then -> Target)": the counted arrow is taken N times, then `then` is taken instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loop {
    pub max: u32,
    pub then: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrow {
    pub line: usize,
    pub label: String,
    pub target: String,
    pub limit: Option<Loop>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub line: usize,
    pub name: String,
    pub kind: Kind,
    pub who: Option<String>,
    pub until: Option<String>,
    pub calls: Option<String>,
    pub reads: Vec<String>,
    pub fills: Vec<String>,
    pub arrows: Vec<Arrow>,
    /// Free text for the helper. Data only.
    pub hint: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    pub runs_per_day: Option<u32>,
    pub nodes_per_run: Option<u32>,
    pub ai_calls_per_run: Option<u32>,
    pub computer_minutes_per_run: Option<u32>,
    /// Optional; the app cap applies when it is not written.
    pub cents_per_run: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub skipped_check_fails: bool,
    pub post_once: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workflow {
    pub name: String,
    pub version: u32,
    pub starts: Vec<String>,
    pub sites: Vec<String>,
    pub limits: Limits,
    pub rules: Rules,
    /// Front-matter line numbers, for check errors.
    pub starts_line: usize,
    pub sites_line: usize,
    pub limits_line: usize,
    /// The first node is where a run begins.
    pub nodes: Vec<Node>,
}

impl Workflow {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

/// An error or check failure. `line` is 1-based; 0 means the whole file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WfError {
    pub line: usize,
    pub msg: String,
}

impl std::fmt::Display for WfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.msg)
        } else {
            write!(f, "line {}: {}", self.line, self.msg)
        }
    }
}

pub(crate) fn err(line: usize, msg: impl Into<String>) -> WfError {
    WfError { line, msg: msg.into() }
}

/// The closest known word within edit distance 2, for "Did you mean ...?". Shown, never applied.
pub(crate) fn suggest(word: &str, options: &[&str]) -> String {
    fn dist(a: &str, b: &str) -> usize {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut cur = vec![i];
            for j in 1..=b.len() {
                let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
                cur.push(sub.min(prev[j] + 1).min(cur[j - 1] + 1));
            }
            prev = cur;
        }
        prev[b.len()]
    }
    options
        .iter()
        .map(|o| (dist(word, o), o))
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, o)| format!(" Did you mean '{o}'?"))
        .unwrap_or_default()
}

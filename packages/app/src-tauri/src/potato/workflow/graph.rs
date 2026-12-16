//! The canvas's view of a workflow: the parsed file as plain data, and back. Rust's `parse` is the only reader of workflow.md;
//! the canvas never parses text. An edited graph becomes text with `write`, and that text is parsed and checked again before
//! anything is saved, so the canvas cannot set anything the file cannot.
use super::write::write;
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct FrontDto {
    pub name: String,
    pub version: u32,
    pub starts: Vec<String>,
    pub sites: Vec<String>,
    pub runs_per_day: Option<u32>,
    pub nodes_per_run: Option<u32>,
    pub ai_calls_per_run: Option<u32>,
    pub computer_minutes_per_run: Option<u32>,
    pub cents_per_run: Option<u32>,
    pub skipped_check_fails: bool,
    pub post_once: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LimitDto {
    pub max: u32,
    pub then: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArrowDto {
    pub label: String,
    pub target: String,
    #[serde(default)]
    pub limit: Option<LimitDto>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NodeDto {
    pub name: String,
    pub kind: String,
    pub who: Option<String>,
    pub until: Option<String>,
    pub calls: Option<String>,
    pub reads: Vec<String>,
    pub fills: Vec<String>,
    pub hint: String,
    pub arrows: Vec<ArrowDto>,
}

impl Default for NodeDto {
    fn default() -> Self {
        NodeDto { name: String::new(), kind: String::new(), who: None, until: None, calls: None, reads: vec![], fills: vec![], hint: String::new(), arrows: vec![] }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphDto {
    pub front: FrontDto,
    pub nodes: Vec<NodeDto>,
}

/// A problem with the node it belongs to (when it has one), in plain words.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct GraphError {
    pub line: usize,
    pub node: Option<String>,
    pub msg: String,
}

pub fn to_dto(wf: &Workflow) -> GraphDto {
    GraphDto {
        front: FrontDto {
            name: wf.name.clone(),
            version: wf.version,
            starts: wf.starts.clone(),
            sites: wf.sites.clone(),
            runs_per_day: wf.limits.runs_per_day,
            nodes_per_run: wf.limits.nodes_per_run,
            ai_calls_per_run: wf.limits.ai_calls_per_run,
            computer_minutes_per_run: wf.limits.computer_minutes_per_run,
            cents_per_run: wf.limits.cents_per_run,
            skipped_check_fails: wf.rules.skipped_check_fails,
            post_once: wf.rules.post_once,
        },
        nodes: wf
            .nodes
            .iter()
            .map(|n| NodeDto {
                name: n.name.clone(),
                kind: n.kind.name().into(),
                who: n.who.clone(),
                until: n.until.clone(),
                calls: n.calls.clone(),
                reads: n.reads.clone(),
                fills: n.fills.clone(),
                hint: n.hint.clone(),
                arrows: n.arrows.iter().map(|a| ArrowDto { label: a.label.clone(), target: a.target.clone(), limit: a.limit.as_ref().map(|l| LimitDto { max: l.max, then: l.then.clone() }) }).collect(),
            })
            .collect(),
    }
}

fn plain_err(node: Option<&str>, msg: String) -> GraphError {
    GraphError { line: 0, node: node.map(String::from), msg }
}

/// The graph as text. Unknown kinds and unwritable words are errors; nothing is guessed. The text is NOT yet checked: run it
/// through `files::check_text` (parse, `validate`, `validate_calls`).
pub fn to_text(g: &GraphDto) -> Result<String, Vec<GraphError>> {
    let mut errs = Vec::new();
    let mut nodes = Vec::new();
    for n in &g.nodes {
        let Some(kind) = Kind::from_name(&n.kind) else {
            errs.push(plain_err(Some(&n.name), format!("'{}' is not a kind of step.", n.kind)));
            continue;
        };
        nodes.push(Node {
            line: 0,
            name: n.name.clone(),
            kind,
            who: n.who.clone(),
            until: n.until.clone(),
            calls: n.calls.clone(),
            reads: n.reads.clone(),
            fills: n.fills.clone(),
            arrows: n.arrows.iter().map(|a| Arrow { line: 0, label: a.label.clone(), target: a.target.clone(), limit: a.limit.as_ref().map(|l| Loop { max: l.max, then: l.then.clone() }) }).collect(),
            hint: n.hint.clone(),
        });
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    let f = &g.front;
    let wf = Workflow {
        name: f.name.clone(),
        version: f.version.max(1),
        starts: f.starts.clone(),
        sites: f.sites.clone(),
        limits: Limits { runs_per_day: f.runs_per_day, nodes_per_run: f.nodes_per_run, ai_calls_per_run: f.ai_calls_per_run, computer_minutes_per_run: f.computer_minutes_per_run, cents_per_run: f.cents_per_run },
        rules: Rules { skipped_check_fails: f.skipped_check_fails, post_once: f.post_once },
        starts_line: 0,
        sites_line: 0,
        limits_line: 0,
        nodes,
    };
    let text = write(&wf).map_err(|m| vec![plain_err(None, m)])?;
    // The rule that holds for every field: if the text parses, it must give back exactly the graph that was sent (hints trimmed).
    // A text that does not parse is left to the checks, which name the problem.
    if let Ok(back) = super::parse(&text) {
        let mut want = g.clone();
        want.front.version = want.front.version.max(1);
        want.nodes.iter_mut().for_each(|n| n.hint = n.hint.trim().to_string());
        if to_dto(&back) != want {
            return Err(vec![plain_err(None, "That drawing would not read back the same from the file, so it was not saved.".into())]);
        }
    }
    Ok(text)
}

/// The name of the node whose `## ` heading is at or above `line` (1-based) of `text`.
pub fn node_of(text: &str, line: usize) -> Option<String> {
    text.lines().take(line).collect::<Vec<_>>().iter().rev().find_map(|l| l.strip_prefix("## ")).map(|n| n.trim().to_string())
}

pub fn attach(text: &str, errs: &[WfError]) -> Vec<GraphError> {
    errs.iter().map(|e| GraphError { line: e.line, node: if e.line == 0 { None } else { node_of(text, e.line) }, msg: e.msg.clone() }).collect()
}

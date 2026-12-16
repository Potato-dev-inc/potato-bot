//! Practice runner: walks the graph with fake data. It performs nothing: no send, no pay, no site.
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct PracticeRun {
    /// A FAKE sample notification (only recorded in the trace).
    pub notification: String,
    /// Scripted answers by node name, used in order. Node arrow labels only.
    pub answers: HashMap<String, Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Stopped at a gate or decide with no scripted answer, or a node failed with no fail arrow.
    NeedsAnswer(String),
    /// A scripted answer that is not one of the node's arrow labels.
    BadAnswer { node: String, answer: String },
    /// Hit the `nodes a run` limit.
    Capped,
}

#[derive(Clone, Debug)]
pub struct RunTrace {
    pub notification: String,
    /// (node, label taken)
    pub steps: Vec<(String, String)>,
    /// Send nodes reached: "would send", never sent.
    pub would_send: Vec<String>,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub tried: usize,
    pub total: usize,
    pub untried: Vec<String>,
}

impl Coverage {
    pub fn summary(&self) -> String {
        format!("{} of {} arrows tried", self.tried, self.total)
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub runs: Vec<RunTrace>,
    pub coverage: Coverage,
}

/// (node, arrow, after_limit)
type Key = (usize, usize, bool);

pub fn practice(wf: &Workflow, runs: &[PracticeRun]) -> Result<Report, Vec<WfError>> {
    let problems = validate(wf);
    if !problems.is_empty() {
        return Err(problems);
    }
    let cap = wf.limits.nodes_per_run.unwrap_or(CAPS.nodes_per_run) as usize;
    let mut tried: HashSet<Key> = HashSet::new();
    let mut traces = Vec::new();
    for r in runs {
        let mut answers = r.answers.clone();
        let mut counts = step::Counts::new();
        let (mut cur, mut steps, mut would_send) = (0usize, Vec::new(), Vec::new());
        let outcome = loop {
            let n = &wf.nodes[cur];
            if n.kind == Kind::Done {
                break Outcome::Done;
            }
            if steps.len() >= cap {
                break Outcome::Capped;
            }
            if n.kind == Kind::Send {
                would_send.push(n.name.clone());
            }
            let scripted = answers.get_mut(&n.name).filter(|q| !q.is_empty()).map(|q| q.remove(0));
            let default = match n.kind {
                Kind::Job | Kind::Computer | Kind::Call => "done",
                Kind::Check => "pass",
                Kind::Send => "sent",
                Kind::Wait => "happened",
                _ => "",
            };
            let label = match scripted {
                Some(a) if n.arrows.iter().any(|x| x.label == a) => a,
                Some(a) if n.kind == Kind::Decide => {
                    let _ = a; // anything else goes down "none of these"
                    "none of these".to_string()
                }
                Some(a) if matches!(a.as_str(), "could not" | "fail") => break Outcome::NeedsAnswer(n.name.clone()),
                Some(answer) => break Outcome::BadAnswer { node: n.name.clone(), answer },
                None if n.arrows.iter().any(|x| x.label == default) => default.to_string(),
                None => break Outcome::NeedsAnswer(n.name.clone()),
            };
            let Some(nx) = step::next(wf, cur, &label, &mut counts) else {
                break Outcome::NeedsAnswer(n.name.clone());
            };
            tried.insert((cur, nx.arrow, nx.after_limit));
            steps.push((n.name.clone(), nx.label));
            cur = nx.target;
        };
        traces.push(RunTrace { notification: r.notification.clone(), steps, would_send, outcome });
    }
    let mut total = 0;
    let mut untried = Vec::new();
    for (ni, n) in wf.nodes.iter().enumerate() {
        for (ai, a) in n.arrows.iter().enumerate() {
            total += 1;
            if !tried.contains(&(ni, ai, false)) {
                untried.push(format!("{} -> {}: {}", n.name, a.label, a.target));
            }
            if let Some(lp) = &a.limit {
                total += 1;
                if !tried.contains(&(ni, ai, true)) {
                    untried.push(format!("{} -> {}: after {} tries -> {}", n.name, a.label, lp.max, lp.then));
                }
            }
        }
    }
    let coverage = Coverage { tried: total - untried.len(), total, untried };
    Ok(Report { runs: traces, coverage })
}

//! One engine for practice and live runs: take the arrow named `label` out of node `cur`.
use super::*;
use std::collections::HashMap;

/// Loop counters of one run: (node, arrow) -> times taken.
pub type Counts = HashMap<(usize, usize), u32>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    /// Index of the arrow taken (in `nodes[cur].arrows`).
    pub arrow: usize,
    /// Index of the node the run moves to.
    pub target: usize,
    pub label: String,
    /// The loop was used up, so the after-the-limit arrow was taken instead.
    pub after_limit: bool,
}

/// None when the node has no arrow with that label. Counts a loop arrow, and takes the after-the-limit
/// target once the counter reached its max. Nothing else can change a counter.
pub fn next(wf: &Workflow, cur: usize, label: &str, counts: &mut Counts) -> Option<Next> {
    let ai = wf.nodes[cur].arrows.iter().position(|a| a.label == label)?;
    let a = &wf.nodes[cur].arrows[ai];
    let (target, after_limit) = match &a.limit {
        Some(lp) if *counts.get(&(cur, ai)).unwrap_or(&0) >= lp.max => (&lp.then, true),
        Some(_) => {
            *counts.entry((cur, ai)).or_default() += 1;
            (&a.target, false)
        }
        None => (&a.target, false),
    };
    Some(Next { arrow: ai, target: wf.index(target)?, label: a.label.clone(), after_limit })
}

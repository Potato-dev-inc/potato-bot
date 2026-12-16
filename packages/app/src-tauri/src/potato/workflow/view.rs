//! What the screens show about a run and about the workflow list. Built from the run log (`replay`) and the parsed workflow,
//! never from template text read as instructions: the node names are shown as plain labels.
use super::files::{self, summary};
use super::runlog;
use super::*;
use serde_json::{json, Value};
use std::path::Path;

fn mark(k: Kind) -> &'static str {
    match k {
        Kind::Decide | Kind::Job | Kind::Check => "AI",
        Kind::Computer => "computer",
        _ => "no AI",
    }
}

/// `{name, state, steps, current, next, loops, cost}`. The card, when a gate is open, is read from the bot's cards file, so the
/// real text on a Send card is the app's own copy.
pub fn run_view(root: &Path, bot: &str, folder: &str, id: &str) -> Option<Value> {
    let dir = files::dir(root, bot, folder)?;
    let st = runlog::read(&dir, id)?;
    let entry = files::read(root, bot, folder);
    let wf = entry.loaded.as_ref().filter(|l| l.hash == st.meta.hash).map(|l| &l.workflow);
    let node = wf.and_then(|w| w.nodes.get(st.at));
    let name_at = |i: usize| wf.and_then(|w| w.nodes.get(i)).map(|n| n.name.clone()).or_else(|| st.steps.iter().find(|r| r.to == i).map(|r| r.to_name.clone())).unwrap_or_default();
    let steps: Vec<Value> = st
        .steps
        .iter()
        .map(|r| json!({ "node": r.from_name, "label": r.label, "at": r.at_ms, "cost": wf.and_then(|w| w.nodes.get(r.from)).map_or("", |n| mark(n.kind)) }))
        .collect();
    let card = st.card.as_ref().and_then(|g| crate::potato::cards::find(root, bot, &g.card)).map(|c| json!({ "id": c.id, "text": c.action, "why": c.why, "choices": c.choices, "kind": st.card.as_ref().map_or("", |g| g.kind.as_str()) }));
    let next: Vec<String> = if st.state.finished() { Vec::new() } else { node.map(|n| n.arrows.iter().take(3).map(|a| a.target.clone()).collect()).unwrap_or_default() };
    let loops: Vec<Value> = wf
        .map(|w| {
            w.nodes
                .iter()
                .enumerate()
                .flat_map(|(ni, n)| n.arrows.iter().enumerate().filter_map(move |(ai, a)| a.limit.as_ref().map(|l| (ni, ai, n, l))))
                .map(|(ni, ai, n, l)| json!({ "node": n.name, "used": st.counts.get(&(ni, ai)).copied().unwrap_or(0), "max": l.max }))
                .collect()
        })
        .unwrap_or_default();
    Some(json!({
        "id": id,
        "folder": folder,
        "name": st.meta.workflow,
        "state": st.state.word(),
        "startedMs": st.meta.started_ms,
        "start": st.meta.start,
        "steps": steps,
        "current": if st.state.finished() { Value::Null } else { json!({ "node": name_at(st.at), "kind": node.map_or("", |n| n.kind.name()), "card": card, "waitUntilMs": st.wait_until }) },
        "next": next,
        "loops": loops,
        "cost": { "ai": st.ai_calls, "cents": st.cents, "minutes": st.secs / 60 },
        "ended": st.ended.as_ref().map(|(how, why)| json!({ "how": how, "why": why })),
    }))
}

/// Newest first, at most `limit` rows of one bot's runs (all its workflows).
pub fn runs_list(root: &Path, bot: &str, limit: usize) -> Vec<Value> {
    let mut rows: Vec<(String, Value)> = Vec::new();
    for e in files::list(root, bot) {
        let Some(dir) = files::dir(root, bot, &e.folder) else { continue };
        for id in runlog::ids(&dir) {
            if let Some(v) = run_view(root, bot, &e.folder, &id) {
                rows.push((id, v));
            }
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    rows.into_iter().take(limit).map(|r| r.1).collect()
}

/// The workflow rows of one bot: name, flags the person must see before switching on, switch state, errors.
pub fn list_view(root: &Path, bot: &str) -> Vec<Value> {
    files::list(root, bot)
        .into_iter()
        .map(|e| {
            let s = e.loaded.as_ref().map(|l| summary(&l.workflow));
            let running = files::dir(root, bot, &e.folder).map_or(0, |d| runlog::ids(&d).iter().filter(|id| runlog::read(&d, id).is_some_and(|r| !r.state.finished())).count());
            json!({
                "folder": e.folder,
                "hash": e.loaded.as_ref().map(|l| l.hash.clone()),
                "name": e.loaded.as_ref().map_or(e.folder.clone(), |l| l.workflow.name.clone()),
                "on": e.on,
                "live": e.live,
                "changed": e.on && !e.live,
                "from": e.from,
                "practiced": e.practiced,
                "nodes": s.as_ref().map(|s| s.nodes),
                "sends": s.as_ref().map(|s| s.sends),
                "sites": s.as_ref().map(|s| s.sites.clone()),
                "calls": s.as_ref().map(|s| s.calls.clone()),
                "starts": s.as_ref().map(|s| s.starts.clone()),
                "running": running,
                "errors": e.errors.iter().map(|x| x.to_string()).collect::<Vec<_>>(),
            })
        })
        .collect()
}

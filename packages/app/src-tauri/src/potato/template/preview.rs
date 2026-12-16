//! What the person reads before anything is made. Built ONLY from parsed data: the helper file and the workflows go through the
//! strict parsers, and every sentence here is made by this code from a node's kind, name and fixed lines. The seller's own words
//! (`about`) are shown apart, as "The seller says". Counts and flags are computed here and never read from the file, so a seller
//! who writes "never asks" or "safe" changes nothing.
use serde::Serialize;

use super::helper::{parse_helper, HelperDoc};
use super::pack::{self, sha256};
use super::sign::{self, Seller};
use super::{Files, SELLER_NOTE};
use crate::potato::workflow::{parse, validate, validate_calls, Kind, Workflow};

pub const MONEY_LINE: &str = "No step can pay. Sending always waits for your tap.";

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct StepView {
    pub name: String,
    /// "Computer: Open the order", "Send: Send reply - waits for your tap".
    pub text: String,
    pub flags: Vec<&'static str>,
    pub arrows: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct WorkflowView {
    pub folder: String,
    pub name: String,
    pub starts: Vec<String>,
    pub sites: Vec<String>,
    pub limits: Vec<String>,
    pub steps: Vec<StepView>,
    pub sends: usize,
    pub calls: Vec<String>,
    pub samples: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct WatchView {
    /// The seller's own label for it. The REAL app is `package`; show that first.
    pub app: String,
    pub package: String,
    pub words: Vec<String>,
    pub per_day: u32,
    /// The standing orders the seller wrote for this watch (data, shown in full).
    pub orders: String,
    /// Reads the notifications of an app on the person's phone: always new for a new helper.
    pub flag: &'static str,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub watches: usize,
    pub notebooks: usize,
    pub workflows: usize,
    pub steps: usize,
    pub sends: usize,
    pub sites: usize,
    pub calls: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Preview {
    pub id: String,
    pub version: u32,
    pub name: String,
    pub language: String,
    pub voice: String,
    pub seller: String,
    pub seller_key: String,
    pub seller_note: &'static str,
    /// sha256 of these files as a pack: what the person saw. Install needs it back.
    pub hash: String,
    /// The seller's own words. Shown apart, never used to build anything above.
    pub seller_says: String,
    pub watches: Vec<WatchView>,
    pub notebooks: Vec<String>,
    /// What the helper will be told (the seller's text, shown in full) and the rules added to it.
    pub instructions: String,
    pub rules: Vec<String>,
    pub workflows: Vec<WorkflowView>,
    pub counts: Counts,
    pub money: &'static str,
}

fn words(n: &crate::potato::workflow::Node) -> String {
    let name = &n.name;
    match n.kind {
        Kind::Decide => format!("Decide: {name}"),
        Kind::Job => format!("Helper job: {name}"),
        Kind::Check => format!("Check: {name}"),
        Kind::Ask => format!("Ask you: {name} - waits for your answer"),
        Kind::Wait => format!("Wait: {name} ({})", n.until.as_deref().unwrap_or("with a time limit")),
        Kind::Computer => format!("Computer: {name}"),
        Kind::Send => format!("Send: {name} - waits for your tap"),
        Kind::Call => format!("Call another workflow: {}", n.calls.as_deref().unwrap_or("?")),
        Kind::Done => format!("Done: {name}"),
    }
}

fn limits(w: &Workflow) -> Vec<String> {
    let l = &w.limits;
    [
        l.runs_per_day.map(|n| format!("{n} runs a day")),
        l.nodes_per_run.map(|n| format!("{n} steps a run")),
        l.ai_calls_per_run.map(|n| format!("{n} AI calls a run")),
        l.computer_minutes_per_run.map(|n| format!("{n} computer minutes a run")),
        l.cents_per_run.map(|n| format!("{n} cents a run")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn workflow_view(folder: &str, w: &Workflow, helper: &HelperDoc, samples: usize) -> WorkflowView {
    let steps: Vec<StepView> = w
        .nodes
        .iter()
        .map(|n| {
            let mut flags = Vec::new();
            match n.kind {
                Kind::Send => flags.push("needs tap"),
                Kind::Ask => flags.push("needs your answer"),
                Kind::Call => flags.push("calls another workflow"),
                Kind::Computer => flags.push("uses its computer"),
                _ => {}
            }
            if n.who.as_deref().and_then(|x| x.split(',').next()).is_some_and(|who| !who.trim().eq_ignore_ascii_case(&helper.name)) {
                flags.push("other helper");
            }
            StepView {
                name: n.name.clone(),
                text: words(n),
                flags,
                arrows: n.arrows.iter().map(|a| match &a.limit {
                    Some(l) => format!("{} -> {} (at most {}, then {})", a.label, a.target, l.max, l.then),
                    None => format!("{} -> {}", a.label, a.target),
                }).collect(),
            }
        })
        .collect();
    WorkflowView {
        folder: folder.to_string(),
        name: w.name.clone(),
        starts: w.starts.clone(),
        sites: w.sites.clone(),
        limits: limits(w),
        sends: w.nodes.iter().filter(|n| n.kind == Kind::Send).count(),
        calls: w.nodes.iter().filter_map(|n| n.calls.clone()).collect(),
        steps,
        samples,
    }
}

/// The preview of a pack that was already read by `pack::body`: the signature is checked, then every file is parsed. The seller
/// key is returned so the caller can check the pin.
pub fn preview(files: &Files) -> Result<(Preview, Seller), String> {
    let seller = sign::verify(files)?;
    preview_with(files, &seller).map(|p| (p, seller))
}

/// The preview of files that are not signed themselves: the adapted ones, shown under the seller of the original they came from.
pub fn preview_with(files: &Files, seller: &Seller) -> Result<Preview, String> {
    let helper = parse_helper(files.get("helper.md").ok_or("This template has no helper.md.")?).map_err(|e| format!("helper.md is not valid: {}", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?;
    let mut parsed: Vec<(String, Workflow, usize)> = Vec::new();
    let mut notebooks = Vec::new();
    for (p, t) in files {
        if let Some(rest) = p.strip_prefix("workflows/") {
            let Some((folder, file)) = rest.split_once('/') else { return Err(format!("{p} is not where a workflow file belongs.")) };
            if file == "workflow.md" {
                let w = parse(t).map_err(|e| format!("{p}: {}", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?;
                let bad = validate(&w);
                if !bad.is_empty() {
                    return Err(format!("{p}: {}", bad.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")));
                }
                let samples = files.keys().filter(|k| k.starts_with(&format!("workflows/{folder}/samples/"))).count();
                parsed.push((folder.to_string(), w, samples));
            } else if !(file.starts_with("samples/") && file.matches('/').count() == 1) {
                return Err(format!("{p} is not a file a template may hold."));
            }
        } else if let Some(n) = p.strip_prefix("notes/") {
            let title = t.lines().next().and_then(|l| l.strip_prefix("# ")).filter(|x| !x.trim().is_empty()).ok_or_else(|| format!("{p} must start with '# <title>'"))?;
            if n.contains('/') || t.lines().skip(1).any(|l| !l.trim().is_empty() && !matches!(l.trim(), "## Summary" | "## To-dos" | "## People" | "## Dates" | "## Notes")) {
                return Err(format!("{p} may hold a title and its headings only."));
            }
            notebooks.push(title.trim().to_string());
        } else if p != "helper.md" && p != sign::FILE {
            return Err(format!("{p} is not a file a template may hold."));
        }
    }
    let all: Vec<(String, &Workflow)> = parsed.iter().map(|(f, w, _)| (f.clone(), w)).collect();
    if let Some((f, e)) = validate_calls(&all).into_iter().next() {
        return Err(format!("workflows/{f}: {e}"));
    }
    let workflows: Vec<WorkflowView> = parsed.iter().map(|(f, w, s)| workflow_view(f, w, &helper, *s)).collect();
    let mut sites: Vec<&String> = workflows.iter().flat_map(|w| &w.sites).collect();
    sites.sort();
    sites.dedup();
    let counts = Counts {
        watches: helper.watches.len(),
        notebooks: notebooks.len(),
        workflows: workflows.len(),
        steps: workflows.iter().map(|w| w.steps.len()).sum(),
        sends: workflows.iter().map(|w| w.sends).sum(),
        sites: sites.len(),
        calls: workflows.iter().map(|w| w.calls.len()).sum(),
    };
    Ok(Preview {
        id: helper.id.clone(),
        version: helper.version,
        name: helper.name.clone(),
        language: helper.language.clone(),
        voice: helper.voice.clone(),
        seller: seller.name.clone(),
        seller_key: seller.key.clone(),
        seller_note: SELLER_NOTE,
        hash: sha256(&pack::pack(files)),
        seller_says: helper.about.clone(),
        watches: helper.watches.iter().map(|w| WatchView { app: w.app.clone(), package: w.package.clone(), words: w.words.clone(), per_day: w.per_day, orders: w.orders.clone(), flag: "new app watch" }).collect(),
        notebooks,
        instructions: helper.instructions.clone(),
        rules: helper.rules.clone(),
        workflows,
        counts,
        money: MONEY_LINE,
    })
}

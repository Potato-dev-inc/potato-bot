//! Where a bot's workflows live: `<root>/workflows/<bot>/<folder>/` with `workflow.md`, `switch.md` and `runs/`.
//! Not under `brain/<bot>/` (the brain's own working folder): a file the brain can write there must not skip the check.
//! The only way text becomes a live workflow is `save_draft` (parse + checks first) and a person's `switch`.
//! `switch.md` holds `on: yes|no` and `approved: <sha256 of workflow.md>`: a run starts only when both agree, so any
//! change to the file pauses the workflow until the person switches it on again.
use super::*;
use std::fs;
use std::path::{Path, PathBuf};

use crate::potato::artifacts::valid_part;
use crate::potato::store::files_lock;

pub const MAX_TEXT: usize = 64 * 1024;

pub fn bot_dir(root: &Path, bot: &str) -> Option<PathBuf> {
    valid_part(bot).then(|| root.join("workflows").join(bot))
}

pub fn dir(root: &Path, bot: &str, folder: &str) -> Option<PathBuf> {
    check::folder_name_ok(folder).then(|| bot_dir(root, bot)).flatten().map(|d| d.join(folder))
}

/// A folder name from a workflow's name: lowercase letters, digits and dashes.
pub fn folder_from_name(name: &str) -> String {
    let mut s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-');
    if s.is_empty() { "workflow".into() } else { s.chars().take(48).collect() }
}

fn bad(msg: &str) -> Vec<WfError> {
    vec![err(0, msg)]
}

/// What the person must see before switching on, counted from the parsed file only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub nodes: usize,
    pub sends: usize,
    pub sites: Vec<String>,
    pub calls: Vec<String>,
    pub starts: Vec<String>,
}

pub fn summary(wf: &Workflow) -> Summary {
    Summary {
        nodes: wf.nodes.len(),
        sends: wf.nodes.iter().filter(|n| n.kind == Kind::Send).count(),
        sites: wf.sites.clone(),
        calls: wf.nodes.iter().filter_map(|n| n.calls.clone()).collect(),
        starts: wf.starts.clone(),
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub folder: String,
    pub on: bool,
    /// Parsed and checked. None when the file has errors.
    pub loaded: Option<Loaded>,
    pub errors: Vec<WfError>,
    /// The switch is on AND the file is the one that was approved.
    pub live: bool,
    /// `<template id> <version>` when the workflow came from a template.
    pub from: Option<String>,
    /// A practice run passed on exactly this file (only meaningful with `from`).
    pub practiced: bool,
}

struct Switch {
    on: bool,
    approved: String,
    /// `<template id> <version>` of a workflow that came from a template. Set: switching on needs a practice run on this file.
    from: Option<String>,
    /// sha256 of the workflow.md a practice run passed on.
    practiced: String,
}

fn read_switch(d: &Path) -> Switch {
    let text = fs::read_to_string(d.join("switch.md")).unwrap_or_default();
    let (mut on, mut approved, mut from, mut practiced) = (false, String::new(), None, String::new());
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("on:") {
            on = v.trim() == "yes";
        } else if let Some(v) = l.strip_prefix("approved:") {
            approved = v.trim().to_string();
        } else if let Some(v) = l.strip_prefix("from:") {
            from = Some(v.trim().to_string()).filter(|v| !v.is_empty());
        } else if let Some(v) = l.strip_prefix("practiced:") {
            practiced = v.trim().to_string();
        }
    }
    Switch { on, approved, from, practiced }
}

fn write_atomic(path: &Path, text: &str) -> Result<(), Vec<WfError>> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, path)).map_err(|_| bad("could not write the file"))
}

/// Writes `on` and `approved`. The `from:` and `practiced:` lines of a template workflow are kept as they are.
fn write_switch(d: &Path, on: bool, approved: &str) -> Result<(), Vec<WfError>> {
    let sw = read_switch(d);
    write_switch_full(d, on, approved, sw.from.as_deref(), &sw.practiced)
}

fn write_switch_full(d: &Path, on: bool, approved: &str, from: Option<&str>, practiced: &str) -> Result<(), Vec<WfError>> {
    let extra = from.map(|f| format!("from: {f}\npracticed: {practiced}\n")).unwrap_or_default();
    write_atomic(&d.join("switch.md"), &format!("---\non: {}\napproved: {approved}\n{extra}---\n", if on { "yes" } else { "no" }))
}

pub fn read(root: &Path, bot: &str, folder: &str) -> Entry {
    let d = dir(root, bot, folder);
    let Some(d) = d else { return Entry { folder: folder.into(), on: false, loaded: None, errors: bad("not a workflow folder name"), live: false, from: None, practiced: false } };
    let sw = read_switch(&d);
    match load_workflow_dir(&d) {
        Ok(l) => Entry { folder: folder.into(), on: sw.on, live: sw.on && sw.approved == l.hash, practiced: sw.practiced == l.hash, from: sw.from, loaded: Some(l), errors: Vec::new() },
        Err(errors) => Entry { folder: folder.into(), on: sw.on, loaded: None, errors, live: false, from: sw.from, practiced: false },
    }
}

/// Every workflow folder of a bot, sorted by name.
pub fn list(root: &Path, bot: &str) -> Vec<Entry> {
    let Some(b) = bot_dir(root, bot) else { return Vec::new() };
    let mut names: Vec<String> = fs::read_dir(b)
        .map(|r| r.filter_map(Result::ok).filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    names.sort();
    names.iter().map(|n| read(root, bot, n)).collect()
}

/// The workflow if (and only if) it is switched on and unchanged since it was approved.
pub fn is_live(root: &Path, bot: &str, folder: &str) -> Option<Loaded> {
    // A helper from a locked template runs only with a good lease on this PC (files only, no network).
    crate::potato::template::lock::gate(root, bot).ok()?;
    let e = read(root, bot, folder);
    e.live.then_some(e.loaded).flatten()
}

/// Parses and checks `text` and its `calls:` against the bot's other workflows. Writes nothing.
pub fn check_text(root: &Path, bot: &str, folder: &str, text: &str) -> Result<Workflow, Vec<WfError>> {
    if text.len() > MAX_TEXT {
        return Err(bad("the workflow is longer than 64 KB"));
    }
    let workflow = parse(text)?;
    let problems = validate(&workflow);
    if !problems.is_empty() {
        return Err(problems);
    }
    let others: Vec<Loaded> = list(root, bot).into_iter().filter(|e| e.folder != folder).filter_map(|e| e.loaded).collect();
    let mut all: Vec<(String, &Workflow)> = others.iter().map(|l| (l.folder.clone(), &l.workflow)).collect();
    all.push((folder.to_string(), &workflow));
    let calls = validate_calls(&all);
    if let Some((_, e)) = calls.iter().find(|(f, _)| f == folder) {
        return Err(vec![e.clone()]);
    }
    Ok(workflow)
}

/// Parses and checks `text` (and its `calls:` against the bot's other workflows), and only then writes it.
/// The switch goes to `on: no`: a saved draft never runs until the person switches it on.
pub fn save_draft(root: &Path, bot: &str, folder: &str, text: &str) -> Result<Loaded, Vec<WfError>> {
    let d = dir(root, bot, folder).ok_or_else(|| bad("the folder name must be lowercase letters, digits, - or _"))?;
    let _files = files_lock();
    let workflow = check_text(root, bot, folder, text)?;
    fs::create_dir_all(&d).map_err(|_| bad("could not make the folder"))?;
    write_atomic(&d.join("workflow.md"), text)?;
    write_switch(&d, false, "")?;
    Ok(Loaded { folder: folder.into(), hash: text_hash(text), workflow, samples: Vec::new() })
}

/// The person's edit from the canvas: replaces an existing `workflow.md` after the same checks as a draft. `seen` is the hash of
/// the file the person was looking at; a file that changed since is refused. The workflow goes OFF (the old approval stays in
/// the file but no longer matches), so it runs again only after the person switches it on. Other lines of `switch.md` are kept.
pub fn save_edit(root: &Path, bot: &str, folder: &str, text: &str, seen: &str) -> Result<Loaded, Vec<WfError>> {
    let d = dir(root, bot, folder).ok_or_else(|| bad("the folder name must be lowercase letters, digits, - or _"))?;
    let _files = files_lock();
    let now = fs::read_to_string(d.join("workflow.md")).map_err(|_| bad("there is no such workflow"))?;
    if text_hash(&now) != seen {
        return Err(bad("the workflow changed while you were editing it. Open it again to see the new version"));
    }
    let workflow = check_text(root, bot, folder, text)?;
    write_atomic(&d.join("workflow.md"), text)?;
    let sw = fs::read_to_string(d.join("switch.md")).unwrap_or_default();
    let mut lines: Vec<String> = sw.lines().map(String::from).collect();
    // Every `on:` line goes off, whichever one the reader of switch.md would take.
    let mut found = false;
    for l in lines.iter_mut().filter(|l| l.starts_with("on:")) {
        *l = "on: no".into();
        found = true;
    }
    if !found {
        match lines.iter().position(|l| l == "---") {
            Some(p) => lines.insert(p + 1, "on: no".into()),
            None => lines = vec!["---".into(), "on: no".into(), "approved:".into(), "---".into()],
        }
    }
    write_atomic(&d.join("switch.md"), &(lines.join("\n") + "\n"))?;
    Ok(Loaded { folder: folder.into(), hash: text_hash(text), workflow, samples: Vec::new() })
}

/// A folder name for a new workflow: `folder` if nothing is there, else `folder-2`, `folder-3` ... (a saved workflow is never
/// overwritten by another save).
pub fn free_folder(root: &Path, bot: &str, folder: &str) -> Option<String> {
    let taken = |f: &str| dir(root, bot, f).is_some_and(|d| d.join("workflow.md").exists());
    if !taken(folder) {
        return Some(folder.to_string());
    }
    (2..100).map(|n| format!("{folder}-{n}")).find(|f| dir(root, bot, f).is_some() && !taken(f))
}

/// Switch on (pins the hash of the file as it is now) or off. `seen`: the hash of the file the person looked at; a file that
/// changed since is refused, so "Yes, switch on" never approves text nobody saw.
pub fn switch(root: &Path, bot: &str, folder: &str, on: bool, seen: Option<&str>) -> Result<(), Vec<WfError>> {
    let _files = files_lock();
    let d = dir(root, bot, folder).ok_or_else(|| bad("not a workflow folder name"))?;
    if !on {
        return write_switch(&d, false, &read_switch(&d).approved);
    }
    crate::potato::template::lock::gate(root, bot).map_err(|m| bad(&m))?;
    let l = load_workflow_dir(&d)?;
    if seen.is_some_and(|h| h != l.hash) {
        return Err(bad("the workflow changed while you were looking at it. Look at it again, then switch it on"));
    }
    let sw = read_switch(&d);
    if sw.from.is_some() && sw.practiced != l.hash {
        return Err(bad("Do a practice run first. This workflow came from a template, and it was not practised in this form."));
    }
    write_switch(&d, true, &l.hash)
}

/// A passed practice run: pins the hash of the file as it is now, for a workflow that came from a template (others: nothing).
/// `hash` must be the file's current hash, so a file that changed during the run is not marked.
pub fn mark_practiced(root: &Path, bot: &str, folder: &str, hash: &str) -> Result<(), Vec<WfError>> {
    let _files = files_lock();
    let d = dir(root, bot, folder).ok_or_else(|| bad("not a workflow folder name"))?;
    let sw = read_switch(&d);
    let Some(from) = sw.from.as_deref() else { return Ok(()) };
    if load_workflow_dir(&d)?.hash != hash {
        return Err(bad("the workflow changed during the practice run. Practise again"));
    }
    write_switch_full(&d, sw.on, &sw.approved, Some(from), hash)
}

/// One workflow of a template, as text (every file of it is checked here, none is copied).
pub struct SetItem<'a> {
    pub folder: &'a str,
    pub text: &'a str,
    /// (file name, text) of `samples/`.
    pub samples: Vec<(&'a str, &'a str)>,
}

/// Installs the workflows of a template into a NEW bot: every one is parsed and checked, `calls:` across the whole set, and only
/// then are folders written. All are OFF, with `from:` set, so each needs its own practice run before it can be switched on.
/// Nothing is written when anything fails. The bot must have no workflows yet.
pub fn install_set(root: &Path, bot: &str, set: &[SetItem], from: &str) -> Result<(), Vec<WfError>> {
    let _files = files_lock();
    if from.is_empty() || from.contains('\n') {
        return Err(bad("a template needs an id and a version"));
    }
    if !list(root, bot).is_empty() {
        return Err(bad("a template can only be installed into a new helper"));
    }
    let mut parsed: Vec<(String, Workflow)> = Vec::new();
    for it in set {
        if dir(root, bot, it.folder).is_none() {
            return Err(bad(&format!("'{}' is not a workflow folder name", it.folder)));
        }
        if it.text.len() > MAX_TEXT {
            return Err(bad("a workflow is longer than 64 KB"));
        }
        if it.samples.len() > 50 || it.samples.iter().any(|(n, t)| t.len() > 8 * 1024 || !sample_name_ok(n)) {
            return Err(bad(&format!("the samples of '{}' are not allowed (names a-z 0-9 - _ with .md or .txt, 50 at most, 8 KB each)", it.folder)));
        }
        let w = parse(it.text).map_err(|e| e.into_iter().map(|e| err(e.line, format!("{}: {}", it.folder, e.msg))).collect::<Vec<_>>())?;
        let problems = validate(&w);
        if !problems.is_empty() {
            return Err(problems.into_iter().map(|e| err(e.line, format!("{}: {}", it.folder, e.msg))).collect());
        }
        parsed.push((it.folder.to_string(), w));
    }
    let all: Vec<(String, &Workflow)> = parsed.iter().map(|(f, w)| (f.clone(), w)).collect();
    let calls = validate_calls(&all);
    if !calls.is_empty() {
        return Err(calls.into_iter().map(|(f, e)| err(e.line, format!("{f}: {}", e.msg))).collect());
    }
    for it in set {
        let d = dir(root, bot, it.folder).ok_or_else(|| bad("not a workflow folder name"))?;
        fs::create_dir_all(d.join("samples")).map_err(|_| bad("could not make the folder"))?;
        write_atomic(&d.join("workflow.md"), it.text)?;
        for (name, text) in &it.samples {
            write_atomic(&d.join("samples").join(name), text)?;
        }
        write_switch_full(&d, false, "", Some(from), "")?;
    }
    Ok(())
}

fn sample_name_ok(n: &str) -> bool {
    let Some((stem, ext)) = n.rsplit_once('.') else { return false };
    matches!(ext, "md" | "txt") && !stem.is_empty() && stem.len() <= 48 && stem.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

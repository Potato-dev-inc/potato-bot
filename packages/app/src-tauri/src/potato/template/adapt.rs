//! "Fit it to me": the list of what changed between the original files and the adapted ones. Computed by the app from the PARSED
//! results of both, never from what the adapter says it did. Every change is listed (words, hints, orders too). A change that adds
//! an app, a site, a watch, a start, a send, a call, another helper or changes a step's kind needs a separate yes. A raised limit is
//! refused outright, not offered. The person approves the whole list or keeps the original.
use serde::Serialize;

use super::helper::{parse_helper, HelperDoc};
use crate::potato::watch::store as wstore;
use super::Files;
use crate::potato::workflow::{parse, validate, Kind, Limits, Workflow, CAPS};

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Change {
    pub file: String,
    pub what: String,
    pub before: String,
    pub after: String,
    pub needs_yes: bool,
}

/// What the person ticks: the same text the screen shows for the change.
pub fn change_key(c: &Change) -> String {
    format!("{}|{}", c.file, c.what)
}

fn change(file: &str, what: impl Into<String>, before: impl Into<String>, after: impl Into<String>, needs_yes: bool) -> Change {
    Change { file: file.to_string(), what: what.into(), before: before.into(), after: after.into(), needs_yes }
}

fn same_keys(a: &Files, b: &Files) -> bool {
    let k = |f: &Files| f.keys().filter(|p| *p != super::sign::FILE).cloned().collect::<Vec<_>>();
    k(a) == k(b)
}

fn helper_changes(path: &str, a: &HelperDoc, b: &HelperDoc, out: &mut Vec<Change>) -> Result<(), String> {
    if (&a.id, a.version, &a.seller, a.locked) != (&b.id, b.version, &b.seller, b.locked) {
        return Err("The adapter may not change who made the template, its id, its version or its lock.".into());
    }
    for (what, x, y) in [("name", &a.name, &b.name), ("what the seller says", &a.about, &b.about), ("language", &a.language, &b.language), ("voice", &a.voice, &b.voice), ("job", &a.job, &b.job), ("instructions", &a.instructions, &b.instructions)] {
        if x != y {
            out.push(change(path, what, x.clone(), y.clone(), false));
        }
    }
    if a.rules != b.rules {
        out.push(change(path, "rules", a.rules.join("\n"), b.rules.join("\n"), false));
    }
    // A watch is matched by its app name, else (a rename) by its package or position: its limit is compared either way.
    let renamed_of = |i: usize, w: &super::helper::WatchDoc| -> Option<&super::helper::WatchDoc> {
        let gone = |x: &&super::helper::WatchDoc| !b.watches.iter().any(|y| y.app == x.app);
        a.watches.iter().filter(gone).find(|x| x.package == w.package).or_else(|| a.watches.get(i).filter(gone))
    };
    let top = a.watches.iter().map(|x| x.per_day).max().unwrap_or(wstore::DEFAULT_PER_DAY);
    let mut matched: Vec<&str> = Vec::new();
    for (i, w) in b.watches.iter().enumerate() {
        let by_name = a.watches.iter().find(|x| x.app == w.app);
        let Some(x) = by_name.or_else(|| renamed_of(i, w)) else {
            if w.per_day > top {
                return Err(format!("The adapter gave the new watch '{}' a higher 'per day' than any watch had. A limit can be lowered, not raised.", w.app));
            }
            out.push(change(path, format!("new watch on '{}' ({})", w.app, w.package), "", format!("{} | words: {} | per day: {} | orders: {}", w.package, w.words.join(", "), w.per_day, w.orders), true));
            continue;
        };
        matched.push(&x.app);
        if by_name.is_none() {
            out.push(change(path, format!("watch '{}' is now called '{}'", x.app, w.app), x.app.clone(), w.app.clone(), true));
        }
        if x.package != w.package {
            out.push(change(path, format!("watch '{}' now reads another app", w.app), x.package.clone(), w.package.clone(), true));
        }
        if x.per_day < w.per_day {
            return Err(format!("The adapter raised 'per day' of the watch '{}'. A limit can be lowered, not raised.", w.app));
        }
        for (what, p, q) in [("words", x.words.join(", "), w.words.join(", ")), ("orders", x.orders.clone(), w.orders.clone()), ("per day", x.per_day.to_string(), w.per_day.to_string())] {
            if p != q {
                out.push(change(path, format!("watch '{}': {what}", w.app), p, q, false));
            }
        }
    }
    for x in a.watches.iter().filter(|x| !matched.contains(&x.app.as_str())) {
        out.push(change(path, format!("watch '{}' removed", x.app), x.package.clone(), "", false));
    }
    Ok(())
}

fn limit_raised(file: &str, what: &str, a: Option<u32>, b: Option<u32>, cap: u32) -> Result<(), String> {
    if b.unwrap_or(cap) > a.unwrap_or(cap) {
        return Err(format!("{file}: the adapter raised '{what}'. A limit can be lowered, not raised."));
    }
    Ok(())
}

fn limits_check(file: &str, a: &Limits, b: &Limits) -> Result<(), String> {
    limit_raised(file, "runs a day", a.runs_per_day, b.runs_per_day, CAPS.runs_per_day)?;
    limit_raised(file, "steps a run", a.nodes_per_run, b.nodes_per_run, CAPS.nodes_per_run)?;
    limit_raised(file, "AI calls a run", a.ai_calls_per_run, b.ai_calls_per_run, CAPS.ai_calls_per_run)?;
    limit_raised(file, "computer minutes a run", a.computer_minutes_per_run, b.computer_minutes_per_run, CAPS.computer_minutes_per_run)?;
    limit_raised(file, "cents a run", a.cents_per_run, b.cents_per_run, CAPS.cents_per_run)
}

fn workflow_changes(path: &str, a: &Workflow, b: &Workflow, out: &mut Vec<Change>) -> Result<(), String> {
    limits_check(path, &a.limits, &b.limits)?;
    if (a.rules.skipped_check_fails && !b.rules.skipped_check_fails) || (a.rules.post_once && !b.rules.post_once) {
        return Err(format!("{path}: the adapter switched off a safety rule of the workflow."));
    }
    if a.name != b.name {
        out.push(change(path, "workflow name", a.name.clone(), b.name.clone(), false));
    }
    for s in b.sites.iter().filter(|s| !a.sites.contains(s)) {
        out.push(change(path, format!("new site {s}"), "", s.clone(), true));
    }
    for s in a.sites.iter().filter(|s| !b.sites.contains(s)) {
        out.push(change(path, format!("site {s} removed"), s.clone(), "", false));
    }
    for s in b.starts.iter().filter(|s| !a.starts.contains(s)) {
        out.push(change(path, format!("new start: {s}"), "", s.clone(), true));
    }
    for s in a.starts.iter().filter(|s| !b.starts.contains(s)) {
        out.push(change(path, format!("start removed: {s}"), s.clone(), "", false));
    }
    if a.version != b.version {
        out.push(change(path, "workflow version", a.version.to_string(), b.version.to_string(), false));
    }
    // The first step is where a run begins.
    if a.nodes.first().map(|n| &n.name) != b.nodes.first().map(|n| &n.name) {
        out.push(change(path, "the first step changes (where a run begins)", a.nodes.first().map(|n| n.name.clone()).unwrap_or_default(), b.nodes.first().map(|n| n.name.clone()).unwrap_or_default(), true));
    }
    // A step that is new (not a rename) may not exceed the limits of the steps that are GONE, not the template's highest.
    let gone: Vec<_> = a.nodes.iter().filter(|o| !b.nodes.iter().any(|n| n.name == o.name)).collect();
    let top_loop = gone.iter().flat_map(|n| &n.arrows).filter_map(|x| x.limit.as_ref().map(|l| l.max)).max();
    let secs = |x: &Option<String>| x.as_deref().and_then(crate::potato::workflow::until_secs);
    let top_wait = gone.iter().filter_map(|n| secs(&n.until)).max();
    for (i, n) in b.nodes.iter().enumerate() {
        let by_name = a.nodes.iter().find(|x| x.name == n.name);
        // A step with a new name in the place of a step that is gone is a RENAME: all its limits are compared with that step's.
        let renamed = if by_name.is_none() { a.nodes.get(i).filter(|o| !b.nodes.iter().any(|x| x.name == o.name)) } else { None };
        let Some(o) = by_name.or(renamed) else {
            for l in n.arrows.iter().filter_map(|x| x.limit.as_ref()) {
                if Some(l.max) > top_loop || top_loop.is_none() {
                    return Err(format!("{path}: the new step '{}' has a loop limit higher than any the template had. A limit can be lowered, not raised.", n.name));
                }
            }
            if n.until.is_some() && (secs(&n.until) > top_wait || top_wait.is_none()) {
                return Err(format!("{path}: the new step '{}' waits longer than any wait the template had. A limit can be lowered, not raised.", n.name));
            }
            // The card shows everything that bounds the step, not only its words.
            let arrows = n.arrows.iter().map(|x| format!("{}: {}{}", x.label, x.target, x.limit.as_ref().map_or(String::new(), |l| format!(" (at most {}, then {})", l.max, l.then)))).collect::<Vec<_>>().join("\n");
            let card = format!("kind: {}\n{}{}\n{}", n.kind.name(), n.until.as_ref().map_or(String::new(), |u| format!("until: {u}\n")), arrows, n.hint);
            out.push(change(path, format!("new step '{}' ({})", n.name, n.kind.name()), "", card, true));
            continue;
        };
        if renamed.is_some() {
            out.push(change(path, format!("step '{}' is now called '{}'", o.name, n.name), o.name.clone(), n.name.clone(), true));
        }
        if o.kind != n.kind {
            out.push(change(path, format!("step '{}' changes kind", n.name), o.kind.name(), n.kind.name(), true));
        }
        if o.who != n.who {
            out.push(change(path, format!("step '{}': who does it", n.name), o.who.clone().unwrap_or_default(), n.who.clone().unwrap_or_default(), true));
        }
        if o.calls != n.calls {
            out.push(change(path, format!("step '{}': calls", n.name), o.calls.clone().unwrap_or_default(), n.calls.clone().unwrap_or_default(), true));
        }
        if o.until != n.until {
            if secs(&n.until) > secs(&o.until) {
                return Err(format!("{path}: the adapter made the wait of '{}' longer. A limit can be lowered, not raised.", n.name));
            }
            out.push(change(path, format!("step '{}': wait", n.name), o.until.clone().unwrap_or_default(), n.until.clone().unwrap_or_default(), false));
        }
        for (j, a) in n.arrows.iter().enumerate() {
            let was = o.arrows.iter().find(|x| x.label == a.label).or_else(|| o.arrows.get(j).filter(|x| !n.arrows.iter().any(|y| y.label == x.label)));
            if let Some(y) = a.limit.as_ref() {
                let before = was.and_then(|x| x.limit.as_ref()).map(|l| l.max).or(top_loop);
                if before.is_none_or(|m| y.max > m) {
                    return Err(format!("{path}: the adapter raised a loop limit of '{}'. A limit can be lowered, not raised.", n.name));
                }
            }
            if was.map(|x| (&x.label, &x.target, &x.limit)) != Some((&a.label, &a.target, &a.limit)) {
                let show = |x: Option<&crate::potato::workflow::Arrow>| x.map(|x| format!("{}: {}{}", x.label, x.target, x.limit.as_ref().map_or(String::new(), |l| format!(" (at most {}, then {})", l.max, l.then)))).unwrap_or_default();
                let path_changed = was.is_none_or(|x| x.target != a.target || x.limit.as_ref().map(|l| &l.then) != a.limit.as_ref().map(|l| &l.then));
                out.push(change(path, format!("step '{}': arrow '{}'", n.name, a.label), show(was), show(Some(a)), path_changed));
            }
        }
        for x in o.arrows.iter().filter(|x| !n.arrows.iter().any(|y| y.label == x.label)) {
            out.push(change(path, format!("step '{}': arrow '{}' removed", n.name, x.label), format!("{}: {}", x.label, x.target), "", true));
        }
        if o.hint != n.hint {
            out.push(change(path, format!("step '{}': hint", n.name), o.hint.clone(), n.hint.clone(), false));
        }
        if o.reads != n.reads || o.fills != n.fills {
            out.push(change(path, format!("step '{}': run-sheet slots", n.name), format!("{:?} {:?}", o.reads, o.fills), format!("{:?} {:?}", n.reads, n.fills), false));
        }
    }
    for (i, o) in a.nodes.iter().enumerate() {
        let renamed_to = b.nodes.get(i).is_some_and(|n| !a.nodes.iter().any(|x| x.name == n.name));
        if !b.nodes.iter().any(|n| n.name == o.name) && !renamed_to {
            out.push(change(path, format!("step '{}' removed", o.name), o.hint.clone(), "", false));
        }
    }
    let _ = Kind::Send;
    Ok(())
}

/// What the adapted files change, or a refusal. Both sets must have the same files; every changed file must still parse.
pub fn changes(before: &Files, after: &Files) -> Result<Vec<Change>, String> {
    if !same_keys(before, after) {
        return Err("The adapted template has other files than the original. It was refused.".into());
    }
    let mut out = Vec::new();
    for (path, was) in before.iter().filter(|(p, _)| *p != super::sign::FILE) {
        let now = &after[path];
        if was == now {
            continue;
        }
        if path == "helper.md" {
            let (a, b) = (parse_helper(was).map_err(|e| format!("helper.md: {}", e[0]))?, parse_helper(now).map_err(|e| format!("The adapted helper.md is not valid: {}", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?);
            helper_changes(path, &a, &b, &mut out)?;
        } else if path.ends_with("/workflow.md") {
            let a = parse(was).map_err(|e| format!("{path}: {}", e[0]))?;
            let b = parse(now).map_err(|e| format!("The adapted {path} is not valid: {}", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?;
            let bad = validate(&b);
            if !bad.is_empty() {
                return Err(format!("The adapted {path} does not pass the checks: {}", bad.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")));
            }
            workflow_changes(path, &a, &b, &mut out)?;
        } else if path.starts_with("notes/") {
            if now.lines().next().and_then(|l| l.strip_prefix("# ")).is_none() || now.lines().skip(1).any(|l| !l.trim().is_empty() && !matches!(l.trim(), "## Summary" | "## To-dos" | "## People" | "## Dates" | "## Notes")) {
                return Err(format!("The adapted {path} may hold a title and its headings only."));
            }
            out.push(change(path, "notebook title", was.lines().next().unwrap_or(""), now.lines().next().unwrap_or(""), false));
        } else if path.contains("/samples/") {
            out.push(change(path, "practice sample", was.clone(), now.clone(), false));
        } else {
            return Err(format!("The adapter changed {path}, which it may not."));
        }
    }
    Ok(out)
}

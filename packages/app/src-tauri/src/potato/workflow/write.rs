//! The one writer of workflow.md (the canvas editor sends a graph; this turns it back into the file text).
//! `parse(write(wf)) == wf` for every field except line numbers: the writer refuses anything the parser would read differently
//! (a newline, ':' or arrow inside a label, a hint line that looks like a node heading or an arrow, a list item holding ';' or ',').
//! Output is canonical: fixed key order, one blank line between nodes.
use super::*;

fn one_line(what: &str, v: &str) -> Result<(), String> {
    if v.contains(['\n', '\r']) {
        return Err(format!("{what} must be one line"));
    }
    Ok(())
}

fn plain(what: &str, v: &str) -> Result<(), String> {
    one_line(what, v)?;
    if v.trim() != v || v.is_empty() {
        return Err(format!("{what} cannot be empty or start or end with a space"));
    }
    Ok(())
}

fn item(what: &str, v: &str) -> Result<(), String> {
    plain(what, v)?;
    if v.contains([';', ',']) {
        return Err(format!("{what} '{v}' cannot hold ';' or ','"));
    }
    Ok(())
}

fn text_ok(what: &str, v: &str) -> Result<(), String> {
    plain(what, v)?;
    if v.contains('→') || v.contains("->") {
        return Err(format!("{what} '{v}' cannot hold an arrow"));
    }
    Ok(())
}

fn list(key: &str, what: &str, v: &[String]) -> Result<Option<String>, String> {
    for s in v {
        item(what, s)?;
    }
    Ok((!v.is_empty()).then(|| format!("{key}: {}", v.join("; "))))
}

fn limits(l: &Limits) -> Option<String> {
    let parts: Vec<String> = [
        (l.runs_per_day, "runs a day"),
        (l.nodes_per_run, "nodes a run"),
        (l.ai_calls_per_run, "AI calls a run"),
        (l.computer_minutes_per_run, "computer minutes a run"),
        (l.cents_per_run, "cents a run"),
    ]
    .iter()
    .filter_map(|(v, w)| v.map(|n| format!("{n} {w}")))
    .collect();
    (!parts.is_empty()).then(|| format!("limits: {}", parts.join("; ")))
}

pub fn write(wf: &Workflow) -> Result<String, String> {
    text_ok("The workflow name", &wf.name)?;
    let mut out = vec!["---".to_string(), format!("name: {}", wf.name), format!("version: {}", wf.version)];
    out.extend(list("starts", "A start", &wf.starts)?);
    out.extend(list("sites", "A site", &wf.sites)?);
    out.extend(limits(&wf.limits));
    let mut rules = Vec::new();
    if wf.rules.skipped_check_fails {
        rules.push("skipped check is never a pass");
    }
    if wf.rules.post_once {
        rules.push("post once");
    }
    if !rules.is_empty() {
        out.push(format!("rules: {}", rules.join("; ")));
    }
    out.push("---".into());
    for n in &wf.nodes {
        out.push(String::new());
        if n.name.contains([':', '(', ')']) {
            return Err(format!("The step name '{}' cannot hold ':' or brackets", n.name));
        }
        text_ok("A step name", &n.name)?;
        out.push(format!("## {}", n.name));
        out.push(format!("kind: {}", n.kind.name()));
        for (key, v) in [("who", &n.who), ("until", &n.until), ("calls", &n.calls)] {
            if let Some(v) = v {
                plain(&format!("'{key}' of '{}'", n.name), v)?;
                out.push(format!("{key}: {v}"));
            }
        }
        out.extend(list("reads", &format!("A 'reads' item of '{}'", n.name), &n.reads)?);
        out.extend(list("fills", &format!("A 'fills' item of '{}'", n.name), &n.fills)?);
        for a in &n.arrows {
            text_ok("An arrow label", &a.label)?;
            if a.label.contains(':') {
                return Err(format!("The arrow label '{}' cannot hold ':'", a.label));
            }
            text_ok("An arrow target", &a.target)?;
            match &a.limit {
                None => out.push(format!("→ {}: {}", a.label, a.target)),
                Some(l) => {
                    text_ok("An arrow target", &l.then)?;
                    out.push(format!("→ {}: {} (at most {}, then → {})", a.label, a.target, l.max, l.then));
                }
            }
        }
        if !n.hint.trim().is_empty() {
            // The lines that are checked are the lines that get written (the trimmed hint).
            for line in n.hint.trim().lines() {
                if line.starts_with("## ") || line.trim_start().starts_with('→') || line.trim_start().starts_with("->") {
                    return Err(format!("The hint of '{}' has a line that starts like a step or an arrow", n.name));
                }
            }
            if n.hint.contains('\r') {
                return Err(format!("The hint of '{}' holds a stray return character", n.name));
            }
            out.push(String::new());
            out.push(n.hint.trim().to_string());
        }
    }
    out.push(String::new());
    Ok(out.join("\n"))
}

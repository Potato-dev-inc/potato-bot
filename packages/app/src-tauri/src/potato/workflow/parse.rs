use super::*;
use std::collections::HashMap;

const KEYS: [&str; 6] = ["kind", "who", "until", "calls", "reads", "fills"];
const FM_KEYS: [&str; 6] = ["name", "version", "starts", "sites", "limits", "rules"];

/// Fixed lines allow plain ASCII, letters in any script and the arrow. No look-alike
/// punctuation (full-width colon, dashes, no-break space), no tabs or control characters.
fn bad_char(s: &str) -> Option<char> {
    s.chars().find(|c| !((c.is_ascii() && !c.is_ascii_control()) || c.is_alphabetic() || *c == '→'))
}

fn arrow_rest(line: &str) -> Option<&str> {
    line.strip_prefix('→').or_else(|| line.strip_prefix("->")).map(str::trim)
}

fn parse_arrow(ln: usize, rest: &str) -> Result<Arrow, String> {
    let (label, tail) = rest.split_once(':').ok_or("arrow must look like '-> Label: Node name'")?;
    let (label, tail) = (label.trim(), tail.trim());
    if label.is_empty() || tail.is_empty() {
        return Err("arrow needs a label and a target".into());
    }
    let (target, limit) = if tail.contains('(') || tail.contains(')') {
        let p = tail.rfind('(').filter(|_| tail.ends_with(')')).ok_or("malformed loop: expected '(at most N, then -> Node)'")?;
        let inner = &tail[p + 1..tail.len() - 1];
        let bad = || "malformed loop: expected '(at most N, then -> Node)'".to_string();
        let (n, then) = inner.strip_prefix("at most ").and_then(|s| s.split_once(", then ")).ok_or_else(bad)?;
        let max: u32 = n.trim().parse().ok().filter(|n| *n >= 1).ok_or("loop limit must be a whole number, 1 or more")?;
        let then = arrow_rest(then.trim()).filter(|t| !t.is_empty() && !t.contains(['(', ')', ':'])).ok_or_else(bad)?;
        (tail[..p].trim(), Some(Loop { max, then: then.to_string() }))
    } else {
        (tail, None)
    };
    if target.is_empty() || target.contains(':') {
        return Err("arrow needs a plain target node name".into());
    }
    Ok(Arrow { line: ln, label: label.to_string(), target: target.to_string(), limit })
}

fn list(v: &str) -> Vec<String> {
    v.split([';', ',']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

fn parse_limits(ln: usize, v: &str, errs: &mut Vec<WfError>) -> Limits {
    let mut l = Limits::default();
    for seg in v.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = seg.split_once(' ').and_then(|(n, what)| Some((n.parse::<u32>().ok()?, what)));
        let slot = match parsed {
            Some((_, "runs a day")) => &mut l.runs_per_day,
            Some((_, "nodes a run")) => &mut l.nodes_per_run,
            Some((_, "AI calls a run")) => &mut l.ai_calls_per_run,
            Some((_, "computer minutes a run")) => &mut l.computer_minutes_per_run,
            Some((_, "cents a run")) => &mut l.cents_per_run,
            _ => {
                errs.push(err(ln, format!("limit '{seg}' is not '<number> runs a day | nodes a run | AI calls a run | computer minutes a run | cents a run'")));
                continue;
            }
        };
        if slot.is_some() {
            errs.push(err(ln, format!("limit '{seg}' is given twice")));
        }
        *slot = parsed.map(|(n, _)| n);
    }
    l
}

struct Draft {
    node: Node,
    kind: Option<Kind>,
    kind_bad: bool,
}

fn fixed_line(d: &mut Draft, ln: usize, line: &str, errs: &mut Vec<WfError>) {
    macro_rules! e { ($($t:tt)*) => { errs.push(err(ln, format!($($t)*))) } }
    if let Some(c) = bad_char(line) {
        return e!("character '{c}' is not allowed in a fixed line (only plain text and '→')");
    }
    if let Some(rest) = arrow_rest(line) {
        match parse_arrow(ln, rest) {
            Ok(a) if d.node.arrows.iter().any(|x| x.label == a.label) => e!("two arrows are both labelled '{}'", a.label),
            Ok(a) => d.node.arrows.push(a),
            Err(m) => e!("{m}"),
        }
        return;
    }
    let Some((key, val)) = line.split_once(':') else {
        return e!("not a fixed line: expected 'key: value' or an arrow (free text goes after a blank line)");
    };
    let (key, val) = (key.trim(), val.trim());
    if !KEYS.contains(&key) {
        return e!("unknown key '{key}'.{}", suggest(key, &KEYS));
    }
    if val.is_empty() {
        return e!("'{key}:' has no value");
    }
    let n = &mut d.node;
    let dup = match key {
        "kind" => match Kind::from_name(val) {
            None => { d.kind_bad = true; return e!("'kind: {val}' is not a node kind.{}", suggest(val, &Kind::ALL.map(|(n, _)| n))) }
            Some(k) => d.kind.replace(k).is_some(),
        },
        "who" => n.who.replace(val.into()).is_some(),
        "until" => n.until.replace(val.into()).is_some(),
        "calls" => n.calls.replace(val.into()).is_some(),
        "reads" => !std::mem::replace(&mut n.reads, list(val)).is_empty(),
        _ => !std::mem::replace(&mut n.fills, list(val)).is_empty(),
    };
    if dup {
        e!("'{key}:' is given twice");
    }
}

fn finish(d: Draft, nodes: &mut Vec<Node>, errs: &mut Vec<WfError>) {
    let Draft { mut node, kind, kind_bad } = d;
    let at = node.line;
    let Some(kind) = kind else {
        if !kind_bad {
            errs.push(err(at, format!("node '{}' has no 'kind:' line", node.name)));
        }
        return;
    };
    node.kind = kind;
    let need_who = matches!(kind, Kind::Decide | Kind::Job | Kind::Check | Kind::Computer);
    let mut need = |has: bool, want: bool, key: &str| {
        if want && !has {
            errs.push(err(at, format!("'{}' node '{}' needs '{key}:'", kind.name(), node.name)));
        }
        if has && !want {
            errs.push(err(at, format!("'{}' node '{}' may not have '{key}:'", kind.name(), node.name)));
        }
    };
    if need_who {
        need(node.who.is_some(), true, "who");
    }
    need(node.until.is_some(), kind == Kind::Wait, "until");
    need(node.calls.is_some(), kind == Kind::Call, "calls");
    nodes.push(node);
}

/// Strict parse. Every problem is reported with its line; nothing is guessed or corrected.
pub fn parse(src: &str) -> Result<Workflow, Vec<WfError>> {
    let mut errs = Vec::new();
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let lines: Vec<&str> = src.lines().collect();
    if lines.first().map(|l| l.trim_end()) != Some("---") {
        return Err(vec![err(1, "file must start with a '---' front-matter line")]);
    }
    let Some(close) = lines.iter().skip(1).position(|l| l.trim_end() == "---").map(|p| p + 1) else {
        return Err(vec![err(1, "front-matter is never closed with '---'")]);
    };

    let mut wf = Workflow {
        name: String::new(),
        version: 0,
        starts: vec![],
        sites: vec![],
        limits: Limits::default(),
        rules: Rules::default(),
        starts_line: 0,
        sites_line: 0,
        limits_line: 0,
        nodes: vec![],
    };
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for (i, line) in lines[1..close].iter().enumerate() {
        let ln = i + 2;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(c) = bad_char(line) {
            errs.push(err(ln, format!("character '{c}' is not allowed in front-matter")));
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            errs.push(err(ln, "front-matter lines must be 'key: value'"));
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        let Some(key) = FM_KEYS.iter().find(|x| **x == k) else {
            errs.push(err(ln, format!("unknown front-matter key '{k}'.{}", suggest(k, &FM_KEYS))));
            continue;
        };
        if seen.insert(key, ln).is_some() {
            errs.push(err(ln, format!("'{k}:' is given twice")));
        }
        match *key {
            "name" => wf.name = v.to_string(),
            "version" => match v.parse::<u32>() {
                Ok(n) if n >= 1 => wf.version = n,
                _ => errs.push(err(ln, "version must be a whole number, 1 or more")),
            },
            "starts" => (wf.starts, wf.starts_line) = (list(v), ln),
            "sites" => (wf.sites, wf.sites_line) = (list(v), ln),
            "limits" => (wf.limits, wf.limits_line) = (parse_limits(ln, v, &mut errs), ln),
            _ => {
                for r in list(v) {
                    match r.as_str() {
                        "skipped check is never a pass" => wf.rules.skipped_check_fails = true,
                        "post once" => wf.rules.post_once = true,
                        _ => errs.push(err(ln, format!("unknown rule '{r}' (known: 'skipped check is never a pass', 'post once')"))),
                    }
                }
            }
        }
    }
    for (k, what) in [("name", "name"), ("version", "version")] {
        if !seen.contains_key(k) {
            errs.push(err(1, format!("front-matter needs '{what}:'")));
        }
    }

    let mut cur: Option<Draft> = None;
    let mut in_hint = false;
    let mut hint: Vec<&str> = Vec::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    let mut nodes = Vec::new();
    let flush = |cur: &mut Option<Draft>, hint: &mut Vec<&str>, nodes: &mut Vec<Node>, errs: &mut Vec<WfError>| {
        if let Some(mut d) = cur.take() {
            d.node.hint = hint.join("\n").trim().to_string();
            finish(d, nodes, errs);
        }
        hint.clear();
    };
    for (i, line) in lines.iter().enumerate().skip(close + 1) {
        let ln = i + 1;
        if let Some(name) = line.strip_prefix("## ") {
            flush(&mut cur, &mut hint, &mut nodes, &mut errs);
            let name = name.trim();
            if name.is_empty() || name.contains([':', '(', ')']) || bad_char(name).is_some() {
                errs.push(err(ln, "node name must be plain text without ':' or brackets"));
            } else if let Some(first) = names.insert(name.to_string(), ln) {
                errs.push(err(ln, format!("node '{name}' is already defined on line {first}")));
            }
            let node = Node { line: ln, name: name.into(), kind: Kind::Done, who: None, until: None, calls: None, reads: vec![], fills: vec![], arrows: vec![], hint: String::new() };
            cur = Some(Draft { node, kind: None, kind_bad: false });
            in_hint = false;
        } else if let Some(d) = cur.as_mut() {
            if in_hint {
                if arrow_rest(line.trim_start()).is_some() {
                    errs.push(err(ln, "an arrow after the blank line is not part of the node; move it above the blank line"));
                }
                hint.push(line);
            } else if line.trim().is_empty() {
                in_hint = true;
            } else {
                fixed_line(d, ln, line, &mut errs);
            }
        } else if !line.trim().is_empty() {
            errs.push(err(ln, "text before the first '## ' node heading"));
        }
    }
    flush(&mut cur, &mut hint, &mut nodes, &mut errs);
    if nodes.is_empty() {
        errs.push(err(0, "the file has no nodes"));
    }

    for n in &nodes {
        for a in &n.arrows {
            for t in std::iter::once(&a.target).chain(a.limit.iter().map(|l| &l.then)) {
                if !names.contains_key(t.as_str()) {
                    errs.push(err(a.line, format!("arrow goes to '{t}', but no node has that name")));
                }
            }
        }
    }
    if errs.is_empty() {
        wf.nodes = nodes;
        Ok(wf)
    } else {
        errs.sort_by_key(|e| e.line);
        Err(errs)
    }
}

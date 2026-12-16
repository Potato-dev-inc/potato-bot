//! The pre-run checks. They read only the parsed structure, never hint text.
use super::*;
use std::collections::HashSet;

/// App-wide caps. A template may ask for less, never more.
pub struct Caps {
    pub runs_per_day: u32,
    pub nodes_per_run: u32,
    pub ai_calls_per_run: u32,
    pub computer_minutes_per_run: u32,
    pub cents_per_run: u32,
    pub loop_limit: u32,
    pub wait_secs: u64,
    pub call_depth: usize,
}
pub const CAPS: Caps = Caps { runs_per_day: 200, nodes_per_run: 100, ai_calls_per_run: 50, computer_minutes_per_run: 60, cents_per_run: 100, loop_limit: 10, wait_secs: 7 * 86400, call_depth: 2 };

const START_WORDS: [&str; 5] = ["watch ", "time ", "button ", "notes ", "you ask"];

/// "... at most 24 hours" -> seconds.
pub(crate) fn until_secs(s: &str) -> Option<u64> {
    let rest = s.rsplit_once("at most ")?.1;
    let (n, unit) = rest.trim().split_once(' ')?;
    let n: u64 = n.parse().ok().filter(|n| *n >= 1)?;
    let per = match unit.trim() {
        "minute" | "minutes" => 60,
        "hour" | "hours" => 3600,
        "day" | "days" => 86400,
        _ => return None,
    };
    Some(n * per)
}

/// What a `time ...` start means: (days, minute of day) or an interval in minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeStart {
    Daily(u32),
    Weekdays(u32),
    Every(u32),
}

/// The text after "time ": `daily 09:00`, `weekdays 09:00` or `every 30 minutes`.
pub fn time_start(t: &str) -> Option<TimeStart> {
    let (kind, rest) = t.trim().split_once(' ')?;
    let clock = |s: &str| -> Option<u32> {
        let (h, m) = s.trim().split_once(':')?;
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        (h < 24 && m < 60).then_some(h * 60 + m)
    };
    match kind {
        "daily" => clock(rest).map(TimeStart::Daily),
        "weekdays" => clock(rest).map(TimeStart::Weekdays),
        "every" => {
            let n: u32 = rest.trim().strip_suffix(" minutes")?.parse().ok().filter(|n| (1..=1440).contains(n))?;
            Some(TimeStart::Every(n))
        }
        _ => None,
    }
}

pub(super) fn folder_name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn site_ok(s: &str) -> bool {
    s.contains('.') && !s.starts_with(['.', '-']) && !s.ends_with(['.', '-']) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

/// All problems found, empty when the workflow may run.
pub fn validate(wf: &Workflow) -> Vec<WfError> {
    let mut v = Vec::new();
    let nodes = &wf.nodes;
    let idx = |n: &str| wf.index(n);

    // Header: starts, sites, limits within caps (check 4, 3).
    if wf.name.trim().is_empty() {
        v.push(err(1, "name is empty"));
    }
    if wf.starts.iter().any(|s| !START_WORDS.iter().any(|w| s.starts_with(w))) {
        v.push(err(wf.starts_line, "starts: each entry must begin with 'watch ', 'time ', 'button ', 'notes ' or be 'you ask'"));
    }
    for s in &wf.sites {
        if !site_ok(s) {
            v.push(err(wf.sites_line, format!("site '{s}' must be an exact lowercase host name (no wildcards, paths or schemes)")));
        }
    }
    if let Some(n) = nodes.iter().find(|n| n.kind == Kind::Computer).filter(|_| wf.sites.is_empty()) {
        v.push(err(n.line, "a computer node needs 'sites:' in the front-matter"));
    }
    let l = &wf.limits;
    for (name, val, cap) in [
        ("runs a day", l.runs_per_day, CAPS.runs_per_day),
        ("nodes a run", l.nodes_per_run, CAPS.nodes_per_run),
        ("AI calls a run", l.ai_calls_per_run, CAPS.ai_calls_per_run),
        ("computer minutes a run", l.computer_minutes_per_run, CAPS.computer_minutes_per_run),
    ] {
        match val {
            None => v.push(err(wf.limits_line.max(1), format!("limits: '{name}' is missing"))),
            Some(n) if n == 0 || n > cap => v.push(err(wf.limits_line, format!("limits: '{name}' must be 1 to {cap}, not {n}"))),
            _ => {}
        }
    }

    if let Some(n) = l.cents_per_run.filter(|n| *n == 0 || *n > CAPS.cents_per_run) {
        v.push(err(wf.limits_line, format!("limits: 'cents a run' must be 1 to {}, not {n}", CAPS.cents_per_run)));
    }
    for s in &wf.starts {
        if s.starts_with("button ") || s.starts_with("notes ") {
            v.push(err(wf.starts_line, format!("starts: '{s}' is not supported yet")));
        } else if let Some(t) = s.strip_prefix("time ") {
            if time_start(t).is_none() {
                v.push(err(wf.starts_line, format!("starts: '{s}' must be 'time daily HH:MM', 'time weekdays HH:MM' or 'time every N minutes'")));
            }
        }
    }

    for n in nodes {
        let has = |l: &str| n.arrows.iter().any(|a| a.label == l);
        let miss = |l: &str| err(n.line, format!("'{}' node '{}' needs an arrow labelled '{l}'", n.kind.name(), n.name));
        match n.kind {
            Kind::Decide => {
                if !has("none of these") {
                    v.push(miss("none of these"));
                }
                if n.arrows.iter().filter(|a| a.label != "none of these").count() < 2 {
                    v.push(err(n.line, format!("decide node '{}' needs at least 2 answers besides 'none of these'", n.name)));
                }
            }
            // Check 2: a send always has its own tap node with both exits.
            Kind::Send => {
                for l in ["sent", "not now"] {
                    if !has(l) {
                        v.push(miss(l));
                    }
                }
            }
            Kind::Wait => {
                for l in ["happened", "timed out"] {
                    if !has(l) {
                        v.push(miss(l));
                    }
                }
                match n.until.as_deref().and_then(until_secs) {
                    None => v.push(err(n.line, format!("wait node '{}' needs 'until: ..., at most N minutes|hours|days'", n.name))),
                    Some(s) if s > CAPS.wait_secs => v.push(err(n.line, "wait is longer than 7 days")),
                    _ => {}
                }
            }
            Kind::Call => {
                if !n.calls.as_deref().is_some_and(folder_name_ok) {
                    v.push(err(n.line, format!("call node '{}': 'calls:' must be a plain workflow folder name", n.name)));
                }
            }
            Kind::Done => {
                if let Some(a) = n.arrows.first() {
                    v.push(err(a.line, "a done node has no arrows"));
                }
            }
            _ => {}
        }
        if n.kind != Kind::Done && n.arrows.is_empty() {
            v.push(err(n.line, format!("node '{}' has no arrows, so a run would stop here", n.name)));
        }
        // Lanes give no permission; only a gate belongs to You.
        if n.kind != Kind::Ask && n.who.as_deref().is_some_and(|w| w.split(',').next().is_some_and(|h| h.trim().eq_ignore_ascii_case("you"))) {
            v.push(err(n.line, format!("node '{}' is in the You lane but is not an 'ask' gate", n.name)));
        }
        for a in &n.arrows {
            if let Some(lp) = &a.limit {
                if lp.max > CAPS.loop_limit {
                    v.push(err(a.line, format!("loop limit {} is above the cap of {}", lp.max, CAPS.loop_limit)));
                }
                if lp.then == a.target {
                    v.push(err(a.line, "the after-the-limit arrow must go to a different node"));
                }
            }
        }
    }

    // Check 1: remove counted edges of limited arrows; any cycle left has no bound.
    let edges = |i: usize| -> Vec<(usize, usize)> {
        let mut e = Vec::new();
        for a in &nodes[i].arrows {
            match (&a.limit, idx(&a.target)) {
                (None, Some(t)) => e.push((t, a.line)),
                (Some(lp), _) => e.extend(idx(&lp.then).map(|t| (t, a.line))),
                _ => {}
            }
        }
        e
    };
    // 0 = new, 1 = on stack, 2 = done
    let mut state = vec![0u8; nodes.len()];
    for s in 0..nodes.len() {
        if state[s] != 0 {
            continue;
        }
        let mut stack = vec![(s, edges(s), 0usize)];
        state[s] = 1;
        while let Some((_, es, i)) = stack.last_mut() {
            if let Some(&(t, line)) = es.get(*i) {
                *i += 1;
                match state[t] {
                    0 => {
                        state[t] = 1;
                        stack.push((t, edges(t), 0));
                    }
                    1 => v.push(err(line, "this arrow closes a loop with no limit: write '(at most N, then -> Other node)'")),
                    _ => {}
                }
            } else {
                state[stack.pop().map(|x| x.0).unwrap_or(0)] = 2;
            }
        }
    }

    // Check 5: everything reachable from the first node, and every node can reach a done node.
    let all = |i: usize| -> Vec<usize> {
        nodes[i].arrows.iter().flat_map(|a| std::iter::once(&a.target).chain(a.limit.iter().map(|l| &l.then))).filter_map(|t| idx(t)).collect()
    };
    let mut seen = HashSet::from([0usize]);
    let mut todo = vec![0usize];
    while let Some(i) = todo.pop() {
        for t in all(i) {
            if seen.insert(t) {
                todo.push(t);
            }
        }
    }
    let mut ends: HashSet<usize> = (0..nodes.len()).filter(|&i| nodes[i].kind == Kind::Done).collect();
    while let Some(i) = (0..nodes.len()).find(|&i| !ends.contains(&i) && all(i).iter().any(|t| ends.contains(t))) {
        ends.insert(i);
    }
    for (i, n) in nodes.iter().enumerate() {
        if !seen.contains(&i) {
            v.push(err(n.line, format!("node '{}' can never be reached from the first node", n.name)));
        } else if !ends.contains(&i) {
            v.push(err(n.line, format!("node '{}' has no path to a done node", n.name)));
        }
    }
    v.sort_by_key(|e| e.line);
    v.dedup();
    v
}

/// Check 7, once the whole template is known: `calls:` names a sibling workflow, depth at most 2.
pub fn validate_calls(all: &[(String, &Workflow)]) -> Vec<(String, WfError)> {
    use std::collections::HashMap;
    let by: HashMap<&str, &Workflow> = all.iter().map(|(n, w)| (n.as_str(), *w)).collect();
    fn depth(w: &Workflow, by: &HashMap<&str, &Workflow>, seen: &mut Vec<String>) -> usize {
        let mut deepest = 0;
        for c in w.nodes.iter().filter_map(|n| n.calls.as_deref()) {
            let d = if seen.iter().any(|s| s == c) {
                99
            } else {
                seen.push(c.to_string());
                let d = 1 + by.get(c).map_or(0, |w| depth(w, by, seen));
                seen.pop();
                d
            };
            deepest = deepest.max(d);
        }
        deepest
    }
    let mut v = Vec::new();
    for (name, w) in all {
        for n in w.nodes.iter().filter(|n| n.calls.is_some()) {
            let c = n.calls.as_deref().unwrap_or_default();
            if !by.contains_key(c) {
                v.push((name.clone(), err(n.line, format!("calls '{c}', which is not a workflow in this template"))));
            }
        }
        if depth(w, &by, &mut vec![name.clone()]) > CAPS.call_depth {
            v.push((name.clone(), err(0, "calls go deeper than 2, or call themselves in a circle")));
        }
    }
    v
}

//! One notebook file as lines. The parse is lenient: only a line inside its own section that ends in ` ^<id>` is an
//! item; every other line (unknown headings, preamble, blank lines, hand notes) stays exactly where it is, so a person
//! can edit the file. The line ending style (`\n` or `\r\n`) is kept.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{DateItem, LifeNotebook, Note, Person, Rule, Source, Todo};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sec {
    Summary,
    Todos,
    People,
    Dates,
    Notes,
    Sources,
    Rules,
}

impl Sec {
    /// The wire name of an item section (`summary` is not one).
    pub fn parse(name: &str) -> Option<Sec> {
        Some(match name {
            "todos" => Sec::Todos,
            "people" => Sec::People,
            "dates" => Sec::Dates,
            "notes" => Sec::Notes,
            "sources" => Sec::Sources,
            "rules" => Sec::Rules,
            _ => return None,
        })
    }

    pub fn heading(self) -> &'static str {
        match self {
            Sec::Summary => "## Summary",
            Sec::Todos => "## To-dos",
            Sec::People => "## People",
            Sec::Dates => "## Dates",
            Sec::Notes => "## Notes",
            Sec::Sources => "## Sources",
            Sec::Rules => "## Rules",
        }
    }

    fn from_heading(line: &str) -> Option<Sec> {
        Some(match line.get(3..)?.trim().to_lowercase().as_str() {
            "summary" => Sec::Summary,
            "to-dos" | "todos" => Sec::Todos,
            "people" => Sec::People,
            "dates" => Sec::Dates,
            "notes" => Sec::Notes,
            "sources" => Sec::Sources,
            "rules" => Sec::Rules,
            _ => return None,
        })
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Sec::Summary => "",
            Sec::Todos => "lt",
            Sec::People => "lp",
            Sec::Dates => "ld",
            Sec::Notes => "ln",
            Sec::Sources => "ls",
            Sec::Rules => "lr",
        }
    }

    /// Parts that must be there (the first ones are positional, the rest are `key=value` or a flag).
    pub fn min_parts(self) -> usize {
        match self {
            Sec::Dates | Sec::Notes | Sec::Sources => 2,
            _ => 1,
        }
    }

    pub fn has_src(self) -> bool {
        matches!(self, Sec::Todos | Sec::People | Sec::Dates | Sec::Notes)
    }
}

/// `<prefix>-` and eight lowercase hex digits.
pub fn valid_id(prefix: &str, id: &str) -> bool {
    id.len() == prefix.len() + 9
        && id.starts_with(prefix)
        && id[prefix.len()..].starts_with('-')
        && id[prefix.len() + 1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A real calendar day, `YYYY-MM-DD` and nothing else.
pub fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || !b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }) {
        return false;
    }
    let (y, m, d): (u32, u32, u32) = (s[..4].parse().unwrap_or(0), s[5..7].parse().unwrap_or(0), s[8..].parse().unwrap_or(0));
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// One item line: `- [ ] a | b | key=value | flag ^id`. `parts` are the ` | ` parts, unknown ones included.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub sec: Sec,
    pub done: bool,
    pub parts: Vec<String>,
    pub id: String,
}

impl Row {
    /// Keyed parts start after the positional ones.
    fn from(&self) -> usize {
        self.sec.min_parts().max(if self.sec == Sec::Sources { 3 } else { 0 })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let v = self.parts.iter().skip(self.from()).find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|x| x.1))?;
        Some(v).filter(|v| !v.is_empty())
    }

    pub fn set(&mut self, key: &str, val: Option<&str>) {
        let from = self.from();
        let at = self.parts.iter().skip(from).position(|p| p.split_once('=').map_or(false, |(k, _)| k == key)).map(|i| i + from);
        match (at, val) {
            (Some(i), Some(v)) => self.parts[i] = format!("{key}={v}"),
            (Some(i), None) => {
                self.parts.remove(i);
            }
            (None, Some(v)) => self.parts.push(format!("{key}={v}")),
            (None, None) => {}
        }
    }

    pub fn flag(&self, name: &str) -> bool {
        self.parts.iter().skip(self.from()).any(|p| p == name)
    }

    pub fn set_flag(&mut self, name: &str, on: bool) {
        let from = self.from();
        let mut i = 0;
        self.parts.retain(|p| {
            i += 1;
            i <= from || p != name
        });
        if on {
            self.parts.push(name.to_string());
        }
    }

    pub fn render(&self) -> String {
        let box_ = match (self.sec, self.done) {
            (Sec::Todos, true) => "- [x] ",
            (Sec::Todos, false) => "- [ ] ",
            _ => "- ",
        };
        format!("{box_}{} ^{}", self.parts.join(" | "), self.id)
    }
}

fn parse_row(sec: Sec, line: &str) -> Option<Row> {
    if sec == Sec::Summary {
        return None;
    }
    let line = line.trim_end();
    let at = line.rfind(" ^")?;
    let id = &line[at + 2..];
    if !valid_id(sec.prefix(), id) {
        return None;
    }
    let head = &line[..at];
    let (done, body) = if sec == Sec::Todos {
        match head.strip_prefix("- [ ] ") {
            Some(b) => (false, b),
            None => (true, head.strip_prefix("- [x] ").or_else(|| head.strip_prefix("- [X] "))?),
        }
    } else {
        (false, head.strip_prefix("- ")?)
    };
    let parts: Vec<String> = if sec == Sec::Rules { vec![body.to_string()] } else { body.split(" | ").map(str::to_string).collect() };
    let min = sec.min_parts();
    if parts.len() < min || parts[0].trim().is_empty() || (min > 1 && parts[1].trim().is_empty()) {
        return None;
    }
    Some(Row { sec, done, parts, id: id.to_string() })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub lines: Vec<String>,
    crlf: bool,
}

impl Doc {
    pub fn parse(text: &str) -> Doc {
        let crlf = text.contains("\r\n");
        let mut lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
        if lines.last().map_or(false, |l| l.is_empty()) {
            lines.pop();
        }
        Doc { lines, crlf }
    }

    pub fn render(&self) -> String {
        let eol = if self.crlf { "\r\n" } else { "\n" };
        let mut text = self.lines.join(eol);
        if !self.lines.is_empty() {
            text.push_str(eol);
        }
        text
    }

    /// A new empty notebook (the title is already clean).
    pub fn new(id: &str, title: &str) -> Doc {
        let mut lines = vec![format!("# {title} ^{id}"), "status: active".to_string(), String::new()];
        for sec in [Sec::Summary, Sec::Todos, Sec::People, Sec::Dates, Sec::Notes, Sec::Sources, Sec::Rules] {
            lines.push(sec.heading().to_string());
            lines.push(String::new());
        }
        Doc { lines, crlf: false }
    }

    pub fn header(&self) -> Option<usize> {
        self.lines.iter().position(|l| l.starts_with("# "))
    }

    pub fn title(&self) -> Option<String> {
        let l = &self.lines[self.header()?][2..];
        let t = match l.rfind(" ^") {
            Some(i) if valid_id("lf", l[i + 2..].trim()) => &l[..i],
            _ => l,
        };
        Some(t.trim().to_string()).filter(|t| !t.is_empty())
    }

    fn status_idx(&self) -> Option<usize> {
        self.lines.iter().take_while(|l| !l.starts_with("## ")).position(|l| l.trim_start().to_lowercase().starts_with("status:"))
    }

    pub fn archived(&self) -> bool {
        self.status_idx().map_or(false, |i| self.lines[i].split_once(':').map_or("", |x| x.1).trim().eq_ignore_ascii_case("archived"))
    }

    /// Sets the status line and returns the old status word.
    pub fn set_status(&mut self, new: &str) -> String {
        let old = if self.archived() { "archived" } else { "active" };
        let line = format!("status: {new}");
        match self.status_idx() {
            Some(i) => self.lines[i] = line,
            None => {
                let at = self.header().map_or(0, |h| h + 1);
                self.lines.insert(at, line);
            }
        }
        old.to_string()
    }

    /// The lines under the first heading of this section: `(first line, end)`.
    pub fn section(&self, sec: Sec) -> Option<(usize, usize)> {
        let h = self.lines.iter().position(|l| l.starts_with("## ") && Sec::from_heading(l) == Some(sec))?;
        let end = self.lines[h + 1..].iter().position(|l| l.starts_with("## ")).map_or(self.lines.len(), |p| h + 1 + p);
        Some((h + 1, end))
    }

    /// Like `section`, adding the heading at the end of the file when a person deleted it.
    pub fn ensure_section(&mut self, sec: Sec) -> (usize, usize) {
        if self.section(sec).is_none() {
            if self.lines.last().map_or(false, |l| !l.trim().is_empty()) {
                self.lines.push(String::new());
            }
            self.lines.push(sec.heading().to_string());
        }
        self.section(sec).unwrap_or((self.lines.len(), self.lines.len()))
    }

    /// Every item in file order. A repeated id is a plain line: the first one is the item.
    pub fn scan(&self) -> Vec<(usize, Row)> {
        let (mut cur, mut seen, mut out) = (None, HashSet::new(), Vec::new());
        for (i, line) in self.lines.iter().enumerate() {
            if line.starts_with("## ") {
                cur = Sec::from_heading(line);
            } else if let Some(row) = cur.and_then(|s| parse_row(s, line)) {
                if seen.insert(row.id.clone()) {
                    out.push((i, row));
                }
            }
        }
        out
    }

    pub fn rows(&self, sec: Sec) -> Vec<(usize, Row)> {
        self.scan().into_iter().filter(|(_, r)| r.sec == sec).collect()
    }

    pub fn summary(&self) -> String {
        self.section(Sec::Summary).map_or(String::new(), |(s, e)| {
            self.lines[s..e].iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
        })
    }

    pub fn notebook(&self, id: &str, updated_at: i64) -> LifeNotebook {
        let mut nb = LifeNotebook {
            id: id.to_string(),
            title: self.title().unwrap_or_else(|| id.to_string()),
            summary: self.summary(),
            status: if self.archived() { "archived" } else { "active" }.to_string(),
            updated_at,
            todos: vec![],
            people: vec![],
            dates: vec![],
            notes: vec![],
            sources: vec![],
            rules: vec![],
        };
        for (_, r) in self.scan() {
            let p = |i: usize| r.parts.get(i).cloned().unwrap_or_default();
            let src = r.get("src").unwrap_or("hand").to_string();
            let key = |k: &str| r.get(k).map(str::to_string);
            let item = r.id.clone();
            match r.sec {
                Sec::Todos => nb.todos.push(Todo { id: item, text: p(0), due: key("due"), done: r.done, source: src, guess: r.flag("guess"), link: key("link") }),
                Sec::People => nb.people.push(Person { id: item, name: p(0), note: key("note").unwrap_or_default(), waiting_for: key("waiting"), source: key("src").unwrap_or_default() }),
                Sec::Dates => nb.dates.push(DateItem { id: item, date: p(0), text: p(1), source: src }),
                Sec::Notes => nb.notes.push(Note { id: item, at: p(0), text: p(1), source: src, guess: r.flag("guess") }),
                Sec::Sources => nb.sources.push(Source { id: item, kind: p(0), value: p(1), label: p(2) }),
                Sec::Rules => nb.rules.push(Rule { id: item, text: p(0) }),
                Sec::Summary => {}
            }
        }
        nb
    }
}

//! Making a template from a helper (the seller's side). Two parts, because stripping alone is not enough:
//! 1. auto strip: every text goes through the same scrub as a chat message, every `?query` and `#fragment` is cut from a link,
//!    and names found in the helper's notebooks (People) become "the buyer";
//! 2. the review: every line that still looks private is listed (`suspects`), and the pack is refused until the seller has dealt
//!    with each one. Hints, watch words, orders, samples and notebook titles are scanned like everything else.
//! Never read: chats, sign-ins, cookies, todos, people, dates, notes, sources, real notifications, phone ids, the PC name.
use std::path::Path;

use once_cell::sync::Lazy;
use regex::Regex;

use super::helper::{self, HelperDoc, WatchDoc};
use super::pack::{self, sha256};
use super::Files;
use crate::potato::service::portable::slug;
use crate::potato::workflow::{files as wfiles, validate, validate_calls, parse, Workflow};
use crate::potato::{bot_settings, life, store, watch};

static EMAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").unwrap());
static DIGITS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d{6,}").unwrap());
static PHONE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\+?\d[\d\s().-]{7,}\d").unwrap());
static URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"https?://[^\s)>\]]+").unwrap());
static QUERY: Lazy<Regex> = Lazy::new(|| Regex::new(r"(https?://[^\s?#)>\]]*)[?#][^\s)>\]]*").unwrap());
// Chinese-language seller text: a name after a title word, a street address, a LINE id, and a Taiwan mobile number written with dashes.
static CJK_NAME: Lazy<Regex> = Lazy::new(|| Regex::new(r"(我是|我叫|姓名|客人|客戶|買家|顧客|老闆|聯絡人)[:：]?\s*[一-鿿]{2,4}").unwrap());
static ADDRESS: Lazy<Regex> = Lazy::new(|| Regex::new(r"[一-鿿]{1,6}[市縣區鄉鎮路街巷弄][一-鿿0-9段]*\d+\s*號|\d+\s*號\d*樓?").unwrap());
static LINE_ID: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(line\s*id|line|ＬＩＮＥ)\s*[:：]\s*\S+").unwrap());
static TW_MOBILE: Lazy<Regex> = Lazy::new(|| Regex::new(r"0?9\d{2}[-\s.]?\d{3}[-\s.]?\d{3}").unwrap());
static TWO_NAMES: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b[A-Z][a-z]{1,15} [A-Z][a-z]{1,15}\b").unwrap());
static ID_SEGMENT: Lazy<Regex> = Lazy::new(|| Regex::new(r"/[A-Za-z0-9_-]*\d{4,}[A-Za-z0-9_-]*(/|$)").unwrap());

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Suspect {
    pub path: String,
    pub line: usize,
    pub text: String,
    pub why: String,
    /// Stable under edits of other lines: the seller says "this is fine" by this key.
    pub key: String,
}

pub struct Draft {
    pub id: String,
    pub files: Files,
    pub suspects: Vec<Suspect>,
    /// Files that do not pass the checks yet (the seller must fix or remove them).
    pub problems: Vec<String>,
}

pub fn suspect_key(path: &str, text: &str) -> String {
    sha256(&format!("{path}\0{}", text.trim())).chars().take(16).collect()
}

/// Scrub, then cut every link's query and fragment (an account or shop id often lives there).
pub fn clean(text: &str) -> String {
    let scrubbed = crate::companion::view::scrub(text, None);
    QUERY.replace_all(&scrubbed, "$1").into_owned()
}

/// Lines that may still hold something private. Scans every file but `SIGNED.md`.
pub fn suspects(files: &Files) -> Vec<Suspect> {
    let mut out = Vec::new();
    for (path, text) in files.iter().filter(|(p, _)| p.as_str() != super::sign::FILE) {
        for (i, line) in text.lines().enumerate() {
            let mut why: Vec<&str> = Vec::new();
            if EMAIL.is_match(line) {
                why.push("an email address");
            }
            if DIGITS.is_match(line) || PHONE.is_match(line) {
                why.push("a long number or phone number");
            }
            if CJK_NAME.is_match(line) {
                why.push("a person's name in Chinese");
            }
            if ADDRESS.is_match(line) {
                why.push("an address");
            }
            if LINE_ID.is_match(line) {
                why.push("a chat or account id");
            }
            if TW_MOBILE.is_match(line) {
                why.push("a mobile number");
            }
            // What a watch looks for is often a buyer's or a shop's name.
            if line.trim_start().starts_with("words:") {
                why.push("watch words (often a name): check each one");
            }
            if url_has_id(line) {
                why.push("a link that looks like it holds an id");
            }
            if TWO_NAMES.find_iter(line).any(|m| !common_pair(m.as_str())) && !fixed_line(line) {
                why.push("something that looks like a person's name");
            }
            if !why.is_empty() {
                out.push(Suspect { path: path.clone(), line: i + 1, text: line.trim().chars().take(160).collect(), why: why.join(", "), key: suspect_key(path, line) });
            }
        }
    }
    out
}

/// Two capitalised words that are a language, a day, a month or a plain English word, not a person ("Traditional Chinese").
fn common_pair(pair: &str) -> bool {
    const WORDS: [&str; 20] = ["Traditional", "Simplified", "Chinese", "English", "Japanese", "Korean", "Taiwan", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday", "January", "February", "March", "April", "June", "July"];
    pair.split(' ').any(|w| WORDS.contains(&w))
}

/// A heading, an arrow or a `key: value` line the app's parsers read: names there are app, step and seller names, not people.
fn fixed_line(line: &str) -> bool {
    const KEYS: [&str; 13] = ["seller", "name", "id", "starts", "sites", "who", "kind", "until", "calls", "reads", "fills", "limits", "package"];
    line.starts_with("## ") || line.starts_with('→') || line.starts_with("->") || line.starts_with("# ") || line.split_once(':').is_some_and(|(k, _)| KEYS.contains(&k.trim()) && !k.contains(' '))
}

fn url_has_id(line: &str) -> bool {
    URL.find_iter(line).any(|m| {
        let rest = m.as_str().split_once("://").map_or("", |x| x.1);
        rest.find('/').is_some_and(|i| ID_SEGMENT.is_match(&rest[i..]))
    })
}

fn io(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn notebook_file(title: &str) -> String {
    format!("# {}\n\n## Summary\n\n## To-dos\n\n## People\n\n## Dates\n\n## Notes\n", title.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The files of a template for one helper. `name` is the helper's name (from its profile), `seller` what the seller wants to be
/// called, `day` the local date. Nothing is written.
pub fn draft(root: &Path, bot: &str, name: &str, seller: &str, day: &str) -> Result<Draft, String> {
    store::require_bot(root, bot).map_err(io)?;
    if super::lock::has_lock(root, bot) {
        return Err("This helper came from a locked template, so it cannot be shared again.".into());
    }
    let settings = bot_settings::load(root, bot).map_err(io)?;
    let voice = store::load_bots(root).map_err(io)?.into_iter().find(|b| b.id == bot).map_or("fish", |b| if b.talk_persona == "potato" { "potato" } else { "fish" }).to_string();

    // Notebooks: titles only, plus the names in People (made "the buyer" everywhere) and the rules the helper learned.
    let mut files = Files::new();
    let (mut names, mut rules): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut used: Vec<String> = Vec::new();
    for s in life::store::list(root, bot, day).map_err(io)? {
        let nb = life::store::get(root, bot, &s.id).map_err(io)?;
        names.extend(nb.people.iter().map(|p| p.name.trim().to_string()).filter(|n| n.chars().count() >= 2));
        rules.extend(nb.rules.iter().map(|r| r.text.trim().to_string()).filter(|r| !r.is_empty()));
        let mut file = slug(&nb.title, 40);
        if file.is_empty() {
            file = "notebook".into();
        }
        let base = file.clone();
        let mut n = 2;
        while used.contains(&file) {
            file = format!("{base}-{n}");
            n += 1;
        }
        used.push(file.clone());
        files.insert(format!("notes/{file}.md"), notebook_file(&nb.title));
    }
    rules.dedup();
    names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    names.dedup();

    let watches: Vec<WatchDoc> = watch::store::list(root, Some(bot), day)
        .map_err(io)?
        .into_iter()
        .filter(|w| w.bot == bot && w.room.is_none() && !w.package.is_empty())
        .map(|w| WatchDoc { app: w.app_name, package: w.package, words: w.keywords, per_day: w.max_per_day.max(1), orders: w.orders })
        .collect();
    let id = slug(name, 40);
    let doc = HelperDoc {
        id: if id.is_empty() { "helper".into() } else { id.clone() },
        version: 1,
        name: name.trim().to_string(),
        about: String::new(),
        language: "en".into(),
        seller: seller.trim().to_string(),
        locked: false,
        voice,
        job: String::new(),
        instructions: bot_settings::current_instructions(&settings).to_string(),
        watches,
        rules,
    };
    files.insert("helper.md".into(), helper::write_helper(&doc));

    let mut samples_seen = 0usize;
    for e in wfiles::list(root, bot) {
        let Some(l) = e.loaded else { continue };
        let Some(d) = wfiles::dir(root, bot, &e.folder) else { continue };
        let Ok(text) = std::fs::read_to_string(d.join("workflow.md")) else { continue };
        let base = format!("workflows/{}", e.folder);
        if !pack::path_ok(&format!("{base}/workflow.md")) {
            continue;
        }
        files.insert(format!("{base}/workflow.md"), text);
        for s in &l.samples {
            let p = format!("{base}/samples/{}", s.file);
            if pack::path_ok(&p) && samples_seen < 150 {
                samples_seen += 1;
                files.insert(p, s.text.clone());
            }
        }
    }

    // Auto strip.
    for text in files.values_mut() {
        let mut t = clean(text);
        for n in &names {
            t = t.replace(n.as_str(), "the buyer");
        }
        *text = t;
    }
    let problems = check_files(&files);
    let suspects = suspects(&files);
    Ok(Draft { id: doc.id, files, suspects, problems })
}

/// Every file parses and passes the checks (what the importer will run). Empty means the pack can be made.
pub fn check_files(files: &Files) -> Vec<String> {
    let mut out = Vec::new();
    match files.get("helper.md") {
        None => out.push("helper.md is missing".to_string()),
        Some(t) => {
            if let Err(e) = helper::parse_helper(t) {
                out.extend(e.iter().map(|e| format!("helper.md: {e}")));
            }
        }
    }
    let mut parsed: Vec<(String, Workflow)> = Vec::new();
    for (p, t) in files.iter().filter(|(p, _)| p.ends_with("/workflow.md")) {
        let folder = p.split('/').nth(1).unwrap_or_default().to_string();
        match parse(t) {
            Err(e) => out.extend(e.iter().map(|e| format!("{p}: {e}"))),
            Ok(w) => match validate(&w) {
                v if !v.is_empty() => out.extend(v.iter().map(|e| format!("{p}: {e}"))),
                _ => parsed.push((folder, w)),
            },
        }
    }
    let all: Vec<(String, &Workflow)> = parsed.iter().map(|(f, w)| (f.clone(), w)).collect();
    out.extend(validate_calls(&all).into_iter().map(|(f, e)| format!("workflows/{f}: {e}")));
    out
}

//! `helper.md`: the helper of a template. Same strict style as `workflow/parse.rs`: fixed lines and headings only, an unknown key
//! or heading is an error with its line (and a "Did you mean" that is shown, never applied), and no look-alike or hidden
//! characters. Free text (`## Instructions`, a watch's orders, the seller's `about`) is DATA: nothing is read from it.
use crate::potato::bot_settings::{MAX_INSTRUCTION_CHARS, MAX_NAME_CHARS};
use crate::potato::watch::store as wstore;
use crate::potato::workflow::{err, suggest, WfError};

pub const MAX_ABOUT: usize = 500;
pub const MAX_SELLER: usize = 40;
pub const MAX_RULES: usize = 30;
pub const MAX_RULE: usize = 200;
const FM_KEYS: [&str; 7] = ["id", "version", "name", "about", "language", "seller", "locked"];
const HELPER_KEYS: [&str; 2] = ["voice", "job"];
const WATCH_KEYS: [&str; 3] = ["package", "words", "per day"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchDoc {
    pub app: String,
    pub package: String,
    pub words: Vec<String>,
    pub per_day: u32,
    /// The owner's standing orders for this watch. Data.
    pub orders: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelperDoc {
    pub id: String,
    pub version: u32,
    pub name: String,
    pub about: String,
    pub language: String,
    pub seller: String,
    pub locked: bool,
    /// `fish` or `potato`.
    pub voice: String,
    pub job: String,
    pub instructions: String,
    pub watches: Vec<WatchDoc>,
    pub rules: Vec<String>,
}

/// The id of a template: lower-case letters, digits and dashes, 1 to 48.
pub fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub(super) fn hidden(s: &str) -> bool {
    s.chars().any(|c| crate::potato::handoff::store::banned(c) && c != '\n' && c != '\t') || s.contains('\u{00A0}')
}

/// Free text is written so that a line can never become a heading or a fixed line of this file.
fn flat(text: &str) -> String {
    text.lines().map(|l| if l.starts_with('#') { l.trim_start_matches('#').trim_start() } else { l }).collect::<Vec<_>>().join("\n").trim().to_string()
}

pub fn write_helper(d: &HelperDoc) -> String {
    let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut o = format!(
        "---\nid: {}\nversion: {}\nname: {}\nabout: {}\nlanguage: {}\nseller: {}\nlocked: {}\n---\n\n## Helper\nvoice: {}\njob: {}\n",
        d.id, d.version, one(&d.name), one(&d.about), one(&d.language), one(&d.seller), if d.locked { "yes" } else { "no" }, d.voice, one(&d.job)
    );
    o.push_str(&format!("\n## Instructions\n{}\n", flat(&d.instructions)));
    for w in &d.watches {
        o.push_str(&format!("\n## Watch {}\npackage: {}\nwords: {}\nper day: {}\n\n{}\n", one(&w.app), w.package, w.words.iter().map(|x| one(x)).collect::<Vec<_>>().join(", "), w.per_day, flat(&w.orders)));
    }
    o.push_str("\n## Rules\n");
    for r in &d.rules {
        o.push_str(&format!("- {}\n", one(r)));
    }
    o
}

pub fn parse_helper(text: &str) -> Result<HelperDoc, Vec<WfError>> {
    let mut errs: Vec<WfError> = Vec::new();
    macro_rules! e { ($ln:expr, $($t:tt)*) => { errs.push(err($ln, format!($($t)*))) } }
    if hidden(text) {
        return Err(vec![err(0, "the file has hidden or look-alike characters (zero-width, direction marks, no-break spaces)")]);
    }
    let lines: Vec<&str> = text.lines().collect();
    if lines.first().map(|l| l.trim_end()) != Some("---") {
        return Err(vec![err(1, "the file must start with '---' and the header lines")]);
    }
    let Some(end) = lines.iter().skip(1).position(|l| l.trim_end() == "---").map(|p| p + 1) else {
        return Err(vec![err(1, "the header is not closed with '---'")]);
    };
    let mut fm: Vec<(String, String)> = Vec::new();
    for (i, l) in lines[1..end].iter().enumerate() {
        let ln = i + 2;
        let Some((k, v)) = l.split_once(':') else { e!(ln, "not a header line: expected 'key: value'"); continue };
        let (k, v) = (k.trim(), v.trim());
        if !FM_KEYS.contains(&k) {
            e!(ln, "unknown key '{k}'.{}", suggest(k, &FM_KEYS));
        } else if fm.iter().any(|(x, _)| x == k) {
            e!(ln, "'{k}:' is given twice");
        } else {
            fm.push((k.to_string(), v.to_string()));
        }
    }
    let get = |k: &str| fm.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
    let need = |k: &str, errs: &mut Vec<WfError>| -> String {
        get(k).filter(|v| !v.is_empty()).map(String::from).unwrap_or_else(|| { errs.push(err(1, format!("the header needs '{k}:'"))); String::new() })
    };
    let id = need("id", &mut errs);
    let name = need("name", &mut errs);
    let seller = need("seller", &mut errs);
    if !id.is_empty() && !id_ok(&id) {
        e!(1, "id must be lower-case letters, digits and dashes (48 at most)");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        e!(1, "name is longer than {MAX_NAME_CHARS} characters");
    }
    if seller.chars().count() > MAX_SELLER {
        e!(1, "seller is longer than {MAX_SELLER} characters");
    }
    let about = get("about").unwrap_or("").to_string();
    if about.chars().count() > MAX_ABOUT {
        e!(1, "about is longer than {MAX_ABOUT} characters");
    }
    let language = get("language").unwrap_or("en").to_string();
    if language.is_empty() || language.len() > 16 || !language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        e!(1, "language must be a short code such as en or zh-TW");
    }
    let version: u32 = need("version", &mut errs).parse().ok().filter(|v| (1..=9999).contains(v)).unwrap_or_else(|| { e!(1, "version must be a whole number from 1"); 0 });
    let locked = match get("locked").unwrap_or("no") {
        "no" => false,
        "yes" => true,
        o => { e!(1, "locked must be yes or no, not '{o}'"); false }
    };

    // Body: headings and what is under them.
    let mut doc = HelperDoc { id, version, name, about, language, seller, locked, voice: String::new(), job: String::new(), instructions: String::new(), watches: Vec::new(), rules: Vec::new() };
    enum Sec { None, Helper, Instructions, Watch(usize), Rules }
    let (mut sec, mut seen_helper, mut seen_instr, mut seen_rules) = (Sec::None, false, false, false);
    let mut free: Vec<(usize, &str)> = Vec::new();
    let flush = |sec: &Sec, free: &mut Vec<(usize, &str)>, doc: &mut HelperDoc| {
        let text = free.iter().map(|(_, l)| *l).collect::<Vec<_>>().join("\n").trim().to_string();
        match sec {
            Sec::Instructions => doc.instructions = text,
            Sec::Watch(i) => doc.watches[*i].orders = text,
            _ => {}
        }
        free.clear();
    };
    let mut in_free = false; // a watch's free text starts after its first blank line
    for (i, l) in lines.iter().enumerate().skip(end + 1) {
        let ln = i + 1;
        if let Some(h) = l.strip_prefix("## ") {
            flush(&sec, &mut free, &mut doc);
            in_free = false;
            let h = h.trim();
            if h == "Helper" {
                if std::mem::replace(&mut seen_helper, true) { e!(ln, "'## Helper' is there twice"); }
                sec = Sec::Helper;
            } else if h == "Instructions" {
                if std::mem::replace(&mut seen_instr, true) { e!(ln, "'## Instructions' is there twice"); }
                sec = Sec::Instructions;
                in_free = true;
            } else if h == "Rules" {
                if std::mem::replace(&mut seen_rules, true) { e!(ln, "'## Rules' is there twice"); }
                sec = Sec::Rules;
            } else if let Some(app) = h.strip_prefix("Watch ") {
                let app = app.trim();
                if app.is_empty() || app.chars().count() > wstore::MAX_APP_NAME {
                    e!(ln, "a watch needs an app name of 1 to {} characters", wstore::MAX_APP_NAME);
                }
                if doc.watches.iter().any(|w| w.app == app) {
                    e!(ln, "two watches have the app name '{app}'");
                }
                if doc.watches.len() >= wstore::MAX_WATCHES_PER_BOT {
                    e!(ln, "more than {} watches", wstore::MAX_WATCHES_PER_BOT);
                }
                doc.watches.push(WatchDoc { app: app.to_string(), package: String::new(), words: Vec::new(), per_day: wstore::DEFAULT_PER_DAY, orders: String::new() });
                sec = Sec::Watch(doc.watches.len() - 1);
            } else {
                e!(ln, "unknown heading '## {h}'.{}", suggest(h.split(' ').next().unwrap_or(h), &["Helper", "Instructions", "Watch", "Rules"]));
                sec = Sec::None;
            }
            continue;
        }
        match &sec {
            Sec::None => {
                if !l.trim().is_empty() {
                    e!(ln, "text before the first heading");
                }
            }
            Sec::Instructions => free.push((ln, l)),
            Sec::Helper => {
                if l.trim().is_empty() {
                    continue;
                }
                let Some((k, v)) = l.split_once(':') else { e!(ln, "not a fixed line: expected 'key: value'"); continue };
                let (k, v) = (k.trim(), v.trim());
                match k {
                    "voice" if v == "fish" || v == "potato" => doc.voice = v.to_string(),
                    "voice" => e!(ln, "voice must be fish or potato"),
                    "job" if v.chars().count() <= wstore::MAX_JOB => doc.job = v.to_string(),
                    "job" => e!(ln, "job is longer than {} characters", wstore::MAX_JOB),
                    _ => e!(ln, "unknown key '{k}'.{}", suggest(k, &HELPER_KEYS)),
                }
            }
            Sec::Watch(w) => {
                let w = *w;
                if in_free {
                    free.push((ln, l));
                } else if l.trim().is_empty() {
                    in_free = true;
                } else if let Some((k, v)) = l.split_once(':') {
                    let (k, v) = (k.trim(), v.trim());
                    match k {
                        "package" if wstore::valid_package(v) => doc.watches[w].package = v.to_string(),
                        "package" => e!(ln, "package is not an Android app package name"),
                        "words" => {
                            let words: Vec<String> = v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
                            if words.len() > wstore::MAX_KEYWORDS || words.iter().any(|x| x.chars().count() > wstore::MAX_KEYWORD) {
                                e!(ln, "at most {} words of {} characters", wstore::MAX_KEYWORDS, wstore::MAX_KEYWORD);
                            }
                            doc.watches[w].words = words;
                        }
                        "per day" => match v.parse::<u32>() {
                            Ok(n) if (1..=wstore::MAX_PER_DAY).contains(&n) => doc.watches[w].per_day = n,
                            _ => e!(ln, "per day must be 1 to {}", wstore::MAX_PER_DAY),
                        },
                        _ => e!(ln, "unknown key '{k}'.{}", suggest(k, &WATCH_KEYS)),
                    }
                } else {
                    e!(ln, "not a fixed line: expected 'key: value' (the orders go after a blank line)");
                }
            }
            Sec::Rules => {
                if l.trim().is_empty() {
                    continue;
                }
                let Some(r) = l.strip_prefix("- ") else { e!(ln, "a rule is a line that starts with '- '"); continue };
                if r.chars().count() > MAX_RULE || doc.rules.len() >= MAX_RULES {
                    e!(ln, "at most {MAX_RULES} rules of {MAX_RULE} characters");
                } else {
                    doc.rules.push(r.trim().to_string());
                }
            }
        }
    }
    flush(&sec, &mut free, &mut doc);
    if !seen_helper {
        e!(0, "the file needs a '## Helper' section");
    }
    if doc.voice.is_empty() {
        e!(0, "'## Helper' needs 'voice: fish' or 'voice: potato'");
    }
    if doc.instructions.chars().count() > MAX_INSTRUCTION_CHARS {
        e!(0, "the instructions are longer than {MAX_INSTRUCTION_CHARS} characters");
    }
    for w in &doc.watches {
        if w.package.is_empty() {
            e!(0, "the watch '{}' needs 'package:'", w.app);
        }
        if w.orders.chars().count() > wstore::MAX_JOB {
            e!(0, "the orders of '{}' are longer than {} characters", w.app, wstore::MAX_JOB);
        }
    }
    if errs.is_empty() { Ok(doc) } else { Err(errs) }
}

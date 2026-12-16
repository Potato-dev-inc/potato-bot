//! Facts: short dated hints about the owner ("goes to Sunrise High", "lives in Taipei"), never proof. One Markdown
//! file in the bot's vault, `nodes/life-facts.md`, so the brain's memory search finds it and a person can edit it:
//!
//! ```text
//! # Facts
//! - [school] Goes to Sunrise High | src=chat 2026-12-11 | at=1765440000000 ^fc-3f9a1c2e
//! ```
//!
//! A line is a fact only if it parses and ends in ` ^fc-<8 hex>`; every other line is kept as it is. A damaged (not UTF-8)
//! file is an error and is never overwritten. Nothing that looks like a secret is ever saved.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::{Fact, LifeError};
use crate::potato::store::{self, files_lock, StoreError, StoreResult};
use crate::secure_file;

pub const MAX_FACTS: usize = 50;
pub const MAX_TEXT: usize = 200;
const KINDS: [&str; 4] = ["school", "city", "work", "other"];
const HEADER: &str = "# Facts";

pub fn path(root: &Path, bot: &str) -> StoreResult<PathBuf> {
    Ok(store::vault_dir(root, bot)?.join("nodes").join("life-facts.md"))
}

pub fn is_id(id: &str) -> bool {
    id.len() == 11 && id.starts_with("fc-") && id[3..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// One line, no `|` or `^` (they are the file's own marks), no secrets the scrubber knows, cut to `max` characters.
pub(super) fn one_line(raw: &str, max: usize) -> String {
    let flat = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "/").replace('^', "");
    crate::companion::view::scrub(&flat, None).chars().take(max).collect::<String>().trim().to_string()
}

/// True for text that names or holds a secret: a password word, a key-like blob, or anything the scrubber would change.
pub fn looks_secret(text: &str) -> bool {
    let low = text.to_lowercase();
    const WORDS: [&str; 11] = ["password", "passcode", "passphrase", "pwd", "密碼", "密码", "口令", "token", "api key", "apikey", "secret"];
    WORDS.iter().any(|w| low.contains(w)) || holds_secret(text)
}

/// True for text that holds the secret itself: a card number, a key, or a value right after a word like "password" or "PIN".
/// Only naming one ("change my password") is fine: notebooks use this one.
pub fn holds_secret(text: &str) -> bool {
    static VALUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:\b(?:password|passcode|passphrase|pwd|pw|pin|cvv2?|cvc2?|otp|api ?key|(?:one[- ]time|verification|security) code)\b|密碼|密码|口令|驗證碼|验证码|安全碼|安全码)",
            r"(?:\s+code)?\s*(?:[:：=]\s*\S{3,}|(?:\bis\b|\bwas\b|是|為|为)\s*\S*[0-9!@#$%&*]\S*|\S{3,}[0-9]\S*|\S*[0-9]\S{2,})"
        ))
        .expect("secret value pattern")
    });
    static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9](?:[ -]?[0-9]){12,18}").expect("card number pattern"));
    let card = |m: &str| {
        let d: Vec<u32> = m.chars().filter_map(|c| c.to_digit(10)).collect();
        d.iter().rev().enumerate().map(|(i, n)| if i % 2 == 1 { if n * 2 > 9 { n * 2 - 9 } else { n * 2 } } else { *n }).sum::<u32>() % 10 == 0
    };
    let blob = |w: &str| {
        w.chars().count() >= 24
            && w.chars().all(|c| c.is_ascii_alphanumeric() || "+/=_-".contains(c))
            && w.chars().any(|c| c.is_ascii_digit())
            && w.chars().any(|c| c.is_ascii_alphabetic())
    };
    VALUE.is_match(text) || DIGITS.find_iter(text).any(|m| card(m.as_str())) || text.split_whitespace().any(blob) || crate::companion::view::scrub(text, None) != text
}

fn parse_line(line: &str) -> Option<Fact> {
    let rest = line.strip_prefix("- [")?;
    let (kind, rest) = rest.split_once("] ")?;
    let at = rest.rfind(" ^fc-")?;
    let id = &rest[at + 2..];
    if !is_id(id) || !KINDS.contains(&kind) {
        return None;
    }
    let mut parts = rest[..at].split(" | ");
    let text = parts.next()?.to_string();
    let (mut source, mut saved_at) = ("hand".to_string(), 0);
    for p in parts {
        if let Some(s) = p.strip_prefix("src=") {
            source = s.to_string();
        } else if let Some(n) = p.strip_prefix("at=") {
            saved_at = n.parse().unwrap_or(0);
        }
    }
    Some(Fact { id: id.to_string(), text, kind: kind.to_string(), source, saved_at })
}

fn render(f: &Fact) -> String {
    format!("- [{}] {} | src={} | at={} ^{}", f.kind, f.text, f.source, f.saved_at, f.id)
}

fn read(file: &Path) -> StoreResult<String> {
    match fs::read(file) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| LifeError::Damaged.err("The facts file is damaged, so it was left as it is.")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(StoreError::new("POTATO_LIFE_DAMAGED", format!("Could not read the facts: {e}."))),
    }
}

fn write(file: &Path, lines: &[String]) -> StoreResult<()> {
    let mut text = lines.join("\n");
    text.push('\n');
    secure_file::write_private(file, &text).map_err(|e| StoreError::new("POTATO_LIFE_DAMAGED", e))
}

fn lines_of(file: &Path) -> StoreResult<Vec<String>> {
    let mut lines: Vec<String> = read(file)?.lines().map(str::to_string).collect();
    if lines.is_empty() {
        lines = vec![HEADER.to_string(), String::new()];
    }
    Ok(lines)
}

pub fn list(root: &Path, bot: &str) -> StoreResult<Vec<Fact>> {
    store::require_bot(root, bot)?;
    Ok(read(&path(root, bot)?)?.lines().filter_map(parse_line).collect())
}

/// Saves a fact. `who` is the channel word the app chose (`chat` or `PC`), never the model's. The same text twice returns
/// the first fact.
pub fn save(root: &Path, bot: &str, text: &str, kind: &str, who: &str, today: &str, now: i64) -> StoreResult<Fact> {
    let _files = files_lock();
    store::require_bot(root, bot)?;
    if looks_secret(text) {
        return Err(LifeError::Secret.err("That looks like a password or a key, so it was not saved. Never put secrets in a fact."));
    }
    let clean = one_line(text, MAX_TEXT);
    if clean.is_empty() {
        return Err(LifeError::Empty.err("Write the fact first."));
    }
    let kind = if KINDS.contains(&kind) { kind } else { "other" };
    let file = path(root, bot)?;
    let mut lines = lines_of(&file)?;
    let have: Vec<Fact> = lines.iter().filter_map(|l| parse_line(l)).collect();
    if let Some(old) = have.iter().find(|f| f.text.to_lowercase() == clean.to_lowercase()) {
        return Ok(old.clone());
    }
    if have.len() >= MAX_FACTS {
        return Err(LifeError::Full.err(format!("There are already {MAX_FACTS} facts. Forget some first.")));
    }
    let fact = Fact { id: format!("fc-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]), text: clean, kind: kind.into(), source: format!("{who} {today}"), saved_at: now };
    lines.push(render(&fact));
    write(&file, &lines)?;
    Ok(fact)
}

pub fn forget(root: &Path, bot: &str, id: &str) -> StoreResult<()> {
    let _files = files_lock();
    store::require_bot(root, bot)?;
    let file = path(root, bot)?;
    let mut lines = lines_of(&file)?;
    let before = lines.len();
    lines.retain(|l| parse_line(l).map_or(true, |f| f.id != id));
    if lines.len() == before {
        return Err(LifeError::NotFound.err("No fact has that id. Call life_list to see the ids."));
    }
    write(&file, &lines)
}

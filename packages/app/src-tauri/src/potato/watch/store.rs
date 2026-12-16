//! The file behind phone wake-ups: `<root>/watches.json` holds the watches, the notifications already seen, and the
//! groups waiting for their wake. Every function is pure: the clock, the local day and the minute of the day are
//! passed in, so the tests need no real time. Nothing here logs or traces a title or text (they come from outside).
//!
//! The filter has no AI. A notification is checked, hashed, and joins a 20 second group of its watch; one wake turn
//! starts per group (`claim` writes before anything is sent, so a restart can never send a group twice).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::live;
use super::{PhoneEvent, Watch};
use crate::potato::rooms::store::{self as rstore, Room};
use crate::potato::store::{self, StoreError, StoreResult};
use crate::potato::bot_settings;

/// 2: live cards and rules. A build that only knows 1 refuses the file instead of writing over them.
pub const FILE_VERSION: u32 = 2;
pub const MAX_WATCHES_PER_BOT: usize = 20;
pub const MAX_EVENTS_PER_CALL: usize = 20;
pub const MAX_APP_NAME: usize = 80;
pub const MAX_JOB: usize = 500;
pub const MAX_PACKAGE: usize = 200;
pub const MAX_ID: usize = 200;
pub const MAX_KEYWORDS: usize = 10;
pub const MAX_KEYWORD: usize = 60;
/// Looks of one watch a day. A look is one short turn with no computer; most end in nothing.
pub const MAX_PER_DAY: u32 = 50;
pub const DEFAULT_PER_DAY: u32 = 20;
/// Looks of one bot a day, all its watches together.
pub const BOT_LOOKS_PER_DAY: u32 = 60;
pub const MAX_TITLE: usize = 200;
pub const MAX_TEXT: usize = 1_000;
/// How many events of a group are kept (the newest); the rest are only counted.
pub const MAX_HELD: usize = 20;
/// A group waits this long for more events before it wakes the bot.
pub const GROUP_MS: i64 = 20_000;
/// The least time between two looks of one watch, by how many looks came in a row: a chat storm is a few looks, not fifty.
pub const GAPS_MS: [i64; 5] = [60_000, 2 * 60_000, 5 * 60_000, 10 * 60_000, 15 * 60_000];
/// After this long without a look the row starts again.
pub const CALM_MS: i64 = 30 * 60_000;
pub const MAX_AGE_MS: i64 = 24 * 3_600_000;
pub const MAX_FUTURE_MS: i64 = 10 * 60_000;
pub const SEEN_KEEP_MS: i64 = 3 * 86_400_000;
pub const MAX_SEEN: usize = 4_000;
/// The app's own package: a wake-up on it would loop (the wake shows a notification, which wakes again).
pub const OWN_PACKAGE: &str = "xyz.v7ren.potatobot";

const INVALID: &str = "POTATO_WATCH_INVALID";
const FULL: &str = "POTATO_WATCH_FULL";
const NOT_FOUND: &str = "POTATO_WATCH_NOT_FOUND";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Seen {
    pub key: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Held {
    pub title: Option<String>,
    pub text: Option<String>,
    pub hidden: bool,
    pub posted_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Group {
    pub id: String,
    pub watch: String,
    /// The bot that looks: the watch's own, or one of its group.
    pub bot: String,
    pub first_at: i64,
    pub sent_at: Option<i64>,
    pub held: Vec<Held>,
    /// Events past the kept ones: only counted, their text is gone.
    pub more: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct File {
    pub v: u32,
    pub watches: Vec<Watch>,
    pub seen: Vec<Seen>,
    pub groups: Vec<Group>,
    /// The live cards (`live.rs`). A file from before them has none.
    pub cards: Vec<live::LiveCard>,
    /// Today's looks per bot.
    pub looks: BTreeMap<String, u32>,
    /// The local day `woke_today` counts for.
    pub day: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Intake {
    /// Ids the phone may stop sending.
    pub accepted: Vec<String>,
    /// A group is waiting: look again soon.
    pub waiting: bool,
}

pub fn path(root: &Path) -> PathBuf {
    root.join("watches.json")
}

fn invalid(message: &str) -> StoreError {
    StoreError::new(INVALID, message)
}

/// A missing file is empty; a damaged one is an error and is never overwritten.
pub(super) fn load(root: &Path) -> StoreResult<File> {
    match store::read_json::<File>(&path(root), "watches.json")? {
        None => Ok(File { v: FILE_VERSION, ..File::default() }),
        Some(f) if f.v > FILE_VERSION => Err(invalid("watches.json was written by a newer Puppet Master.")),
        Some(f) => Ok(f),
    }
}

/// Load, change, and write once, only when something changed. An `Err` from the change writes nothing.
pub(super) fn edit<R>(root: &Path, change: impl FnOnce(&mut File) -> StoreResult<R>) -> StoreResult<R> {
    let _files = store::files_lock();
    let mut file = load(root)?;
    let before = file.clone();
    let out = change(&mut file)?;
    if file != before {
        file.v = FILE_VERSION;
        store::write_json(&path(root), &file, "watches.json")?;
    }
    Ok(out)
}

/// A new local day starts every count at zero.
fn roll_day(file: &mut File, day: &str) {
    // With no watch there is nothing to count, and no file should appear for it.
    if file.day != day && !file.watches.is_empty() {
        file.day = day.to_string();
        file.looks.clear();
        file.watches.iter_mut().for_each(new_day);
    }
}

fn new_day(w: &mut Watch) {
    (w.woke_today, w.dismissed_today, w.asked_today, w.worked_today, w.ignored_today) = (0, 0, 0, 0, 0);
}

/// Who can look: bots that exist and are not archived, and the groups with the members that answer there.
struct Who {
    bots: HashSet<String>,
    rooms: Vec<Room>,
    /// Bots that talk through the owner's own agents: they are off in groups.
    agents: HashSet<String>,
}

impl Who {
    fn load(root: &Path) -> StoreResult<Who> {
        let archived = store::load_archived(root)?;
        let bots: HashSet<String> = store::load_bots(root)?.into_iter().map(|b| b.id).filter(|id| !archived.contains(id)).collect();
        // A damaged group list: its watches rest, the others go on.
        let rooms = rstore::load_rooms(root).unwrap_or_default();
        let agents = if rooms.is_empty() {
            HashSet::new()
        } else {
            let brain = store::load_settings(root)?.brain;
            bots.iter().filter(|b| bot_settings::load(root, b).map_or(true, |own| bot_settings::effective_brain(brain, &own).is_own_agent())).cloned().collect()
        };
        Ok(Who { bots, rooms, agents })
    }

    fn room(&self, id: &str) -> Option<&Room> {
        self.rooms.iter().find(|r| r.id == id)
    }

    /// The one bot that looks for this watch. `None`: the bot or the group is gone, or nobody in it can.
    fn looker(&self, w: &Watch) -> Option<String> {
        match &w.room {
            None => self.bots.contains(&w.bot).then(|| w.bot.clone()),
            Some(room) => {
                let room = self.room(room)?;
                room.bot_ids.iter().find(|b| self.bots.contains(*b) && room.bot_listens(b) && !self.agents.contains(*b)).cloned()
            }
        }
    }
}

/// May this watch look again today?
fn looks_left(w: &Watch, looks: &BTreeMap<String, u32>, bot: &str) -> bool {
    w.woke_today < w.max_per_day && looks.get(bot).copied().unwrap_or(0) < BOT_LOOKS_PER_DAY
}

/// When a waiting group of this watch may be looked at. A last look in the future (the PC's clock was ahead) does not count.
fn ready_at(w: &Watch, first_at: i64, now: i64) -> i64 {
    let gap = GAPS_MS[(w.streak as usize).min(GAPS_MS.len() - 1)];
    (first_at + GROUP_MS).max(w.last_woke_at.filter(|last| *last <= now).map_or(0, |last| last + gap))
}

// ---- text and shapes ------------------------------------------------------------------------------------------------

/// Text without the characters a person cannot see but a model reads: zero-width, fillers, tags, variation selectors past
/// the first 16, direction changes and controls (`handoff::store::banned`, the list for a job from another AI). Line breaks and tabs stay. A zero-width joiner stays between two non-ASCII characters (emoji).
pub fn visible(raw: &str) -> String {
    const JOINER: char = '\u{200D}';
    let hidden = |c: char| c != JOINER && super::super::handoff::store::banned(c);
    let chars: Vec<char> = raw.chars().filter(|c| !hidden(*c)).collect();
    let joins = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(|c| !c.is_ascii() && *c != JOINER);
    chars.iter().enumerate().filter(|(i, c)| **c != JOINER || (joins(i.checked_sub(1)) && joins(Some(i + 1)))).map(|(_, c)| *c).collect()
}

/// One line of visible characters, secrets scrubbed. Not cut: callers check or cut the length.
pub fn clean(raw: &str) -> String {
    let plain = visible(&raw.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect::<String>());
    let one_line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::companion::view::scrub(&one_line, None)
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// `^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z0-9_]+)+$`, up to 200 characters.
pub fn valid_package(p: &str) -> bool {
    let mut parts = p.split('.');
    let first = parts.next().unwrap_or("");
    let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    p.len() <= MAX_PACKAGE && first.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && word(first) && p.contains('.') && parts.all(word)
}

fn is_own(p: &str) -> bool {
    p == OWN_PACKAGE || p.strip_prefix(OWN_PACKAGE).is_some_and(|rest| rest.starts_with('.'))
}

/// "HH:MM" and nothing else, as minutes of the day.
pub fn parse_time(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' || ![0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit()) {
        return None;
    }
    let (h, m) = (s[..2].parse::<u32>().ok()?, s[3..].parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Inside quiet hours? From is inclusive, to is exclusive; the span may cross midnight.
fn quiet_now(w: &Watch, minute: u32) -> bool {
    match (w.quiet_from.as_deref().and_then(parse_time), w.quiet_to.as_deref().and_then(parse_time)) {
        (Some(a), Some(b)) if a < b => a <= minute && minute < b,
        (Some(a), Some(b)) if a > b => minute >= a || minute < b,
        _ => false,
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..16].to_string()
}

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

// ---- watches --------------------------------------------------------------------------------------------------------

fn text_field(patch: &Value, key: &str, max: usize, what: &str) -> StoreResult<Option<String>> {
    let Some(v) = patch.get(key) else { return Ok(None) };
    let s = clean(v.as_str().ok_or_else(|| invalid(&format!("{what} must be text.")))?);
    if s.is_empty() || s.chars().count() > max {
        return Err(invalid(&format!("{what} must be 1 to {max} characters.")));
    }
    Ok(Some(s))
}

/// As `text_field`, for words that may be left empty (`""` and `null` clear them).
fn words_field(patch: &Value, key: &str, what: &str) -> StoreResult<Option<String>> {
    match patch.get(key) {
        Some(Value::Null) => Ok(Some(String::new())),
        Some(Value::String(s)) if clean(s).is_empty() => Ok(Some(String::new())),
        _ => text_field(patch, key, MAX_JOB, what),
    }
}

/// New orders after the ones that are there. Both stay word for word.
pub fn join_orders(old: &str, new: &str) -> String {
    match (old.trim(), new.trim()) {
        ("", new) => new.to_string(),
        (old, "") => old.to_string(),
        (old, new) if old.ends_with(['.', '。', '!', '！', '?', '？', ';', '；']) => format!("{old} {new}"),
        (old, new) => format!("{old}; {new}"),
    }
}

/// The bot's own watch for the app the owner names in chat: the same name, else the only one whose name or package holds it.
pub fn find_app(root: &Path, bot: &str, app: &str) -> StoreResult<Option<Watch>> {
    let _files = store::files_lock();
    let want = clean(app).to_lowercase();
    let mine: Vec<Watch> = load(root)?.watches.into_iter().filter(|w| w.room.is_none() && w.bot == bot).collect();
    if let Some(same) = mine.iter().find(|w| w.app_name.to_lowercase() == want) {
        return Ok(Some(same.clone()));
    }
    // A whole word in Latin letters ("Line" is not in "Airline"), any two characters elsewhere.
    let holds = |text: &str, part: &str| {
        let long = part.chars().count() >= 2;
        long && if part.is_ascii() { text.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == part) } else { text.contains(part) }
    };
    let near = |w: &&Watch| {
        let name = w.app_name.to_lowercase();
        holds(&name, &want) || holds(&want, &name) || holds(&w.package.to_lowercase(), &want)
    };
    let mut hits = mine.iter().filter(near);
    Ok(hits.next().filter(|_| hits.next().is_none()).cloned())
}

/// `Some(None)` = the patch clears it, `None` = not sent.
fn optional(patch: &Value, key: &str) -> StoreResult<Option<Option<String>>> {
    match patch.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) => Ok(Some(Some(s.clone()))),
        Some(_) => Err(invalid("A value of the wake-up has the wrong type.")),
    }
}

fn keywords(v: &Value) -> StoreResult<Vec<String>> {
    let list = v.as_array().ok_or_else(|| invalid("Words must be a list."))?;
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let k = clean(item.as_str().ok_or_else(|| invalid("Each word must be text."))?);
        if k.is_empty() || k.chars().count() > MAX_KEYWORD {
            return Err(invalid(&format!("Each word must be 1 to {MAX_KEYWORD} characters.")));
        }
        if !out.iter().any(|o| o.to_lowercase() == k.to_lowercase()) {
            out.push(k);
        }
    }
    if out.len() > MAX_KEYWORDS {
        return Err(invalid(&format!("Use at most {MAX_KEYWORDS} words.")));
    }
    Ok(out)
}

pub fn is_notebook(s: &str) -> bool {
    s.strip_prefix("lf-").is_some_and(|h| h.len() == 8 && h.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')))
}

/// The rules of `save` for a wake-up the bot proposes in the chat, checked before the card: app name, orders, words, notebook.
pub fn check_draft(patch: &Value) -> StoreResult<(String, String, Vec<String>, Option<String>)> {
    let app = text_field(patch, "appName", MAX_APP_NAME, "The app name")?.ok_or_else(|| invalid("A wake-up needs an app name."))?;
    let orders = words_field(patch, "orders", "The orders")?.unwrap_or_default();
    let words = patch.get("keywords").filter(|v| !v.is_null()).map(keywords).transpose()?.unwrap_or_default();
    let notebook = optional(patch, "notebook")?.flatten();
    if notebook.as_deref().is_some_and(|n| !is_notebook(n)) {
        return Err(invalid("That is not a notebook."));
    }
    Ok((app, orders, words, notebook))
}

/// Makes a watch (no `id`) or changes the sent fields of one. One app has one watch per bot or group: a new one for an app that
/// is there changes that one. The server owns the id, the counts and the times.
pub fn save(root: &Path, patch: &Value, id: Option<&str>, _now: i64, day: &str) -> StoreResult<Watch> {
    if !patch.is_object() {
        return Err(invalid("That is not a wake-up."));
    }
    edit(root, |file| {
        roll_day(file, day);
        let who = Who::load(root)?;
        let bot = optional(patch, "bot")?.flatten().filter(|b| !b.is_empty());
        let room = optional(patch, "room")?.flatten().filter(|r| !r.is_empty());
        if id.is_none() && bot.is_some() == room.is_some() {
            return Err(invalid("A wake-up needs one bot or one group."));
        }
        let package = optional(patch, "package")?.flatten().map(|p| p.trim().to_string()).unwrap_or_default();
        let at = match id {
            Some(id) => Some(file.watches.iter().position(|w| w.id == id).ok_or_else(|| StoreError::new(NOT_FOUND, "There is no such wake-up."))?),
            None => file.watches.iter().position(|w| !package.is_empty() && w.package == package && w.room == room && w.bot == bot.as_deref().unwrap_or("")),
        };
        let mut w = match at {
            Some(i) => file.watches[i].clone(),
            None if patch.get("appName").is_none() => return Err(invalid("A wake-up needs an app name.")),
            None => Watch { id: new_id(), bot: bot.clone().unwrap_or_default(), room: room.clone(), ..Watch::default() },
        };
        if bot.is_some_and(|b| b != w.bot) || room.is_some_and(|r| w.room.as_ref() != Some(&r)) {
            return Err(invalid("A wake-up cannot move to another bot or group."));
        }
        match &w.room {
            Some(room) if who.room(room).is_none() => return Err(invalid("No group has that name.")),
            None if !who.bots.contains(&w.bot) => return Err(invalid("No bot has that name, or it is archived.")),
            _ => {}
        }
        if at.is_none() && file.watches.iter().filter(|x| x.bot == w.bot && x.room == w.room).count() >= MAX_WATCHES_PER_BOT {
            return Err(StoreError::new(FULL, format!("A bot can have {MAX_WATCHES_PER_BOT} wake-ups. Remove one first.")));
        }
        if let Some(v) = text_field(patch, "appName", MAX_APP_NAME, "The app name")? {
            w.app_name = v;
        }
        if let Some(v) = words_field(patch, "job", "The job")? {
            w.job = v;
        }
        if let Some(v) = words_field(patch, "orders", "The orders")? {
            w.orders = v;
        }
        if let Some(Some(p)) = optional(patch, "package")? {
            let p = p.trim().to_string();
            if !p.is_empty() && !valid_package(&p) {
                return Err(invalid("That is not an Android app package name."));
            }
            if is_own(&p) {
                return Err(invalid("A wake-up cannot watch Potato itself."));
            }
            // The phone found the app of a watch made in chat, and that app already has one: the orders go there.
            let twin = at.filter(|_| w.package.is_empty() && !p.is_empty()).and_then(|i| file.watches.iter().position(|x| x.id != file.watches[i].id && x.package == p && x.bot == w.bot && x.room == w.room));
            if let Some(twin) = twin {
                let orders = join_orders(&file.watches[twin].orders, &w.orders);
                if orders.chars().count() > MAX_JOB {
                    return Err(invalid(&format!("The orders must be 1 to {MAX_JOB} characters.")));
                }
                file.watches[twin].orders = orders;
                let kept = file.watches[twin].clone();
                file.watches.retain(|x| x.id != w.id);
                return Ok(kept);
            }
            w.package = p;
        }
        // The owner's switch in the watch's settings: a rule leaves the list.
        if let Some(v) = patch.get("removeRules") {
            let gone = v.as_array().ok_or_else(|| invalid("Rules to remove must be a list."))?;
            w.rules.retain(|r| !gone.iter().any(|g| g.as_str() == Some(r.id.as_str())));
        }
        if let Some(v) = patch.get("keywords") {
            w.keywords = keywords(v)?;
        }
        if let Some(v) = patch.get("maxPerDay") {
            let n = v.as_u64().filter(|n| (1..=MAX_PER_DAY as u64).contains(n)).ok_or_else(|| invalid(&format!("Looks per day must be 1 to {MAX_PER_DAY}.")))?;
            w.max_per_day = n as u32;
        }
        if let Some(v) = patch.get("enabled") {
            w.enabled = v.as_bool().ok_or_else(|| invalid("On or off must be true or false."))?;
        }
        if let Some(v) = optional(patch, "notebook")? {
            if v.as_deref().is_some_and(|n| !is_notebook(n)) {
                return Err(invalid("That is not a notebook."));
            }
            w.notebook = v;
        }
        for (key, slot) in [("quietFrom", &mut w.quiet_from), ("quietTo", &mut w.quiet_to)] {
            if let Some(v) = optional(patch, key)? {
                if v.as_deref().is_some_and(|t| parse_time(t).is_none()) {
                    return Err(invalid("Quiet hours must look like 22:00."));
                }
                *slot = v;
            }
        }
        if w.quiet_from.is_some() != w.quiet_to.is_some() || (w.quiet_from.is_some() && w.quiet_from == w.quiet_to) {
            return Err(invalid("Quiet hours need two different times, or none."));
        }
        match at {
            Some(i) => file.watches[i] = w.clone(),
            None => file.watches.push(w.clone()),
        }
        Ok(w)
    })
}

/// Every watch, or those of one bot (the groups it is in count too).
pub fn list(root: &Path, bot: Option<&str>, day: &str) -> StoreResult<Vec<Watch>> {
    let _files = store::files_lock();
    let mut file = load(root)?;
    if file.watches.is_empty() {
        return Ok(Vec::new());
    }
    if file.day != day {
        file.looks.clear();
        file.watches.iter_mut().for_each(new_day);
    }
    let who = Who::load(root)?;
    for w in &mut file.watches {
        w.room_name = w.room.as_deref().and_then(|r| who.room(r)).map(|r| r.name.clone());
        let bot = who.looker(w);
        w.nobody = bot.is_none();
        w.bot_limit = bot.is_some_and(|b| file.looks.get(&b).copied().unwrap_or(0) >= BOT_LOOKS_PER_DAY);
    }
    let mine = |w: &Watch, b: &str| w.bot == b || w.room.as_deref().and_then(|r| who.room(r)).is_some_and(|r| r.bot_ids.iter().any(|m| m == b));
    Ok(file.watches.into_iter().filter(|w| bot.is_none_or(|b| mine(w, b))).collect())
}

/// What the phone may send: packages of enabled watches that somebody can look at.
pub fn packages(root: &Path) -> StoreResult<Vec<String>> {
    let _files = store::files_lock();
    let (file, who) = (load(root)?, Who::load(root)?);
    let mut out: Vec<String> = file.watches.iter().filter(|w| w.enabled && !w.package.is_empty() && who.looker(w).is_some()).map(|w| w.package.clone()).collect();
    out.sort();
    out.dedup();
    Ok(out)
}

/// Removes a watch and its groups that were not sent.
pub fn remove(root: &Path, id: &str) -> StoreResult<()> {
    edit(root, |file| {
        let n = file.watches.len();
        file.watches.retain(|w| w.id != id);
        if file.watches.len() == n {
            return Err(StoreError::new(NOT_FOUND, "There is no such wake-up."));
        }
        file.groups.retain(|g| g.watch != id || g.sent_at.is_some());
        file.cards.retain(|c| c.watch != id);
        Ok(())
    })
}

pub fn forget_bot(root: &Path, bot: &str) -> StoreResult<()> {
    edit(root, |file| {
        file.watches.retain(|w| w.bot != bot);
        file.groups.retain(|g| g.bot != bot);
        file.cards.retain(|c| c.bot != bot);
        Ok(())
    })
}

pub fn forget_room(root: &Path, room: &str) -> StoreResult<()> {
    edit(root, |file| {
        let gone: HashSet<String> = file.watches.iter().filter(|w| w.room.as_deref() == Some(room)).map(|w| w.id.clone()).collect();
        file.watches.retain(|w| !gone.contains(&w.id));
        file.groups.retain(|g| !gone.contains(&g.watch));
        file.cards.retain(|c| !gone.contains(&c.watch));
        Ok(())
    })
}

/// How a look ended, for the day's counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Dismissed,
    Asked,
    Worked,
}

pub fn count(root: &Path, watch: &str, outcome: Outcome, day: &str) -> StoreResult<()> {
    edit(root, |file| {
        roll_day(file, day);
        if let Some(w) = file.watches.iter_mut().find(|w| w.id == watch) {
            *match outcome {
                Outcome::Dismissed => &mut w.dismissed_today,
                Outcome::Asked => &mut w.asked_today,
                Outcome::Worked => &mut w.worked_today,
            } += 1;
        }
        Ok(())
    })
}

// ---- the filter -----------------------------------------------------------------------------------------------------

/// Forgets notifications that wait or were cut off, with their text: of one bot, or of all. `keep` are the groups of wakes that
/// run now. The watches stay.
pub fn forget_groups(root: &Path, bot: Option<&str>, keep: &[String]) -> StoreResult<()> {
    edit(root, |file| {
        file.groups.retain(|g| keep.contains(&g.id) || bot.is_some_and(|b| g.bot != b));
        // The switch is off: the text of the rows goes too.
        file.cards.retain(|c| bot.is_some_and(|b| c.bot != b));
        Ok(())
    })
}

/// The filter of the phone's notifications. In order, per event and watch: shape, age, a watch for the package, words,
/// seen before, the day's limit, then the group. The whole batch is written once.
pub fn intake(root: &Path, device: &str, events: Vec<PhoneEvent>, now: i64, day: &str) -> StoreResult<Intake> {
    edit(root, |file| {
        roll_day(file, day);
        let who = Who::load(root)?;
        file.seen.retain(|s| s.at > now - SEEN_KEEP_MS);
        live::prune(file, now);
        let mut seen: HashSet<String> = file.seen.iter().map(|s| s.key.clone()).collect();
        let mut out = Intake::default();
        for e in events {
            if e.id.is_empty() || e.id.chars().count() > MAX_ID {
                continue; // nothing to accept: the phone has no usable id
            }
            out.accepted.push(e.id.clone());
            if e.package.is_empty() || e.package.len() > MAX_PACKAGE || is_own(&e.package) || e.posted_at < now - MAX_AGE_MS || e.posted_at > now + MAX_FUTURE_MS {
                continue;
            }
            let ids: Vec<usize> = (0..file.watches.len()).filter(|&i| file.watches[i].enabled && file.watches[i].package == e.package && who.looker(&file.watches[i]).is_some()).collect();
            if ids.is_empty() {
                continue;
            }
            // Cut before the cleaning too: a long text from outside must not cost the PC time.
            let short = |raw: &Option<String>, max: usize| raw.as_deref().filter(|_| !e.hidden).map(|t| cut(&clean(&cut(t, 4 * max)), max)).filter(|t| !t.is_empty());
            let (title, text) = (short(&e.title, MAX_TITLE), short(&e.text, MAX_TEXT));
            let hidden = title.is_none() && text.is_none();
            let haystack = format!("{} {}", title.as_deref().unwrap_or(""), text.as_deref().unwrap_or("")).to_lowercase();
            for i in ids {
                let w = file.watches[i].clone();
                let Some(bot) = who.looker(&w) else { continue };
                if !hidden && !w.keywords.is_empty() && !w.keywords.iter().any(|k| haystack.contains(&k.to_lowercase())) {
                    continue;
                }
                let by_id = hash(&[&w.id, device, &e.id]);
                let by_content = hash(&[&w.id, &e.package, title.as_deref().unwrap_or(""), text.as_deref().unwrap_or(""), &e.posted_at.to_string()]);
                let known = seen.contains(&by_id) || seen.contains(&by_content);
                for key in [by_id, by_content] {
                    if seen.insert(key.clone()) {
                        file.seen.push(Seen { key, at: now });
                    }
                }
                if known {
                    continue;
                }
                // A group's watch has no live card (its chat gets the old question). Otherwise a rule drops the event before any card,
                // and a kept one joins the card at once: no AI, no look limit.
                let live_card = w.room.is_none();
                let tag = live::tag_of(&e);
                if live_card && live::ruled_out(&w, &tag) {
                    file.watches[i].ignored_today += 1;
                    continue;
                }
                let waiting = file.groups.iter().position(|g| g.watch == w.id && g.sent_at.is_none());
                if live_card {
                    let line = (!hidden).then(|| [title.as_deref(), text.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(": "));
                    let group = waiting.map(|g| file.groups[g].id.clone());
                    live::append(file, &w.id, &bot, now, e.posted_at, line, tag, group.as_deref());
                }
                if waiting.is_none() && !looks_left(&w, &file.looks, &bot) {
                    continue;
                }
                let g = match waiting {
                    Some(g) => g,
                    None => {
                        file.groups.push(Group { id: new_id(), watch: w.id.clone(), bot, first_at: now, sent_at: None, held: Vec::new(), more: 0 });
                        file.groups.len() - 1
                    }
                };
                let group = &mut file.groups[g];
                if live_card {
                    let gid = group.id.clone();
                    live::join_group(file, &w.id, &gid);
                }
                let group = &mut file.groups[g];
                group.held.push(Held { title: title.clone(), text: text.clone(), hidden, posted_at: e.posted_at });
                if group.held.len() > MAX_HELD {
                    group.held.remove(0);
                    group.more += 1;
                }
                file.watches[i].last_seen_at = Some(now);
                out.waiting = true;
            }
        }
        if file.seen.len() > MAX_SEEN {
            let extra = file.seen.len() - MAX_SEEN;
            file.seen.drain(..extra);
        }
        Ok(out)
    })
}

/// Groups whose waiting time is over (`ready_at`) and whose watch may wake now. Quiet hours hold a group until they end. Groups that
/// can never be sent (too old, the watch or bot gone or off, over the day's limit) are dropped here. A group from the future (the
/// PC's clock was ahead) is due: it would block its watch.
pub fn due(root: &Path, now: i64, day: &str, minute: u32) -> StoreResult<Vec<Group>> {
    edit(root, |file| {
        roll_day(file, day);
        live::prune(file, now);
        let who = Who::load(root)?;
        let (watches, looks) = (file.watches.clone(), file.looks.clone());
        file.groups.retain_mut(|g| {
            if g.first_at < now - MAX_AGE_MS {
                return false;
            }
            if g.sent_at.is_some() {
                return true;
            }
            // Asked again: the bot of a group may have changed since the notification came.
            let found = watches.iter().find(|w| w.id == g.watch && w.enabled).and_then(|w| who.looker(w).filter(|b| looks_left(w, &looks, b)));
            let can = found.is_some();
            g.bot = found.unwrap_or_default();
            can
        });
        let ready = |g: &Group| watches.iter().any(|w| w.id == g.watch && (g.first_at > now || now >= ready_at(w, g.first_at, now)) && !quiet_now(w, minute));
        Ok(file.groups.iter().filter(|g| g.sent_at.is_none() && ready(g)).cloned().collect())
    })
}

/// Takes a group to send, at most once: sent_at, the day's count and the last wake are written before this returns.
pub fn claim(root: &Path, group_id: &str, now: i64, day: &str) -> StoreResult<Option<(Watch, Group)>> {
    edit(root, |file| {
        roll_day(file, day);
        let Some(g) = file.groups.iter().position(|g| g.id == group_id && g.sent_at.is_none()) else { return Ok(None) };
        let who = Who::load(root)?;
        let found = file.watches.iter().enumerate().filter(|(_, w)| w.id == file.groups[g].watch && w.enabled).find_map(|(i, w)| who.looker(w).filter(|b| looks_left(w, &file.looks, b)).map(|b| (i, b)));
        let Some((at, bot)) = found else {
            file.groups.remove(g);
            return Ok(None);
        };
        *file.looks.entry(bot.clone()).or_default() += 1;
        file.groups[g].sent_at = Some(now);
        file.groups[g].bot = bot;
        let w = &mut file.watches[at];
        w.streak = if w.last_woke_at.is_some_and(|last| last <= now && now - last < CALM_MS) { w.streak + 1 } else { 0 };
        w.woke_today += 1;
        w.last_woke_at = Some(now);
        Ok(Some((w.clone(), file.groups[g].clone())))
    })
}

/// The wake is over: the group and its text are deleted.
pub fn finish(root: &Path, group_id: &str) -> StoreResult<()> {
    edit(root, |file| {
        file.groups.retain(|g| g.id != group_id);
        Ok(())
    })
}

/// After a start of the app: groups that were sent but never finished are removed and returned (never sent again).
pub fn abandoned(root: &Path) -> StoreResult<Vec<Group>> {
    edit(root, |file| {
        let (gone, kept) = std::mem::take(&mut file.groups).into_iter().partition(|g: &Group| g.sent_at.is_some());
        file.groups = kept;
        Ok(gone)
    })
}

/// When the next waiting group is due.
pub fn next_look(root: &Path, now: i64) -> StoreResult<Option<i64>> {
    let _files = store::files_lock();
    let file = load(root)?;
    let at = |g: &Group| file.watches.iter().find(|w| w.id == g.watch).map_or(g.first_at + GROUP_MS, |w| ready_at(w, g.first_at, now));
    Ok(file.groups.iter().filter(|g| g.sent_at.is_none()).map(at).min())
}

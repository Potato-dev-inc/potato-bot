//! Live cards: ONE card per watch in the bot's chat. A notification adds a plain row at once (no AI); the bot's look rewrites the
//! headline and the one-line summary, at most every `TIDY_MS`. The buttons are a fixed set (`BUTTONS`), decided here: nothing a
//! notification says can add one. Rules ("Stop waking me for ...") match only on the phone's own category or channel, never on text.
//! Rows live in `watches.json` next to the groups, under the same lock, and go when the card is pruned or the watch is erased.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::store::{self as wstore, File, edit, load};
use super::{PhoneEvent, Watch};
use crate::potato::cards::WakeAsk;
use crate::potato::store::{self, StoreError, StoreResult};

pub const MAX_ROWS: usize = 40;
pub const LINE_MAX: usize = 90;
pub const TAG_MAX: usize = 40;
pub const MAX_RULES: usize = 20;
/// The least time between two rewrites of a card's headline.
pub const TIDY_MS: i64 = 3 * 60_000;
/// A dismissed card (its rows, for Undo) stays this long. An open card nobody touched goes after `MAX_IDLE_MS`.
pub const UNDO_KEEP_MS: i64 = 6 * 3_600_000;
pub const MAX_IDLE_MS: i64 = 24 * 3_600_000;
/// The only buttons a card can have. `do` is added only when the watch has orders.
pub const BUTTONS: [&str; 4] = ["look", "reply", "dismiss", "do"];
/// Tags that fold into one "promos" line.
const FOLDED: [&str; 3] = ["promo", "recommendation", "reco"];

const NOT_FOUND: &str = "POTATO_WATCH_NOT_FOUND";

/// What a rule matches: the phone's own category or channel of a notification, never its words.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    /// `category` or `channel`.
    pub by: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub at: i64,
    pub line: String,
    /// The phone's category or channel, when it had one.
    pub tag: Option<Rule>,
    /// The look found nothing in it: it is not shown, only counted.
    pub quiet: bool,
    /// The group of the look that will judge it.
    pub group: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Pending {
    pub headline: String,
    pub summary: String,
    pub not_before: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Stamp {
    pub at: i64,
    pub count: u32,
    /// Look or Do it used the card up: no Undo (it would run the orders again).
    pub used: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct LiveCard {
    pub id: String,
    pub watch: String,
    pub bot: String,
    pub opened_at: i64,
    pub updated_at: i64,
    pub rows: Vec<Row>,
    /// Notifications whose text the phone hid: only counted.
    pub hidden: u32,
    /// Rows past `MAX_ROWS`: only counted.
    pub more: u32,
    pub headline: String,
    pub summary: String,
    pub tidied_at: i64,
    pub pending: Option<Pending>,
    /// What "Look" hands the bot: the to-do and notebook of its last look.
    pub ask: Option<WakeAsk>,
    /// Set once the owner pressed Dismiss all (or a button that used the card up).
    pub dismissed: Option<Stamp>,
    /// "Stop waking me for ...?" is waiting for a Yes or No.
    pub offer: Option<Rule>,
    /// The notifications that waited for a look when the card was dismissed; Undo puts them back in the queue.
    pub parked: Vec<super::store::Group>,
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..16].to_string()
}

fn one(text: &str) -> String {
    wstore::clean(text).chars().take(TAG_MAX).collect()
}

/// The phone's own kind of a notification. A category wins over a channel.
pub fn tag_of(e: &PhoneEvent) -> Option<Rule> {
    let word = |s: &Option<String>| s.as_deref().map(one).map(|s| s.to_lowercase()).filter(|s| !s.is_empty());
    word(&e.category).map(|value| Rule { by: "category".into(), value, ..Rule::default() }).or_else(|| word(&e.channel_id).map(|value| Rule { by: "channel".into(), value, ..Rule::default() }))
}

pub fn ruled_out(w: &Watch, tag: &Option<Rule>) -> bool {
    tag.as_ref().is_some_and(|t| w.rules.iter().any(|r| r.by == t.by && r.value == t.value))
}

fn is_open(c: &LiveCard, watch: &str) -> bool {
    c.watch == watch && c.dismissed.is_none()
}

/// Rewrites that were waiting for the quiet time are applied once it is over.
fn settle(c: &mut LiveCard, now: i64) {
    if c.pending.as_ref().is_some_and(|p| now >= p.not_before) {
        if let Some(p) = c.pending.take() {
            (c.headline, c.summary, c.tidied_at) = (p.headline, p.summary, now);
        }
    }
}

/// Forgets cards that were dismissed long ago, or that nobody touched for a day (their rows are notification text).
pub fn prune(file: &mut File, now: i64) {
    file.cards.retain(|c| match &c.dismissed {
        Some(s) => now - s.at < UNDO_KEEP_MS,
        None => now - c.updated_at < MAX_IDLE_MS,
    });
    let watches: Vec<String> = file.watches.iter().map(|w| w.id.clone()).collect();
    file.cards.retain(|c| watches.contains(&c.watch));
}

/// A passed notification joins its watch's open card (made if there is none). The text is already cleaned and cut by the caller.
/// A new card ends the Undo of the older, dismissed one of the same watch.
pub fn append(file: &mut File, watch: &str, bot: &str, now: i64, at: i64, line: Option<String>, tag: Option<Rule>, group: Option<&str>) {
    let i = match file.cards.iter().position(|c| is_open(c, watch)) {
        Some(i) => i,
        None => {
            file.cards.retain(|c| c.watch != watch);
            file.cards.push(LiveCard { id: new_id(), watch: watch.into(), bot: bot.into(), opened_at: now, ..LiveCard::default() });
            file.cards.len() - 1
        }
    };
    let c = &mut file.cards[i];
    settle(c, now);
    c.updated_at = now;
    c.bot = bot.into();
    match line {
        None => c.hidden += 1,
        Some(line) => {
            c.rows.push(Row { id: new_id(), at, line: line.chars().take(LINE_MAX).collect(), tag, quiet: false, group: group.map(str::to_string) });
            if c.rows.len() > MAX_ROWS {
                c.rows.remove(0);
                c.more += 1;
            }
        }
    }
}

/// Binds the rows a group will judge: rows that came without a group get it.
pub fn join_group(file: &mut File, watch: &str, group: &str) {
    for c in file.cards.iter_mut().filter(|c| is_open(c, watch)) {
        c.rows.iter_mut().filter(|r| r.group.is_none()).for_each(|r| r.group = Some(group.to_string()));
    }
}

pub enum Tidy {
    Done,
    /// The card was dismissed meanwhile: the look has nothing to say any more.
    Dropped,
    /// This watch has no card at all (a group from before cards): the old question card is used.
    NoCard,
}

/// The look asked something: it becomes the card's headline and summary, no more often than `TIDY_MS`. The to-do stays for "Look".
pub fn tidy(file: &mut File, watch: &str, headline: &str, summary: &str, ask: WakeAsk, now: i64) -> Tidy {
    let Some(c) = file.cards.iter_mut().find(|c| is_open(c, watch)) else {
        return if file.cards.iter().any(|c| c.watch == watch) { Tidy::Dropped } else { Tidy::NoCard };
    };
    settle(c, now);
    c.ask = Some(ask);
    c.updated_at = now;
    if now - c.tidied_at >= TIDY_MS || c.tidied_at == 0 {
        (c.headline, c.summary, c.tidied_at, c.pending) = (headline.into(), summary.into(), now, None);
    } else {
        c.pending = Some(Pending { headline: headline.into(), summary: summary.into(), not_before: c.tidied_at + TIDY_MS });
    }
    Tidy::Done
}

/// The look decided nothing was needed for these rows.
pub fn quiet_group(file: &mut File, watch: &str, group: &str) {
    for c in file.cards.iter_mut().filter(|c| is_open(c, watch)) {
        c.rows.iter_mut().filter(|r| r.group.as_deref() == Some(group)).for_each(|r| r.quiet = true);
    }
}

pub fn has_card(root: &Path, watch: &str) -> bool {
    load_cards(root).is_ok_and(|f| f.cards.iter().any(|c| is_open(c, watch)))
}

pub fn tidy_card(root: &Path, watch: &str, headline: &str, summary: &str, ask: WakeAsk, now: i64) -> StoreResult<Tidy> {
    edit(root, |file| Ok(tidy(file, watch, headline, summary, ask, now)))
}

pub fn quiet(root: &Path, watch: &str, group: &str) -> StoreResult<()> {
    edit(root, |file| {
        quiet_group(file, watch, group);
        Ok(())
    })
}

fn load_cards(root: &Path) -> StoreResult<File> {
    let _files = store::files_lock();
    load(root)
}

fn shown(c: &LiveCard) -> bool {
    c.dismissed.is_some() || c.hidden > 0 || c.rows.iter().any(|r| !r.quiet)
}

/// The kind most of the card's rows share that no rule covers yet: the one "Stop waking me for ...?" asks about.
fn offer_for(c: &LiveCard, w: &Watch) -> Option<Rule> {
    let mut best: Option<(usize, Rule)> = None;
    for r in c.rows.iter().filter(|r| !r.quiet) {
        let Some(t) = &r.tag else { continue };
        if w.rules.iter().any(|x| x.by == t.by && x.value == t.value) {
            continue;
        }
        let n = c.rows.iter().filter(|o| !o.quiet && o.tag.as_ref().is_some_and(|x| x.by == t.by && x.value == t.value)).count();
        if best.as_ref().is_none_or(|(m, _)| n > *m) {
            best = Some((n, t.clone()));
        }
    }
    best.map(|(_, t)| t)
}

fn find<'a>(file: &'a mut File, id: &str) -> StoreResult<&'a mut LiveCard> {
    file.cards.iter_mut().find(|c| c.id == id).ok_or_else(|| StoreError::new(NOT_FOUND, "That card is gone."))
}

/// Dismiss all: the card shrinks to a stamp, the notifications that wait for a look are dropped, and a rule is offered. Gives the card's bot.
pub fn dismiss(root: &Path, id: &str, offer: bool, now: i64) -> StoreResult<()> {
    edit(root, |file| {
        let watch = find(file, id)?.watch.clone();
        let w = file.watches.iter().find(|w| w.id == watch).cloned().unwrap_or_default();
        let c = find(file, id)?;
        if c.dismissed.is_some() {
            return Ok(());
        }
        let count = c.rows.iter().filter(|r| !r.quiet).count() as u32 + c.hidden + c.more;
        c.offer = offer.then(|| offer_for(c, &w)).flatten();
        c.dismissed = Some(Stamp { at: now, count, used: !offer });
        c.updated_at = now;
        let (parked, kept) = std::mem::take(&mut file.groups).into_iter().partition(|g| g.watch == watch && g.sent_at.is_none());
        file.groups = kept;
        file.cards.iter_mut().find(|c| c.id == id).map(|c| c.parked = parked);
        Ok(())
    })
}

pub fn undo(root: &Path, id: &str, now: i64) -> StoreResult<()> {
    edit(root, |file| {
        let c = find(file, id)?;
        match &c.dismissed {
            Some(s) if !s.used => {}
            _ => return Err(StoreError::new(NOT_FOUND, "That card cannot be brought back.")),
        }
        (c.dismissed, c.offer, c.updated_at) = (None, None, now);
        let parked = std::mem::take(&mut c.parked);
        file.groups.extend(parked);
        Ok(())
    })
}

/// The answer to "Stop waking me for ...?". Yes saves the rule on the watch (once).
pub fn answer_offer(root: &Path, id: &str, yes: bool) -> StoreResult<()> {
    edit(root, |file| {
        let c = find(file, id)?;
        let (offer, watch) = (c.offer.take(), c.watch.clone());
        if let (true, Some(o), Some(w)) = (yes, offer, file.watches.iter_mut().find(|w| w.id == watch)) {
            if w.rules.len() < MAX_RULES && !w.rules.iter().any(|r| r.by == o.by && r.value == o.value) {
                w.rules.push(Rule { id: new_id(), ..o });
            }
        }
        Ok(())
    })
}

/// What "Look" and "Do it" need: the watch's words and the rows as plain lines.
pub struct Facts {
    pub bot: String,
    pub watch: Watch,
    pub ask: Option<WakeAsk>,
    pub lines: Vec<String>,
    pub dismissed: bool,
}

pub fn facts(root: &Path, id: &str) -> StoreResult<Facts> {
    let file = load_cards(root)?;
    let c = file.cards.iter().find(|c| c.id == id).ok_or_else(|| StoreError::new(NOT_FOUND, "That card is gone."))?;
    let watch = file.watches.iter().find(|w| w.id == c.watch).cloned().ok_or_else(|| StoreError::new(NOT_FOUND, "That app is not watched any more."))?;
    let mut lines: Vec<String> = c.rows.iter().filter(|r| !r.quiet).map(|r| r.line.clone()).collect();
    if c.hidden > 0 {
        lines.push(format!("{} notifications had their text hidden by the phone.", c.hidden));
    }
    Ok(Facts { bot: c.bot.clone(), watch, ask: c.ask.clone(), lines, dismissed: c.dismissed.is_some() })
}

/// The open and just dismissed cards of one bot, as the phone draws them. Buttons come from `BUTTONS` only.
pub fn views(root: &Path, bot: &str, now: i64) -> Vec<Value> {
    let Ok(file) = load_cards(root) else { return Vec::new() };
    file.cards
        .iter()
        .filter(|c| c.bot == bot && shown(c) && now - c.updated_at < MAX_IDLE_MS)
        .filter_map(|c| {
            let w = file.watches.iter().find(|w| w.id == c.watch)?;
            let (headline, summary) = match &c.pending {
                Some(p) if now >= p.not_before => (&p.headline, &p.summary),
                _ => (&c.headline, &c.summary),
            };
            let buttons: Vec<&str> = BUTTONS.iter().copied().filter(|b| *b != "do" || !w.orders.is_empty()).collect();
            let rows: Vec<Value> = c.rows.iter().filter(|r| !r.quiet).map(|r| json!({ "id": r.id, "at": r.at, "line": r.line, "fold": r.tag.as_ref().is_some_and(|t| FOLDED.contains(&t.value.as_str())), "tag": r.tag.as_ref().map(|t| t.value.clone()) })).collect();
            Some(json!({
                "id": c.id, "watch": c.watch, "app": w.app_name, "openedAt": c.opened_at, "updatedAt": c.updated_at,
                "rows": rows, "hidden": c.hidden, "more": c.more, "quiet": c.rows.iter().filter(|r| r.quiet).count(),
                "headline": headline, "summary": summary, "buttons": buttons,
                "dismissed": c.dismissed.as_ref().map(|s| json!({ "at": s.at, "count": s.count, "ignored": w.ignored_today, "used": s.used })), "offer": c.offer.as_ref().map(|o| json!({ "by": o.by, "value": o.value })),
            }))
        })
        .collect()
}

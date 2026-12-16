//! What the bot offered and the owner has not yet decided, or decided already (`life-pending.json`, in the bot's brain
//! folder, outside the vault). Two kinds of offer: a new notebook, and an app's web address. Each is a card the owner
//! answers; only "Yes" (choice 0) writes anything. An offer is made once: the same notebook title (or app and address)
//! in any state, open, yes or no, is never offered again.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::facts::one_line;
use super::{app_sites, store as notebooks, LifeError, LifeOp};
use crate::potato::store::{self, files_lock, StoreError, StoreResult};
use crate::secure_file;

const MAX_KEPT: usize = 300;

pub const NOTEBOOK: &str = "notebook";
pub const APP_SITE: &str = "app_site";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Pending {
    pub card_id: String,
    /// `notebook` or `app_site`.
    pub kind: String,
    /// The notebook title, or the app's name.
    pub title: String,
    pub summary: String,
    pub label: String,
    pub site: String,
    /// `open`, `yes` or `no`.
    pub state: String,
    pub at: i64,
}

/// What `offer_notebook` and `offer_app_site` found before any card is made.
#[derive(Debug, PartialEq)]
pub enum Offer {
    /// It is there already (notebook id, or the app's name).
    Exists(String),
    /// Offered before, in any state: the bot must not ask again.
    Already,
    /// Not seen: make the card, then `record` it. The cleaned values.
    Fresh(Pending),
}

fn file(root: &Path, bot: &str) -> StoreResult<PathBuf> {
    Ok(store::brain_dir(root, bot)?.join("life-pending.json"))
}

fn load(file: &Path) -> StoreResult<Vec<Pending>> {
    match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| LifeError::Damaged.err("The offers file is damaged, so it was left as it is.")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err(LifeError::Damaged.err("The offers file could not be read.")),
    }
}

fn save(file: &Path, list: &mut Vec<Pending>) -> StoreResult<()> {
    // Old answered offers go first; an open one is never dropped.
    while list.len() > MAX_KEPT {
        match list.iter().position(|p| p.state != "open") {
            Some(i) => list.remove(i),
            None => break,
        };
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| StoreError::new("POTATO_LIFE_DAMAGED", e.to_string()))?;
    secure_file::write_private(file, &text).map_err(|e| StoreError::new("POTATO_LIFE_DAMAGED", e))
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Before a notebook card: does the notebook exist, was it offered, or is it new? Hold `files_lock` around this, the card
/// and `record` so two turns cannot offer the same thing twice.
pub fn offer_notebook(root: &Path, bot: &str, title: &str, summary: &str, today: &str) -> StoreResult<Offer> {
    store::require_bot(root, bot)?;
    if super::facts::holds_secret(title) || super::facts::holds_secret(summary) {
        return Err(super::ops::secret());
    }
    let title = one_line(title, 80);
    if title.is_empty() {
        return Err(LifeError::Empty.err("Give the notebook a title first."));
    }
    if let Some(nb) = notebooks::list(root, bot, today)?.into_iter().find(|n| norm(&n.title) == norm(&title)) {
        return Ok(Offer::Exists(nb.id));
    }
    if load(&file(root, bot)?)?.iter().any(|p| p.kind == NOTEBOOK && norm(&p.title) == norm(&title)) {
        return Ok(Offer::Already);
    }
    Ok(Offer::Fresh(Pending { kind: NOTEBOOK.into(), title, summary: one_line(summary, 600), ..Pending::default() }))
}

/// Before an app-address card. The address is checked here (`app_sites::check`), so the card shows what would be kept.
pub fn offer_app_site(root: &Path, bot: &str, app: &str, label: &str, site: &str) -> StoreResult<Offer> {
    store::require_bot(root, bot)?;
    let (app, label, site) = app_sites::check(app, label, site)?;
    if app_sites::list(root, bot)?.iter().any(|s| norm(&s.app) == norm(&app) && s.site == site) {
        return Ok(Offer::Exists(app));
    }
    if load(&file(root, bot)?)?.iter().any(|p| p.kind == APP_SITE && norm(&p.title) == norm(&app) && p.site == site) {
        return Ok(Offer::Already);
    }
    Ok(Offer::Fresh(Pending { kind: APP_SITE.into(), title: app, label, site, ..Pending::default() }))
}

/// Keeps an offer as open, with the card that carries it.
pub fn record(root: &Path, bot: &str, mut p: Pending, card_id: &str, now: i64) -> StoreResult<()> {
    let _files = files_lock();
    let f = file(root, bot)?;
    let mut list = load(&f)?;
    p.card_id = card_id.to_string();
    p.state = "open".into();
    p.at = now;
    list.push(p);
    save(&f, &mut list)
}

/// The owner answered a card. `None`: the card is not an offer, or was answered already (the second answer does nothing).
/// Otherwise the one sentence the bot reads. Only `yes` (choice 0) writes.
pub fn answer(root: &Path, bot: &str, card_id: &str, yes: bool, now: i64, today: &str) -> StoreResult<Option<String>> {
    let _files = files_lock();
    let f = file(root, bot)?;
    let mut list = load(&f)?;
    let Some(p) = list.iter_mut().find(|p| p.card_id == card_id && p.state == "open") else { return Ok(None) };
    p.state = if yes { "yes" } else { "no" }.into();
    let p = p.clone();
    let what = if p.kind == NOTEBOOK { "the notebook" } else { "the address for" };
    let sentence = if !yes {
        format!("Your owner said no to {what} \"{}\". Do not offer it again.", p.title)
    } else if p.kind == NOTEBOOK {
        match notebooks::create(root, bot, &p.title, now) {
            Ok(nb) => {
                if !p.summary.is_empty() {
                    let op = LifeOp { op: "set_summary".into(), section: None, id: None, fields: Some(json!({ "text": p.summary })) };
                    let _ = notebooks::apply(root, bot, &nb.id, &op, "chat", today);
                }
                format!("Your owner said yes: the notebook \"{}\" ({}) is made. File what they told you in it.", nb.title, nb.id)
            }
            Err(e) => format!("Your owner said yes to the notebook \"{}\", but it could not be made: {} Tell your owner.", p.title, e.message),
        }
    } else {
        match app_sites::save(root, bot, &p.title, &p.label, &p.site, now) {
            Ok(s) => format!("Your owner said yes: {} is kept as {}.", s.app, s.site),
            Err(e) => format!("Your owner said yes to the address for \"{}\", but it could not be kept: {} Tell your owner.", p.title, e.message),
        }
    };
    save(&f, &mut list)?;
    Ok(Some(sentence))
}

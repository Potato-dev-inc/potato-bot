//! The Vault: logins, payment cards, identities and secure notes the owner saves once and bots can use without ever seeing
//! the secret part.
//!
//! Where things live:
//! - secrets (a password, a card number, a CVC, a note's text) only in the OS credential store, one entry per part, named
//!   `vault_<id>_<part>` (`password`, `number`, `cvc`, `note`). These names are NOT UI secrets (`secrets::is_ui_secret`), so the
//!   generic `secret_*` commands refuse them;
//! - everything else (title, site, user name, card brand + last 4 + expiry, identity fields, the "sign in without asking"
//!   flag, which bot may use which identity, who used what) in `vault.json` in the Potato Bot data folder. That file never
//!   holds a secret. It is not part of a bot, so a bot export, the bot's folder and the sandbox never carry it.
//!
//! Only the app's own commands read a secret back: `reveal` and `copy` (a deliberate click), and the sign-in and payment
//! fills, which hand the secret to the page tool and to nothing else. The brain has no tool that reaches this file.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::login::{self, Secret};
use super::store::{files_lock, StoreError, StoreResult};
use crate::secrets::SecretBackend;

const FILE: &str = "vault.json";

/// Hard switches, in the code and not in any setting a bot (or the owner's chat) can reach. Paying with a saved card and signing
/// in by itself need the bot's shell and Chrome to run as different users, so they stay off until the safer bot computer.
/// Everything behind them is kept, and tests turn them on per service (`Service::set_vault_switches`).
pub const VAULT_PAYMENTS_ENABLED: bool = false;
pub const VAULT_AUTO_SIGNIN_ENABLED: bool = false;
pub const PAYMENTS_OFF: &str = "Paying with a saved card isn't available yet.";
const KEPT_USES: usize = 200;
const MAX_TITLE: usize = 80;
const MAX_FIELD: usize = 200;
const MAX_NOTE: usize = 1000;

fn bad(message: impl Into<String>) -> StoreError {
    StoreError::new("VAULT_INVALID", message)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Login,
    Card,
    Identity,
    Note,
}

/// One saved thing. Metadata only: a secret is never a field here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    pub kind: Option<Kind>,
    pub title: String,
    /// Login: the https origin it was saved for (`https://github.com`).
    pub site: Option<String>,
    pub username: Option<String>,
    /// Login: the app signs in by itself on a matching sign-in card.
    pub auto_sign_in: bool,
    /// Card: brand, last 4, expiry as `MM/YY`, name on the card. The number and the CVC are secrets.
    pub brand: Option<String>,
    pub last4: Option<String>,
    pub exp: Option<String>,
    pub holder: Option<String>,
    /// Identity.
    pub full_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    /// Which secret parts are in the credential store (names only).
    pub secrets: Vec<String>,
    pub created_ms: i64,
    pub updated_ms: i64,
}

/// Which bot may use which identity.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub bot: String,
    pub item: String,
    pub at: i64,
}

/// One use of an item: who, what for, when. No secret and no page text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub bot: String,
    pub item: String,
    pub what: String,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct File {
    pub items: Vec<Item>,
    pub approvals: Vec<Approval>,
    pub uses: Vec<Use>,
}

/// What the page sends to save an item. Secret parts are optional on an edit: left out, the saved one stays. No `Debug`.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Input {
    pub id: Option<String>,
    pub kind: Option<Kind>,
    pub title: String,
    pub site: Option<String>,
    pub username: Option<String>,
    pub auto_sign_in: bool,
    pub password: Option<String>,
    pub number: Option<String>,
    pub cvc: Option<String>,
    pub exp: Option<String>,
    pub holder: Option<String>,
    pub full_name: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub note: Option<String>,
}

// ---- the file ----------------------------------------------------------------------------------------------------------

/// The list as it is, for showing and for the bot's checks. A list that cannot be read looks empty here; `load_checked` says why.
pub fn load(root: &Path) -> File {
    load_checked(root).unwrap_or_default()
}

/// Missing file: an empty list. A file that is there but cannot be read as a list is kept as `vault.json.bad` (never replaced
/// by an empty list, which would lose the owner's saved items) and reported.
pub fn load_checked(root: &Path) -> StoreResult<File> {
    let _files = files_lock();
    let path = root.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(File::default()),
        Err(_) => return Err(StoreError::new("VAULT_CORRUPT", "The Vault list could not be read. Nothing was changed.")),
    };
    serde_json::from_str(&text).map_err(|_| {
        let bad_copy = root.join(format!("{FILE}.bad"));
        if !bad_copy.exists() {
            let _ = std::fs::copy(&path, &bad_copy);
        }
        StoreError::new("VAULT_CORRUPT", "The Vault list file is damaged, so it was left as it is (a copy is kept as vault.json.bad) and nothing was changed. Restore it from a backup, or delete it to start a new list.")
    })
}

fn save(root: &Path, file: &File) -> StoreResult<()> {
    let text = serde_json::to_string_pretty(file).map_err(|e| bad(e.to_string()))?;
    crate::secure_file::write_private(&root.join(FILE), &text).map_err(bad)
}

/// Changes the file under the lock.
fn edit<T>(root: &Path, change: impl FnOnce(&mut File) -> StoreResult<T>) -> StoreResult<T> {
    let _files = files_lock();
    let mut file = load_checked(root)?;
    let out = change(&mut file)?;
    save(root, &file)?;
    Ok(out)
}

pub fn secret_name(id: &str, part: &str) -> String {
    format!("vault_{id}_{part}")
}

const PARTS: [&str; 4] = ["password", "number", "cvc", "note"];

fn valid_id(id: &str) -> bool {
    id.strip_prefix('v').is_some_and(|rest| !rest.is_empty() && rest.len() <= 24 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

// ---- checks ------------------------------------------------------------------------------------------------------------

fn line(raw: &Option<String>, max: usize) -> Option<String> {
    raw.as_deref().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()).map(|s| s.chars().take(max).collect())
}

fn digits(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).collect()
}

fn luhn(number: &str) -> bool {
    let sum: u32 = number
        .chars()
        .rev()
        .filter_map(|c| c.to_digit(10))
        .enumerate()
        .map(|(i, d)| if i % 2 == 1 { let d = d * 2; if d > 9 { d - 9 } else { d } } else { d })
        .sum();
    sum % 10 == 0
}

pub fn brand_of(number: &str) -> &'static str {
    let two: u32 = number.get(..2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let four: u32 = number.get(..4).and_then(|s| s.parse().ok()).unwrap_or(0);
    match (number.chars().next(), two, four) {
        (Some('4'), _, _) => "Visa",
        (_, 51..=55, _) | (_, _, 2221..=2720) => "Mastercard",
        (_, 34 | 37, _) => "Amex",
        (Some('6'), _, _) => "Discover",
        _ => "Card",
    }
}

/// `MM/YY` from `0328`, `03/28` or `03/2028`.
fn expiry(raw: &str) -> Option<String> {
    let d = digits(raw);
    let (mm, yy) = match d.len() {
        4 => (&d[..2], &d[2..]),
        6 => (&d[..2], &d[4..]),
        _ => return None,
    };
    (1..=12).contains(&mm.parse::<u32>().ok()?).then(|| format!("{mm}/{yy}"))
}

/// The site a login is saved for: the same normal form a sign-in card uses, so a match is an exact origin match.
pub fn normalize_origin(raw: &str) -> StoreResult<String> {
    login::normalize_site(raw).map_err(|why| bad(why))
}

/// A page's origin is the item's site, exactly: same scheme, same host, same port. A lookalike, a subdomain and plain http are
/// all different strings, so they never match.
pub fn same_site(saved: &str, page: &str) -> bool {
    saved.starts_with("https://") && saved.eq_ignore_ascii_case(page)
}

// ---- the secret parts -----------------------------------------------------------------------------------------------------

fn put(b: &dyn SecretBackend, id: &str, part: &str, value: &str) -> StoreResult<()> {
    let name = secret_name(id, part);
    b.set(&name, value).map_err(|_| bad("The secret could not be saved in the credential store."))?;
    match b.get(&name) {
        Ok(Some(back)) if back == value => Ok(()),
        _ => Err(bad("The credential store did not keep the secret, so nothing was saved.")),
    }
}

/// A secret part as a wiped-on-drop holder. `None` when it is not saved.
pub fn secret(b: &dyn SecretBackend, id: &str, part: &str) -> Option<Secret> {
    if !valid_id(id) || !PARTS.contains(&part) {
        return None;
    }
    b.get(&secret_name(id, part)).ok().flatten().map(Secret::new)
}

// ---- commands ----------------------------------------------------------------------------------------------------------

fn new_id() -> String {
    format!("v{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// Saves a new item or changes one. Refused when there is no secure credential store: a secret is never put in a file.
pub fn save_item(root: &Path, b: &dyn SecretBackend, input: Input, now: i64) -> StoreResult<Item> {
    let _files = files_lock();
    if !b.available() {
        return Err(bad("Secure storage is not available on this computer, so the Vault cannot keep anything."));
    }
    let title = line(&Some(input.title.clone()), MAX_TITLE).ok_or_else(|| bad("Give it a name."))?;
    let file = load_checked(root)?;
    let old = match &input.id {
        Some(id) => Some(file.items.iter().find(|i| &i.id == id).cloned().ok_or_else(|| bad("That item is not in the Vault."))?),
        None => None,
    };
    let kind = old.as_ref().and_then(|o| o.kind).or(input.kind).ok_or_else(|| bad("Say what kind of item it is."))?;
    let id = old.as_ref().map_or_else(new_id, |o| o.id.clone());
    let mut item = old.clone().unwrap_or_else(|| Item { id: id.clone(), kind: Some(kind), created_ms: now, ..Item::default() });
    item.title = title;
    item.updated_ms = now;
    // Secret parts to write, checked before anything is written.
    let mut parts: Vec<(&str, String)> = Vec::new();
    let text = |raw: &Option<String>| raw.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    match kind {
        Kind::Login => {
            item.site = Some(normalize_origin(input.site.as_deref().unwrap_or(""))?);
            item.username = line(&input.username, MAX_FIELD);
            item.auto_sign_in = input.auto_sign_in;
            if let Some(pw) = input.password.filter(|p| !p.is_empty()) {
                if pw.chars().count() > login::MAX_PASSWORD_CHARS || pw.contains('\0') {
                    return Err(bad("That password is too long or has a character that cannot be typed."));
                }
                parts.push(("password", pw));
            }
            if item.username.is_none() || (old.is_none() && parts.is_empty()) {
                return Err(bad("A login needs a user name and a password."));
            }
        }
        Kind::Card => {
            if let Some(n) = text(&input.number) {
                let n = digits(&n);
                if !(12..=19).contains(&n.len()) || !luhn(&n) {
                    return Err(bad("That card number does not look right. Check the digits."));
                }
                item.brand = Some(brand_of(&n).to_string());
                item.last4 = Some(n[n.len() - 4..].to_string());
                parts.push(("number", n));
            } else if old.is_none() {
                return Err(bad("A card needs its number."));
            }
            item.exp = Some(expiry(input.exp.as_deref().unwrap_or("")).ok_or_else(|| bad("The expiry should look like 03/28."))?);
            item.holder = line(&input.holder, MAX_FIELD);
            if let Some(c) = text(&input.cvc) {
                let c = digits(&c);
                if !(3..=4).contains(&c.len()) {
                    return Err(bad("The security code has 3 or 4 digits."));
                }
                parts.push(("cvc", c));
            }
        }
        Kind::Identity => {
            item.full_name = line(&input.full_name, MAX_FIELD);
            item.email = line(&input.email, MAX_FIELD);
            item.phone = line(&input.phone, MAX_FIELD);
            item.address = line(&input.address, 400);
            if item.full_name.is_none() && item.email.is_none() && item.phone.is_none() && item.address.is_none() {
                return Err(bad("Fill in at least one detail."));
            }
        }
        Kind::Note => {
            if let Some(n) = text(&input.note) {
                if n.chars().count() > MAX_NOTE {
                    return Err(bad(format!("A secure note can hold {MAX_NOTE} characters.")));
                }
                parts.push(("note", n));
            } else if old.is_none() {
                return Err(bad("Write the note."));
            }
        }
    }
    for (part, value) in &parts {
        put(b, &id, part, value)?;
        if !item.secrets.iter().any(|s| s == part) {
            item.secrets.push((*part).to_string());
        }
    }
    edit(root, |file| {
        match file.items.iter_mut().find(|i| i.id == id) {
            Some(slot) => *slot = item.clone(),
            None => file.items.push(item.clone()),
        }
        Ok(())
    })?;
    Ok(item)
}

/// Deletes the item: its secrets leave the credential store, then its record, approvals and uses leave the file.
pub fn delete_item(root: &Path, b: &dyn SecretBackend, id: &str) -> StoreResult<()> {
    if !valid_id(id) {
        return Err(bad("That item is not in the Vault."));
    }
    load_checked(root)?; // a damaged list is not touched, and so no secret is removed either
    for part in PARTS {
        b.delete(&secret_name(id, part)).map_err(|_| bad("A secret could not be removed from the credential store, so nothing was deleted."))?;
    }
    edit(root, |file| {
        file.items.retain(|i| i.id != id);
        file.approvals.retain(|a| a.item != id);
        file.uses.retain(|u| u.item != id);
        Ok(())
    })
}

pub fn find(root: &Path, id: &str) -> Option<Item> {
    load(root).items.into_iter().find(|i| i.id == id)
}

/// The one place a raw secret is returned: a deliberate Show click. `None` when that part is not saved.
pub fn reveal(root: &Path, b: &dyn SecretBackend, id: &str, part: &str) -> StoreResult<String> {
    let item = find(root, id).ok_or_else(|| bad("That item is not in the Vault."))?;
    if !item.secrets.iter().any(|s| s == part) {
        return Err(bad("Nothing is saved there."));
    }
    let secret = secret(b, id, part).ok_or_else(|| bad("The credential store could not give that secret back."))?;
    Ok(secret.to_string_lossy())
}

/// Logins saved for exactly this site.
pub fn logins_for(root: &Path, site: &str) -> Vec<Item> {
    load(root).items.into_iter().filter(|i| i.kind == Some(Kind::Login) && i.site.as_deref().is_some_and(|s| same_site(s, site))).collect()
}

pub fn set_auto(root: &Path, id: &str, on: bool) -> StoreResult<()> {
    edit(root, |file| {
        let item = file.items.iter_mut().find(|i| i.id == id && i.kind == Some(Kind::Login)).ok_or_else(|| bad("That login is not in the Vault."))?;
        item.auto_sign_in = on;
        Ok(())
    })
}

pub fn approve(root: &Path, bot: &str, item: &str, now: i64) -> StoreResult<()> {
    edit(root, |file| {
        if !file.items.iter().any(|i| i.id == item && i.kind == Some(Kind::Identity)) {
            return Err(bad("That identity is not in the Vault."));
        }
        if !file.approvals.iter().any(|a| a.bot == bot && a.item == item) {
            file.approvals.push(Approval { bot: bot.to_string(), item: item.to_string(), at: now });
        }
        Ok(())
    })
}

pub fn revoke(root: &Path, bot: &str, item: &str) -> StoreResult<()> {
    edit(root, |file| {
        file.approvals.retain(|a| !(a.bot == bot && a.item == item));
        Ok(())
    })
}

pub fn approved(root: &Path, bot: &str, item: &str) -> bool {
    load(root).approvals.iter().any(|a| a.bot == bot && a.item == item)
}

pub fn record_use(root: &Path, bot: &str, item: &str, what: &str, now: i64) {
    let _ = edit(root, |file| {
        file.uses.push(Use { bot: bot.to_string(), item: item.to_string(), what: what.to_string(), at: now });
        let extra = file.uses.len().saturating_sub(KEPT_USES);
        file.uses.drain(..extra);
        Ok(())
    });
}

/// An identity as plain text for the bot: the non-secret fields it holds.
pub fn identity_text(item: &Item) -> String {
    let mut out = Vec::new();
    for (label, value) in [("Name", &item.full_name), ("Email", &item.email), ("Phone", &item.phone), ("Address", &item.address)] {
        if let Some(v) = value {
            out.push(format!("{label}: {v}"));
        }
    }
    out.join("\n")
}

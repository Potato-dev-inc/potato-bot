//! App-sites: which web address belongs to an app the owner uses (`Tronclass` -> its school site). Written only after the
//! owner pressed Yes on a card that showed the full address (`propose.rs`), or by the owner in the PC's own screen.
//! `app-sites.json` sits in the bot's brain folder, outside the vault, so a bot export never carries it. A damaged file
//! is an error and is never overwritten.

use std::fs;
use std::path::{Path, PathBuf};

use super::facts::{holds_secret, one_line};
use super::{AppSite, LifeError};
use crate::potato::store::{self, files_lock, StoreError, StoreResult};
use crate::secure_file;

const MAX_SITE: usize = 200;
const MAX_SITES: usize = 50;

pub fn path(root: &Path, bot: &str) -> StoreResult<PathBuf> {
    Ok(store::brain_dir(root, bot)?.join("app-sites.json"))
}

/// The address kept: `http` or `https`, a host (and port), the path. No sign-in part, no `?query` and no `#fragment`
/// (they carry tokens). Anything else is `POTATO_LIFE_BAD_SITE`.
pub fn clean_site(raw: &str) -> StoreResult<String> {
    let bad = |m: &str| LifeError::BadSite.err(m.to_string());
    let raw = raw.trim();
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad("The address must be one plain link."));
    }
    let (scheme, rest) = raw.split_once("://").ok_or_else(|| bad("The address must start with https:// or http://."))?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(bad("The address must start with https:// or http://."));
    }
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    if authority.contains('@') {
        return Err(bad("The address must not hold a user name or password."));
    }
    let (host, port) = authority.split_once(':').map_or((authority, None), |(h, p)| (h, Some(p)));
    let host_ok = !host.is_empty() && host.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    if !host_ok || port.is_some_and(|p| p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit())) {
        return Err(bad("That is not a web address."));
    }
    let mut site = format!("{scheme}://{}", authority.to_ascii_lowercase());
    if !path.is_empty() {
        site.push('/');
        site.push_str(path);
    }
    if site.chars().count() > MAX_SITE {
        return Err(bad("The address is too long."));
    }
    Ok(site)
}

fn damaged() -> StoreError {
    LifeError::Damaged.err("The app-sites file is damaged, so it was left as it is.")
}

fn read(file: &Path) -> StoreResult<Vec<AppSite>> {
    match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| damaged()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err(damaged()),
    }
}

fn write(file: &Path, sites: &[AppSite]) -> StoreResult<()> {
    let text = serde_json::to_string_pretty(sites).map_err(|e| StoreError::new("POTATO_LIFE_DAMAGED", e.to_string()))?;
    secure_file::write_private(file, &text).map_err(|e| StoreError::new("POTATO_LIFE_DAMAGED", e))
}

pub fn list(root: &Path, bot: &str) -> StoreResult<Vec<AppSite>> {
    store::require_bot(root, bot)?;
    read(&path(root, bot)?)
}

/// The owner-checked values of a proposal: app name, label, address. Nothing is written.
pub fn check(app: &str, label: &str, site: &str) -> StoreResult<(String, String, String)> {
    let app = one_line(app, 40);
    if app.is_empty() {
        return Err(LifeError::Empty.err("Say which app the address is for."));
    }
    let site = clean_site(site)?;
    // The owner must see the whole address they say yes to: one the card would show with a part blacked out is not kept.
    if crate::companion::view::scrub(&site, None) != site || site.split('/').any(holds_secret) {
        return Err(LifeError::BadSite.err("The address holds something that looks like a key. Use the plain address of the sign-in page."));
    }
    let label = Some(one_line(label, 80)).filter(|l| !l.is_empty()).unwrap_or_else(|| app.clone());
    Ok((app, label, site))
}

/// Saves the address for an app, replacing an older one for the same app (any letter case). Call it only after the owner's yes.
pub fn save(root: &Path, bot: &str, app: &str, label: &str, site: &str, now: i64) -> StoreResult<AppSite> {
    let _files = files_lock();
    store::require_bot(root, bot)?;
    let (app, label, site) = check(app, label, site)?;
    let file = path(root, bot)?;
    let mut sites = read(&file)?;
    let entry = AppSite { app: app.clone(), label, site, confirmed_at: now };
    match sites.iter().position(|s| s.app.to_lowercase() == app.to_lowercase()) {
        Some(i) => sites[i] = entry.clone(),
        None if sites.len() >= MAX_SITES => return Err(LifeError::Full.err(format!("There are already {MAX_SITES} app addresses."))),
        None => sites.push(entry.clone()),
    }
    write(&file, &sites)?;
    Ok(entry)
}

pub fn remove(root: &Path, bot: &str, app: &str) -> StoreResult<()> {
    let _files = files_lock();
    store::require_bot(root, bot)?;
    let file = path(root, bot)?;
    let mut sites = read(&file)?;
    sites.retain(|s| s.app.to_lowercase() != app.to_lowercase());
    write(&file, &sites)
}

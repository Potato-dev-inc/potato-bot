//! The AI providers the owner added for programs that run INSIDE the sandbox (an agent's brain). A provider is a base URL, a model and a
//! kind (`openai` or `anthropic` style). The key is never here: it sits in the credential store under `key_name(id)` and is read only by
//! the key relay (`key_relay.rs`), which adds it to a request on the PC. The sandbox never holds it.
//!
//! The list is the app's own file (`<app data>/potato/providers.json`, like `sandbox-settings.json`), not the settings file a phone can
//! patch. Only desktop commands change it, because the base URL decides where a key is sent.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::sandbox::browser;
use super::store::{self, StoreError, StoreResult};

/// The credential-store name of a provider's key is this plus the provider id. Only `secrets.rs`, this file and `key_relay.rs` touch it.
pub const KEY_PREFIX: &str = "potato_relay_key_";
pub const MAX_PROVIDERS: usize = 20;
const MAX_NAME: usize = 60;
const MAX_URL: usize = 300;
const FILE: &str = "providers.json";
const VERSION: u32 = 1;
const INVALID: &str = "POTATO_PROVIDER_INVALID";

/// One writer at a time: add, update and remove read the file and write it back.
static WRITE: Mutex<()> = Mutex::new(());

fn bad(message: impl Into<String>) -> StoreError {
    StoreError::new(INVALID, message)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Openai,
    Anthropic,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub base_url: String,
    pub model: String,
    pub added_at: i64,
}

/// What the owner types.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub name: String,
    pub kind: Kind,
    pub base_url: String,
    pub model: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    v: u32,
    providers: Vec<Provider>,
}

fn path(root: &std::path::Path) -> std::path::PathBuf {
    root.join(FILE)
}

pub fn key_name(id: &str) -> String {
    format!("{KEY_PREFIX}{id}")
}

/// `pv_` and eight lowercase hex digits.
pub fn is_id(id: &str) -> bool {
    id.strip_prefix("pv_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// True for the credential-store name of a provider key (what the Settings field may set and read masked).
pub fn is_key_name(name: &str) -> bool {
    name.strip_prefix(KEY_PREFIX).is_some_and(is_id)
}

fn new_id() -> String {
    format!("pv_{:08x}", rand::random::<u32>())
}

pub fn load(root: &std::path::Path) -> StoreResult<Vec<Provider>> {
    match store::read_json::<Stored>(&path(root), FILE)? {
        None => Ok(Vec::new()),
        Some(file) if file.v > VERSION => Err(bad("providers.json was written by a newer Puppet Master.")),
        Some(file) => Ok(file.providers),
    }
}

pub fn get(root: &std::path::Path, id: &str) -> Option<Provider> {
    load(root).ok()?.into_iter().find(|p| p.id == id)
}

fn save(root: &std::path::Path, providers: Vec<Provider>) -> StoreResult<()> {
    store::write_json(&path(root), &Stored { v: VERSION, providers }, FILE)
}

/// Only `https`, a public host, no sign-in part, no query or fragment, a clean path. Checked on save and again on every forward.
/// The address the name resolves to is checked by the relay when it connects.
pub fn check_base_url(url: &str) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("That address is not allowed: {why}"));
    if url.len() > MAX_URL || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return refuse("it is too long or has a stray character.");
    }
    let Some(rest) = url.strip_prefix("https://") else { return refuse("it must start with https://") };
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    if authority.contains('@') {
        return refuse("it must not hold a user name or password.");
    }
    if path.contains(['?', '#']) || authority.contains(['?', '#']) {
        return refuse("it must not hold a question mark or a #.");
    }
    if path.contains("..") || path.contains("//") || path.contains('%') {
        return refuse("the path is not plain.");
    }
    let (host, port) = match authority.strip_prefix('[').and_then(|r| r.find(']')) {
        Some(end) => {
            let after = &authority[end + 2..];
            if !after.is_empty() && !after.starts_with(':') {
                return refuse("the host is not plain.");
            }
            (&authority[..end + 2], after.strip_prefix(':'))
        }
        None => match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    if let Some(port) = port {
        if !(1..=5).contains(&port.len()) || !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u32>().map_or(true, |p| p == 0 || p > 65535) {
            return refuse("the port is not a number.");
        }
    }
    browser::host_is_public(host).map_err(|_| "That address is not allowed: it is not a public internet address.".to_string())
}

fn checked(input: &Input) -> StoreResult<Input> {
    let name = input.name.trim().to_string();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(bad("The name is 1 to 60 plain characters."));
    }
    let base_url = input.base_url.trim().trim_end_matches('/').to_string();
    check_base_url(&base_url).map_err(bad)?;
    let model = store::clean_model_id(Some(&input.model)).ok_or_else(|| bad("The model name is required, with no spaces."))?;
    Ok(Input { name, kind: input.kind, base_url, model })
}

pub fn add(root: &std::path::Path, input: &Input, now: i64) -> StoreResult<Provider> {
    let input = checked(input)?;
    let _write = WRITE.lock();
    let mut list = load(root)?;
    if list.len() >= MAX_PROVIDERS {
        return Err(bad("There are 20 providers already. Remove one first."));
    }
    let mut id = new_id();
    while list.iter().any(|p| p.id == id) {
        id = new_id();
    }
    let provider = Provider { id, name: input.name, kind: input.kind, base_url: input.base_url, model: input.model, added_at: now };
    list.push(provider.clone());
    save(root, list)?;
    Ok(provider)
}

/// A changed address (or type) deletes the saved key (`delete_key` gets the credential-store name): a key is never sent somewhere the
/// owner did not type it for; the page asks for it again.
pub fn update(root: &std::path::Path, id: &str, input: &Input, delete_key: &dyn Fn(&str)) -> StoreResult<Provider> {
    let input = checked(input)?;
    let _write = WRITE.lock();
    let mut list = load(root)?;
    let Some(slot) = list.iter_mut().find(|p| p.id == id) else { return Err(bad("That provider is not in the list.")) };
    let moved = slot.base_url != input.base_url || slot.kind != input.kind;
    slot.name = input.name;
    slot.kind = input.kind;
    slot.base_url = input.base_url;
    slot.model = input.model;
    let provider = slot.clone();
    save(root, list)?;
    if moved {
        delete_key(&key_name(id));
    }
    Ok(provider)
}

/// Removes the provider and its key (`delete_key` gets the credential-store name).
pub fn remove(root: &std::path::Path, id: &str, delete_key: &dyn Fn(&str)) -> StoreResult<()> {
    let _write = WRITE.lock();
    let mut list = load(root)?;
    let before = list.len();
    list.retain(|p| p.id != id);
    if list.len() == before {
        return Err(bad("That provider is not in the list."));
    }
    save(root, list)?;
    delete_key(&key_name(id));
    Ok(())
}

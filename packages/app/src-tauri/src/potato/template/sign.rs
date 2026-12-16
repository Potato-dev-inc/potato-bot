//! `SIGNED.md`: the seller's signature over every other file of the pack, and the pinned seller key.
//!
//! ```text
//! seller: <name>
//! key: <base64url ed25519 public key>
//! <sha256>  <path>        one line per file, sorted, SIGNED.md itself left out
//! signature: <base64url>  over the lines above (each ending in a newline), domain `pm/potato-template/v1`
//! ```
//! An extra, missing or changed file is a refusal. The seller NAME is whatever the seller typed: the key is the identity, and the
//! app says so wherever the name is shown (`SELLER_NOTE`). The signing key is the seller's own slot in the key store, never the
//! device key of the team link: a public template must not expose it.
use std::path::Path;

use super::pack::sha256;
use super::Files;
use crate::keys::crypto::{b64, unb64, unb64_32};
use crate::keys::SigningKey;
use crate::secure_core::sign as ed;

pub const DOMAIN: &[u8] = b"pm/potato-template/v1";
pub const FILE: &str = "SIGNED.md";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seller {
    pub name: String,
    /// base64url of the public key.
    pub key: String,
}

fn lines_of(files: &Files, seller: &str, key: &str) -> String {
    let mut s = format!("seller: {seller}\nkey: {key}\n");
    for (p, t) in files.iter().filter(|(p, _)| p.as_str() != FILE) {
        s.push_str(&format!("{}  {p}\n", sha256(t)));
    }
    s
}

/// The text of `SIGNED.md` for these files (which must not hold one yet).
pub fn sign_files(files: &Files, key: &SigningKey, seller: &str) -> String {
    let seller: String = seller.split_whitespace().collect::<Vec<_>>().join(" ");
    let body = lines_of(files, &seller, &b64(&ed::public_of(key)));
    let sig = ed::sign(key, DOMAIN, body.as_bytes());
    format!("{body}signature: {}\n", b64(&sig))
}

/// Checks `SIGNED.md` against the files and returns who signed.
pub fn verify(files: &Files) -> Result<Seller, String> {
    let bad = |why: &str| format!("The signature is not right: {why}. Nothing was opened.");
    let text = files.get(FILE).ok_or_else(|| bad("this template is not signed"))?;
    let (signed, sig_line) = text.trim_end_matches('\n').rsplit_once('\n').ok_or_else(|| bad("the signature file is too short"))?;
    let sig = sig_line.strip_prefix("signature: ").and_then(unb64).and_then(|v| <[u8; 64]>::try_from(v).ok()).ok_or_else(|| bad("the signature is damaged"))?;
    let body = format!("{signed}\n");
    let mut it = body.lines();
    let name = it.next().and_then(|l| l.strip_prefix("seller: ")).ok_or_else(|| bad("no seller line"))?;
    let key = it.next().and_then(|l| l.strip_prefix("key: ")).ok_or_else(|| bad("no key line"))?;
    if name.trim().is_empty() || name.chars().count() > super::helper::MAX_SELLER || super::helper::hidden(name) {
        return Err(bad("the seller name is empty, too long or has hidden characters"));
    }
    let public = unb64_32(key).ok_or_else(|| bad("the key is damaged"))?;
    if !ed::verify(&public, DOMAIN, body.as_bytes(), &sig) {
        return Err(bad("it does not match the seller's key"));
    }
    // The signed lines must say exactly what the pack holds.
    if body != lines_of(files, name, key) {
        return Err(bad("a file was changed, added or left out"));
    }
    Ok(Seller { name: name.to_string(), key: key.to_string() })
}

/// The first characters of a key: what the person compares.
pub fn fingerprint(key: &str) -> String {
    key.chars().take(10).collect()
}

fn pins(root: &Path) -> std::path::PathBuf {
    root.join("templates").join("sellers.md")
}

fn pinned(root: &Path, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(pins(root)).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(' ')).find(|(i, _)| *i == id).map(|(_, k)| k.trim().to_string())
}

/// Read only: a template id that was installed before must come with the same key.
pub fn check_pin(root: &Path, id: &str, key: &str) -> Result<(), String> {
    match pinned(root, id) {
        Some(old) if old != key => Err(format!("A template with this id was installed before from a seller with key {}, and this one is signed by key {}. It is refused: an update must come from the same seller. If it is a different seller, ask them to use another id.", fingerprint(&old), fingerprint(key))),
        _ => Ok(()),
    }
}

/// The first install of an id remembers its seller key.
pub fn pin(root: &Path, id: &str, key: &str) -> Result<(), String> {
    check_pin(root, id, key)?;
    if pinned(root, id).is_some() {
        return Ok(());
    }
    let _files = crate::potato::store::files_lock();
    let path = pins(root);
    std::fs::create_dir_all(path.parent().unwrap_or(root)).map_err(|e| e.to_string())?;
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    text.push_str(&format!("{id} {key}\n"));
    std::fs::write(&path, text).map_err(|e| format!("could not remember the seller: {e}"))
}

//! The buyer's side of a lock: the lock file of a helper that came from a locked template, the lease the key server signed, the
//! device key of this PC, and the ONE gate (`gate`) the run door and switch-on ask. Everything here reads files only; the network
//! lives in `service/template_flow.rs`.
//!
//! A lock is a deterrent, not copy protection: the buyer's PC decrypts the template to run it, and the lock file, the `seen:` time and
//! the installed files are local, so a buyer can edit them. What it does stop: a pack file and a used key on another PC, and a key
//! the seller turned off (a signed refusal pauses at once online, the 7-day lease ends offline).
use std::io::Read as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::keyservice;
use crate::keys::crypto::{b64, unb64};
use crate::secure_core::crypto::{hmac, P256Secret};
use crate::secure_core::sign as ed;

pub const D_LEASE: &[u8] = b"pm/potato-template-lease/v1";
pub const D_REFUSAL: &[u8] = b"pm/potato-keys-refusal/v1";
pub const D_SELLER: &[u8] = b"pm/potato-keys-seller/v1";
/// A lease older than this is renewed in the background.
pub const RENEW_AFTER: i64 = 86_400;
/// A clock this far behind the highest time seen counts as rolled back.
const ROLLBACK_MARGIN: i64 = 3_600;
/// `seen:` is written at most this often (the gate runs on every step).
const SEEN_EVERY: i64 = 600;

/// The server's name for a template: sha256(id \n seller key), hex. A stranger who squats an id has another key, so another ref.
pub fn template_ref(id: &str, seller_key: &str) -> String {
    hex(&Sha256::digest(format!("{id}\n{seller_key}").as_bytes()))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Seconds since 1970 (tests move it).
pub fn now() -> i64 {
    #[cfg(test)]
    if let Some(t) = NOW_HERE.with(std::cell::Cell::get) {
        return t;
    }
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
#[cfg(test)]
thread_local! {
    static NOW_HERE: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
    static SLOT_HERE: std::cell::Cell<Option<[u8; 32]>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub fn set_now_for_test(t: i64) {
    NOW_HERE.with(|n| n.set(Some(t)));
}
#[cfg(test)]
pub fn set_buyer_for_test(slot: [u8; 32]) {
    SLOT_HERE.with(|n| n.set(Some(slot)));
}

// ---- this PC's key for one template ------------------------------------------------------------------------------------

fn buyer_slot() -> Result<[u8; 32], String> {
    #[cfg(test)]
    if let Some(s) = SLOT_HERE.with(std::cell::Cell::get) {
        return Ok(s);
    }
    static CACHE: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    if let Some(s) = CACHE.get() {
        return Ok(*s);
    }
    let s = crate::keys::KeyStore::app().template_buyer().map_err(|e| format!("The key of this computer could not be opened: {e}"))?;
    Ok(*CACHE.get_or_init(|| s))
}

/// The P-256 key this PC uses for ONE template: derived from the buyer slot and the ref, so two sellers cannot link one buyer, and
/// never the team device key.
pub fn device_secret(ref_: &str) -> Result<P256Secret, String> {
    let slot = buyer_slot()?;
    for counter in 0u8..16 {
        let mut msg = format!("pm/tpl-device/v1|{ref_}").into_bytes();
        if counter > 0 {
            msg.push(counter);
        }
        if let Some(k) = P256Secret::from_bytes(&hmac(&slot, &msg)) {
            return Ok(k);
        }
    }
    Err("The key of this computer could not be made.".into())
}

pub fn device_pub(ref_: &str) -> Result<Vec<u8>, String> {
    Ok(device_secret(ref_)?.public())
}

/// What the server stores and puts in a lease: sha256 of the public key (hex).
pub fn device_hash(pub_key: &[u8]) -> String {
    hex(&Sha256::digest(pub_key))
}

/// The content key of a template version, wrapped for this PC by the server (HPKE: `enc (65 bytes) || ciphertext`).
pub fn open_wrapped(ref_: &str, version: u32, wrapped: &str) -> Result<[u8; 32], String> {
    let raw = unb64(wrapped).filter(|r| r.len() > 65).ok_or("The key server sent a damaged key.")?;
    let plain = device_secret(ref_)?.open(&raw[..65], format!("pm/potato-template-key/v1\n{ref_}\n{version}").as_bytes(), &raw[65..]).map_err(|_| "This key does not open the template on this computer.".to_string())?;
    plain.try_into().map_err(|_| "The key server sent a damaged key.".to_string())
}

// ---- signed texts ------------------------------------------------------------------------------------------------------

/// `name: value` lines in this exact order, or nothing.
fn fields<'a>(text: &'a str, names: &[&str]) -> Option<Vec<&'a str>> {
    let lines: Vec<&str> = text.split('\n').collect();
    (lines.len() == names.len()).then_some(())?;
    names.iter().zip(&lines).map(|(n, l)| l.strip_prefix(&format!("{n}: "))).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub ref_: String,
    pub key: String,
    pub device: String,
    pub issued: i64,
    pub until: i64,
    pub nonce: String,
}

/// Checks the server's signature, then reads the lease. The server key comes from the app, never from the pack or the answer.
pub fn parse_lease(text: &str, sig: &str, server: &[u8; 32]) -> Result<Lease, String> {
    let bad = || "The key server's answer is not valid.".to_string();
    let sig: [u8; 64] = unb64(sig).and_then(|s| s.try_into().ok()).ok_or_else(bad)?;
    if !ed::verify(server, D_LEASE, text.as_bytes(), &sig) {
        return Err(bad());
    }
    let v = fields(text, &["ref", "key", "device", "issued", "until", "nonce"]).ok_or_else(bad)?;
    let num = |s: &str| s.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(bad);
    Ok(Lease { ref_: v[0].into(), key: v[1].into(), device: v[2].into(), issued: num(v[3])?, until: num(v[4])?, nonce: v[5].into() })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Revoked,
    Moved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub ref_: String,
    pub key: String,
    pub nonce: String,
    pub why: Why,
}

pub fn parse_refusal(text: &str, sig: &str, server: &[u8; 32]) -> Result<Refusal, String> {
    let bad = || "The key server's answer is not valid.".to_string();
    let sig: [u8; 64] = unb64(sig).and_then(|s| s.try_into().ok()).ok_or_else(bad)?;
    if !ed::verify(server, D_REFUSAL, text.as_bytes(), &sig) {
        return Err(bad());
    }
    let v = fields(text, &["ref", "key", "nonce", "refused"]).ok_or_else(bad)?;
    let why = match v[3] {
        "revoked" => Why::Revoked,
        "moved" => Why::Moved,
        _ => return Err(bad()),
    };
    Ok(Refusal { ref_: v[0].into(), key: v[1].into(), nonce: v[2].into(), why })
}

// ---- the lock file -----------------------------------------------------------------------------------------------------

/// `<root>/templates/locks/<ref>.md`: one per template key on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockFile {
    /// The helper this key was installed into; `-` before the install.
    pub bot: String,
    pub id: String,
    pub version: u32,
    pub ref_: String,
    pub key_id: String,
    /// The wrapped content key of the installed version (kept so a later version can be told apart).
    pub wrapped: String,
    pub lease_text: String,
    pub lease_sig: String,
    /// The highest time this PC has seen (seconds): a clock set back is noticed.
    pub seen: i64,
    /// `revoked` or `moved` once the server said so in a signed answer; the lease is gone then.
    pub refused: String,
}

pub fn locks_dir(root: &Path) -> PathBuf {
    root.join("templates").join("locks")
}

fn lock_path(root: &Path, ref_: &str) -> Option<PathBuf> {
    (ref_.len() == 64 && ref_.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())).then(|| locks_dir(root).join(format!("{ref_}.md")))
}

impl LockFile {
    pub fn text(&self) -> String {
        let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        // The lease text has line breaks: it is kept as base64url on one line.
        format!(
            "---\nbot: {}\nid: {}\nversion: {}\nref: {}\nkey id: {}\nwrapped: {}\nlease: {}\nlease sig: {}\nseen: {}\nrefused: {}\n---\n",
            one(&self.bot), self.id, self.version, self.ref_, self.key_id, self.wrapped, b64(self.lease_text.as_bytes()), self.lease_sig, self.seen, self.refused
        )
    }

    pub fn parse(text: &str) -> Option<LockFile> {
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() != 12 || lines[0] != "---" || lines[11] != "---" {
            return None;
        }
        let keys = ["bot", "id", "version", "ref", "key id", "wrapped", "lease", "lease sig", "seen", "refused"];
        let v: Vec<&str> = keys.iter().enumerate().map(|(i, k)| lines[i + 1].strip_prefix(&format!("{k}:")).map(str::trim)).collect::<Option<_>>()?;
        Some(LockFile {
            bot: v[0].into(),
            id: v[1].into(),
            version: v[2].parse().ok()?,
            ref_: v[3].into(),
            key_id: v[4].into(),
            wrapped: v[5].into(),
            lease_text: String::from_utf8(unb64(v[6])?).ok()?,
            lease_sig: v[7].into(),
            seen: v[8].parse().ok()?,
            refused: v[9].into(),
        })
    }
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("could not save the key: {e}"))
}

pub fn read_at(path: &Path) -> Option<LockFile> {
    // A lock file is small; anything bigger is not ours.
    std::fs::metadata(path).ok().filter(|m| m.len() < 16_000)?;
    LockFile::parse(&std::fs::read_to_string(path).ok()?)
}

pub fn read(root: &Path, ref_: &str) -> Option<LockFile> {
    read_at(&lock_path(root, ref_)?)
}

pub fn write(root: &Path, f: &LockFile) -> Result<(), String> {
    let _files = crate::potato::store::files_lock();
    write_atomic(&lock_path(root, &f.ref_).ok_or("bad template reference")?, &f.text())
}

/// Read, change, write: all under the files lock, so the gate's `seen:`, a renewal and a refusal cannot undo each other. `change`
/// returns false to leave the file as it is.
pub fn update(root: &Path, ref_: &str, change: impl FnOnce(&mut LockFile) -> bool) -> Result<(), String> {
    let _files = crate::potato::store::files_lock();
    let Some(mut f) = read(root, ref_) else { return Ok(()) };
    if change(&mut f) {
        write(root, &f)?;
    }
    Ok(())
}

pub fn write_at(path: &Path, f: &LockFile) -> Result<(), String> {
    write_atomic(path, &f.text())
}

/// Every lock file on this PC (a broken one is skipped: it holds no lease, and the gate below does not know its bot).
pub fn all(root: &Path) -> Vec<LockFile> {
    let Ok(rd) = std::fs::read_dir(locks_dir(root)) else { return Vec::new() };
    rd.filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x == "md")).filter_map(|e| read_at(&e.path())).collect()
}

/// The lock files of one helper.
pub fn of_bot(root: &Path, bot: &str) -> Vec<LockFile> {
    all(root).into_iter().filter(|l| l.bot == bot).collect()
}

/// The helper named by each lock file that does NOT parse (damaged, or too big): its `bot:` line is read leniently. Such a file
/// counts as a lock, never as no lock, so damaging it does not set a helper free.
fn damaged(root: &Path) -> Vec<(PathBuf, String)> {
    let Ok(rd) = std::fs::read_dir(locks_dir(root)) else { return Vec::new() };
    rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md") && read_at(p).is_none()).map(|p| {
        let bot = lenient_bot(&p);
        (p, bot)
    }).collect()
}

/// The `bot:` line of a lock file that does not parse (first 600 bytes only); empty when there is none.
fn lenient_bot(p: &Path) -> String {
    let head = std::fs::File::open(p).ok().map(|f| {
        let mut buf = Vec::new();
        let _ = f.take(600).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });
    head.and_then(|h| h.lines().find_map(|l| l.strip_prefix("bot:").map(|b| b.trim().to_string()))).unwrap_or_default()
}

/// The helper a DAMAGED lock file for this template names (so a key entered again can re-attach it).
pub fn damaged_bot(root: &Path, ref_: &str) -> Option<String> {
    let p = lock_path(root, ref_)?;
    (p.exists() && read_at(&p).is_none()).then(|| lenient_bot(&p)).filter(|b| !b.is_empty() && b != "-")
}

/// True when this helper came from a locked template (it can never be shared again, and it runs only with a good lease).
pub fn has_lock(root: &Path, bot: &str) -> bool {
    !of_bot(root, bot).is_empty() || damaged(root).iter().any(|(_, b)| b == bot)
}

/// A helper was deleted: its locks go with it, so a new helper with the same name starts free (and nothing keeps asking a server).
pub fn forget_bot(root: &Path, bot: &str) -> Result<(), String> {
    let _files = crate::potato::store::files_lock();
    let mine: Vec<PathBuf> = std::fs::read_dir(locks_dir(root)).into_iter().flatten().filter_map(Result::ok).map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .filter(|p| read_at(p).map_or_else(|| damaged(root).iter().any(|(d, b)| d == p && b == bot), |l| l.bot == bot)).collect();
    mine.iter().try_for_each(|p| std::fs::remove_file(p).or_else(|e| if p.exists() { Err(e) } else { Ok(()) })).map_err(|e| format!("could not remove the key of a deleted helper: {e}"))
}

/// Ties a key to a helper at install time: refused when another helper still holds it. A holder that was erased is replaced.
pub fn claim(root: &Path, mut f: LockFile, bot: &str) -> Result<(), String> {
    if let Some(old) = read(root, &f.ref_) {
        if old.bot != bot && old.bot != "-" && crate::potato::store::require_bot(root, &old.bot).is_ok() {
            return Err(format!("This key is already used by the helper \"{}\".", old.bot));
        }
    }
    f.bot = bot.to_string();
    write(root, &f)
}

/// A signed refusal: the lease is dropped, the lock stays (so the helper stays paused, whatever the buyer deletes).
pub fn refuse(root: &Path, ref_: &str, why: Why) -> Result<(), String> {
    update(root, ref_, |f| {
        f.lease_text.clear();
        f.lease_sig.clear();
        f.wrapped.clear();
        f.refused = if why == Why::Revoked { "revoked" } else { "moved" }.into();
        true
    })
}

// ---- the gate ----------------------------------------------------------------------------------------------------------

const DAMAGED: &str = "Paused: the key file of this helper is damaged. Open the template file again and enter the key.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    /// The lease ran out, or the clock was set back: connect to the internet so the key can be checked.
    Offline,
    Revoked,
    Moved,
    /// This build has no key server to check the lease with.
    NoServer,
    /// The lease is not for this PC, or not valid.
    Invalid,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: State,
    pub ref_: String,
    pub id: String,
    /// The lease ends at this time (seconds), when there is one.
    pub until: i64,
    /// The lease was issued at this time (seconds): "checked today".
    pub checked: i64,
    pub say: String,
}

fn verdict(f: &LockFile, at: i64) -> (State, i64, i64, String) {
    let paused = |s: State, m: &str| (s, 0, 0, m.to_string());
    match f.refused.as_str() {
        "revoked" => return paused(State::Revoked, "Paused: the seller turned off this key. Open the template file again and enter a new key to continue."),
        "moved" => return paused(State::Moved, "Paused: the seller moved this key to another computer. Open the template file again and enter the key to continue here."),
        _ => {}
    }
    let Some(server) = keyservice::server_key() else { return paused(State::NoServer, "Paused: this version cannot check keys.") };
    let Ok(l) = parse_lease(&f.lease_text, &f.lease_sig, &server) else { return paused(State::Invalid, "Paused: connect to the internet so the key can be checked.") };
    let mine = device_pub(&f.ref_).map(|p| device_hash(&p));
    if l.ref_ != f.ref_ || l.key != f.key_id || mine.as_deref() != Ok(l.device.as_str()) {
        return paused(State::Invalid, "Paused: this key is not set up for this computer.");
    }
    if at + ROLLBACK_MARGIN < f.seen {
        return (State::Offline, l.until, l.issued, "Paused: the clock of this computer is wrong. Connect to the internet so the key can be checked.".into());
    }
    if at >= l.until {
        return (State::Offline, l.until, l.issued, "Paused: connect to the internet so the key can be checked.".into());
    }
    (State::Ok, l.until, l.issued, String::new())
}

/// May this helper run? `Ok` when it has no lock, or every lock has a good lease on this PC. Files only, no network.
pub fn gate(root: &Path, bot: &str) -> Result<(), String> {
    gate_at(root, bot, now())
}

pub fn gate_at(root: &Path, bot: &str, at: i64) -> Result<(), String> {
    if damaged(root).iter().any(|(_, b)| b == bot) {
        return Err(DAMAGED.into());
    }
    for f in of_bot(root, bot) {
        let (state, _, _, say) = verdict(&f, at);
        // The highest time seen only moves forward, and is written rarely (this runs on every step). Re-read under the lock:
        // a renewal or a refusal that landed meanwhile is never overwritten.
        if at > f.seen + SEEN_EVERY {
            let _ = update(root, &f.ref_, |cur| {
                let go = cur.refused.is_empty() && at > cur.seen + SEEN_EVERY;
                if go {
                    cur.seen = at;
                }
                go
            });
        }
        if state != State::Ok {
            return Err(say);
        }
    }
    Ok(())
}

/// What the page shows for a locked helper (`None`: not locked).
pub fn status(root: &Path, bot: &str) -> Option<Status> {
    let Some(f) = of_bot(root, bot).into_iter().next() else {
        return has_lock(root, bot).then(|| Status { state: State::Invalid, ref_: String::new(), id: String::new(), until: 0, checked: 0, say: DAMAGED.into() });
    };
    let (state, until, checked, say) = verdict(&f, now());
    Some(Status { state, ref_: f.ref_, id: f.id, until, checked, say })
}

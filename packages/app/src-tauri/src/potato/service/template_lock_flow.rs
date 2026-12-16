//! Locked templates in the engine: opening a locked pack (header only), unlocking it with a key, the seller's keys, and the
//! lease of a helper that came from a lock. The network is a `&dyn KeyService` the CALLER passes (commands pass the real client;
//! tests pass `Memory`), and it is never used while the workflow lock or the files lock is held. Codes are never stored, never
//! logged, never put in an error text.
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};

use serde_json::{json, Value};

use super::template_flow::bad;
use super::*;
use crate::keys::SigningKey;
use crate::potato::service::portable::slug;
use crate::potato::template::keyservice::{self, check_granted, KeyErr, KeyService, RenewReq, UnlockReq};
use crate::potato::template::pack::{self, LockedPack};
use crate::potato::template::{lock, preview, sign, staging};
use crate::potato::{labs, store};

pub const NO_SERVER: &str = "Locking needs a key server. Not set up yet.";
/// The workflow tick looks at leases at most this often.
const LEASE_TICK_EVERY_MS: i64 = 15 * 60_000;
static LAST_LEASE_TICK: AtomicI64 = AtomicI64::new(0);

/// Whether the lease tick is due. Saturating, so no clock value can overflow it.
fn tick_due(now: i64, last: i64) -> bool {
    now.saturating_sub(last) >= LEASE_TICK_EVERY_MS
}

fn say(e: KeyErr) -> StoreError {
    bad(e.text())
}

fn published_path(root: &Path) -> std::path::PathBuf {
    root.join("templates").join("published.md")
}

/// `<ref> <id> <version> <helper>` per line: the locked templates this PC's seller key has published, and the helper each came from
/// (the helper id, so a rename does not lose the Keys button; empty when it was not known).
fn published(root: &Path) -> Vec<(String, String, u32, String)> {
    let text = std::fs::read_to_string(published_path(root)).unwrap_or_default();
    text.lines().filter_map(|l| {
        let mut p = l.split(' ');
        Some((p.next()?.to_string(), p.next()?.to_string(), p.next()?.parse().ok()?, p.next().unwrap_or("").to_string()))
    }).collect()
}

fn draft_bot_path(root: &Path, id: &str) -> std::path::PathBuf {
    root.join("templates").join("draft-bots").join(id)
}

impl Service {
    /// Which helper a draft came from, kept next to (not inside) the draft files so it is never packed.
    pub(super) fn remember_draft_bot(&self, draft: &str, bot: &str) {
        let p = draft_bot_path(&self.root, draft);
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(&self.root)).and_then(|_| std::fs::write(&p, bot));
    }

    fn locks_on(&self) -> Result<()> {
        if labs::template_locks_on() { Ok(()) } else { Err(StoreError::new("POTATO_TEMPLATE_LOCKS_OFF", "Turn on Template keys (and Templates) in Labs first.")) }
    }

    /// Whether this build can lock and unlock at all (a key server is set up).
    pub fn template_locks_ready(&self) -> bool {
        labs::template_locks_on() && keyservice::configured().is_some()
    }

    // ---- the buyer: open the header, unlock with a key ----------------------------------------------------------------------

    /// A locked pack was opened: only its outer files are kept (in `incoming/<n>/locked/`), and only the open header goes back.
    pub(super) fn template_open_locked(&self, lp: &LockedPack) -> Result<Value> {
        self.locks_on()?;
        sign::check_pin(&self.root, &lp.head.id, &lp.key).map_err(bad)?;
        let _files = store::files_lock();
        let n = staging::new_incoming(&self.root).map_err(bad)?;
        staging::write_files(&staging::incoming_dir(&self.root, n).join("locked"), &lp.files).map_err(bad)?;
        Ok(json!({
            "incoming": n,
            "locked": true,
            "head": lp.head,
            "fingerprint": sign::fingerprint(&lp.key),
            "ready": keyservice::configured().is_some(),
        }))
    }

    /// Asks the key server for this key on this PC; with its answer opens the pack and returns the normal preview. The key's lease
    /// waits next to the files (`incoming/<n>/lock.md`) until install ties it to the new helper.
    pub fn template_unlock(&self, ks: &dyn KeyService, n: u32, code: &str) -> Result<Value> {
        self.tpl_on()?;
        self.locks_on()?;
        let server = keyservice::server_key().ok_or_else(|| bad(NO_SERVER))?;
        let dir = staging::incoming_dir(&self.root, n);
        let outer = staging::read_files(&dir.join("locked")).map_err(bad)?;
        let lp = match pack::open(&pack::pack(&outer)).map_err(bad)? {
            pack::Opened::Locked(lp) => lp,
            pack::Opened::Free(_) => return Err(bad("That template is not locked.")),
        };
        sign::check_pin(&self.root, &lp.head.id, &lp.key).map_err(bad)?;
        let code = code.trim();
        if code.is_empty() || code.len() > 40 {
            return Err(bad("That key is not right."));
        }
        let ref_ = lock::template_ref(&lp.head.id, &lp.key);
        let device = lock::device_pub(&ref_).map_err(bad)?;
        let nonce = keyservice::new_nonce();
        let g = ks.unlock(&UnlockReq { ref_: &ref_, version: lp.head.version, code, device_pub: device.clone(), nonce: nonce.clone() }).map_err(say)?;
        let lease = check_granted(&g, &ref_, &device, &nonce, &server).map_err(say)?;
        let wrapped = g.wrapped.clone().ok_or_else(|| bad("The key server's answer is not valid."))?;
        let content = lock::open_wrapped(&ref_, lp.head.version, &wrapped).map_err(bad)?;
        let files = pack::unlock(&lp, &content).map_err(bad)?;
        let (pv, seller) = preview::preview(&files).map_err(bad)?;
        if seller.key != lp.key || pv.id != lp.head.id {
            return Err(bad("The unlocked template does not match its lock."));
        }
        let _files = store::files_lock();
        // A helper whose key was turned off or moved is paused for good unless the person comes back with a key the server accepts:
        // the same helper is then re-attached (nothing is installed again, its notes stay).
        let damaged = lock::damaged_bot(&self.root, &ref_).filter(|b| self.require_bot(b).is_ok());
        if let Some(old) = lock::read(&self.root, &ref_).filter(|o| !o.refused.is_empty() && o.bot != "-" && self.require_bot(&o.bot).is_ok()).map(|o| o.bot).or(damaged.clone()) {
            let (text, sig, key_id, wrapped, issued) = (g.lease_text.clone(), g.lease_sig.clone(), lease.key.clone(), wrapped.clone(), lease.issued);
            if damaged.is_some() {
                // The file cannot be read: it is replaced, for the helper it names, by a fresh one from this answer.
                let file = lock::LockFile { bot: old.clone(), id: pv.id.clone(), version: pv.version, ref_: ref_.clone(), key_id, wrapped, lease_text: text, lease_sig: sig, seen: issued, refused: String::new() };
                lock::write(&self.root, &file).map_err(bad)?;
            } else {
                lock::update(&self.root, &ref_, |cur| {
                    (cur.key_id, cur.lease_text, cur.lease_sig, cur.wrapped, cur.refused, cur.seen) = (key_id, text, sig, wrapped, String::new(), issued);
                    true
                }).map_err(bad)?;
            }
            return Ok(json!({ "incoming": n, "rebound": true, "bot": old }));
        }
        staging::write_files(&dir.join("original"), &files).map_err(bad)?;
        let file = lock::LockFile { bot: "-".into(), id: pv.id.clone(), version: pv.version, ref_, key_id: lease.key, wrapped, lease_text: g.lease_text, lease_sig: g.lease_sig, seen: lease.issued, refused: String::new() };
        lock::write_at(&dir.join("lock.md"), &file).map_err(bad)?;
        Ok(json!({ "incoming": n, "preview": pv, "hash": pv.hash }))
    }

    // ---- the seller: lock a pack, keys ------------------------------------------------------------------------------------

    /// Like `template_export_pack`, but the pack is locked: a fresh content key encrypts the inner pack, and the key server is
    /// given that content key (once per version) before the file is handed back. A file nobody can unlock is never returned.
    pub fn template_export_locked(&self, ks: &dyn KeyService, id: &str, ok: &[String], read: &[String], key: &SigningKey, link: Option<&str>) -> Result<Value> {
        self.tpl_on()?;
        self.locks_on()?;
        keyservice::configured().ok_or_else(|| bad(NO_SERVER))?;
        let (files, doc) = self.export_reviewed(id, ok, read)?;
        let content = crate::secure_core::crypto::random_bytes::<32>();
        let text = pack::lock(&files, &content, key).map_err(bad)?;
        let ref_ = ks.publish(key, &doc.id, doc.version, &content).map_err(say)?;
        {
            let _files = store::files_lock();
            let mut all = std::fs::read_to_string(published_path(&self.root)).unwrap_or_default();
            let bot = std::fs::read_to_string(draft_bot_path(&self.root, id)).unwrap_or_default();
            all.push_str(&format!("{ref_} {} {} {}\n", doc.id, doc.version, bot.trim()));
            std::fs::create_dir_all(self.root.join("templates")).map_err(|e| bad(e.to_string()))?;
            std::fs::write(published_path(&self.root), all).map_err(|e| bad(format!("could not remember the template: {e}")))?;
        }
        let hash = pack::sha256(&text);
        let share = crate::potato::template::fetch::share_text(link, &hash, &doc.id).map_err(bad)?;
        Ok(json!({ "text": text, "sha256": hash, "shareText": share, "name": format!("{}.potato-template.txt", doc.id), "locked": true, "ref": ref_ }))
    }

    /// The locked templates published from this helper's name (`[{ref, id, version}]`), for the "Keys" button.
    pub fn template_published(&self, bot: &str) -> Result<Value> {
        self.tpl_on()?;
        self.require_bot(bot)?;
        let id = slug(&self.name_of(bot), 40);
        let id = if id.is_empty() { "helper".to_string() } else { id };
        // By the helper it came from; a line without one (older) falls back to the helper's current name.
        let list: Vec<Value> = published(&self.root).into_iter().filter(|(_, i, _, b)| if b.is_empty() { *i == id } else { b == bot }).map(|(r, i, v, _)| json!({ "ref": r, "id": i, "version": v })).collect();
        Ok(json!(list))
    }

    fn own_ref(&self, ref_: &str) -> Result<()> {
        self.tpl_on()?;
        self.locks_on()?;
        published(&self.root).iter().any(|(r, ..)| r == ref_).then_some(()).ok_or_else(|| bad("This template was not locked from this computer."))
    }

    pub fn template_keys(&self, ks: &dyn KeyService, key: &SigningKey, ref_: &str) -> Result<Value> {
        self.own_ref(ref_)?;
        Ok(json!({ "keys": ks.list_keys(key, ref_).map_err(say)?, "now": lock::now() }))
    }

    /// Makes a key. The code is returned ONCE: the server keeps a hash, and the app keeps nothing.
    pub fn template_key_new(&self, ks: &dyn KeyService, key: &SigningKey, ref_: &str, label: &str) -> Result<Value> {
        self.own_ref(ref_)?;
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty() || label.chars().count() > 40 {
            return Err(bad("Give the key a name (40 letters at most)."));
        }
        let k = ks.new_key(key, ref_, &label).map_err(say)?;
        Ok(json!({ "keyId": k.key_id, "code": k.code }))
    }

    pub fn template_key_revoke(&self, ks: &dyn KeyService, key: &SigningKey, ref_: &str, key_id: &str) -> Result<()> {
        self.own_ref(ref_)?;
        ks.revoke(key, ref_, key_id).map_err(say)
    }

    pub fn template_key_reset(&self, ks: &dyn KeyService, key: &SigningKey, ref_: &str, key_id: &str) -> Result<()> {
        self.own_ref(ref_)?;
        ks.reset(key, ref_, key_id).map_err(say)
    }

    // ---- the lease of a locked helper -------------------------------------------------------------------------------------

    /// What the helper's page shows (`null` for a helper that did not come from a lock).
    pub fn template_lock_status(&self, bot: &str) -> Result<Value> {
        self.require_bot(bot)?;
        Ok(lock::status(&self.root, bot).map_or(Value::Null, |s| json!(s)))
    }

    /// Asks the server about one lock now. Only a SIGNED refusal that answers this request pauses the helper (the lease is dropped,
    /// the lock stays); a network error, a 5xx or anything unsigned leaves it running until its lease ends.
    fn renew_one(&self, ks: &dyn KeyService, f: &lock::LockFile) -> std::result::Result<(), KeyErr> {
        let server = keyservice::server_key().ok_or_else(|| KeyErr::Offline(NO_SERVER.into()))?;
        if !f.refused.is_empty() {
            return Err(KeyErr::Refused(if f.refused == "moved" { lock::Why::Moved } else { lock::Why::Revoked }));
        }
        let device = lock::device_pub(&f.ref_).map_err(KeyErr::Offline)?;
        let nonce = keyservice::new_nonce();
        match ks.renew(&RenewReq { ref_: &f.ref_, key_id: &f.key_id, version: f.version, device_pub: device.clone(), nonce: nonce.clone() }) {
            Ok(g) => {
                let l = check_granted(&g, &f.ref_, &device, &nonce, &server)?;
                if l.key != f.key_id {
                    return Err(KeyErr::Offline("The key server's answer is not valid.".into()));
                }
                // The server's key file is stored only when it opens on this PC for this version: a bad one is refused, the old stays.
                if let Some(w) = &g.wrapped {
                    if w.len() > 200 || lock::open_wrapped(&f.ref_, f.version, w).is_err() {
                        return Err(KeyErr::Offline("The key server's answer is not valid.".into()));
                    }
                }
                // Re-read under the lock: the file may have moved on (seen:) while the network call ran. A good signed lease proves the
                // person is online, so "highest time seen" goes back to the server's time: a clock that was wrong once does not pause for good.
                let issued = l.issued;
                lock::update(&self.root, &f.ref_, |cur| {
                    if !cur.refused.is_empty() {
                        return false;
                    }
                    (cur.lease_text, cur.lease_sig) = (g.lease_text.clone(), g.lease_sig.clone());
                    if let Some(w) = &g.wrapped {
                        cur.wrapped = w.clone();
                    }
                    cur.seen = issued;
                    true
                }).map_err(KeyErr::Offline)
            }
            Err(KeyErr::Refused(why)) => {
                lock::refuse(&self.root, &f.ref_, why).map_err(KeyErr::Offline)?;
                Err(KeyErr::Refused(why))
            }
            Err(e) => Err(e),
        }
    }

    /// "Check now": asks about every key of this helper in the foreground. Returns the new status, or says why it could not.
    pub fn template_lock_check(&self, ks: &dyn KeyService, bot: &str) -> Result<Value> {
        self.require_bot(bot)?;
        let mut why: Option<KeyErr> = None;
        for f in lock::of_bot(&self.root, bot) {
            match self.renew_one(ks, &f) {
                Err(KeyErr::Refused(_)) | Ok(()) => {}
                Err(e) => why = Some(e),
            }
        }
        let status = lock::status(&self.root, bot).map_or(Value::Null, |s| json!(s));
        Ok(json!({ "status": status, "problem": why.map(|e| e.text()) }))
    }

    /// Every lock whose lease is older than a day (or over): asked again. Offline is not an error here. Returns how many were renewed.
    pub fn template_renew_leases(&self, ks: &dyn KeyService) -> usize {
        let at = lock::now();
        let mut renewed = 0;
        for f in lock::all(&self.root) {
            let due = f.refused.is_empty() && !f.lease_text.is_empty() && lock::parse_lease(&f.lease_text, &f.lease_sig, &keyservice::server_key().unwrap_or([0; 32])).map_or(true, |l| at - l.issued >= lock::RENEW_AFTER);
            if due && self.renew_one(ks, &f).is_ok() {
                renewed += 1;
            }
        }
        renewed
    }

    /// From the workflow tick (and at start): renew due leases on a background thread, at most every 15 minutes. No timer of its own.
    pub(crate) fn template_lease_tick(&self) {
        // No network for a person who turned the feature off.
        if !labs::template_locks_on() {
            return;
        }
        let now = self.host.now_ms();
        if !tick_due(now, LAST_LEASE_TICK.load(Ordering::SeqCst)) {
            return;
        }
        LAST_LEASE_TICK.store(now, Ordering::SeqCst);
        let (Some(ks), Some(me)) = (keyservice::current(), self.me.upgrade()) else { return };
        if lock::all(&self.root).is_empty() {
            return;
        }
        std::thread::spawn(move || {
            me.template_renew_leases(&*ks);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::tick_due;

    #[test]
    fn the_lease_tick_never_overflows_whatever_the_clock_or_the_last_value() {
        assert!(tick_due(1_800_000_000_000, 0));
        assert!(tick_due(5, i64::MIN));
        assert!(tick_due(i64::MAX, i64::MIN));
        assert!(!tick_due(1_000, 999));
        assert!(!tick_due(i64::MIN, i64::MAX));
    }
}

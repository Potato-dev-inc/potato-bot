//! The gate and the install rules of a helper that came from a locked template, with `keyservice::Memory` as the key server (the
//! same rules in RAM) and a fake clock. Nothing opens a connection. Every key and code is made here and fake.
use std::path::PathBuf;

use super::install::install_with;
use super::keyservice::{self, KeyService, Memory, RenewReq, UnlockReq};
use super::lock::{self, LockFile};
use super::pack::{self, sha256, Opened};
use super::test_data::*;
use super::{export, Files};
use crate::potato::store;
use crate::potato::workflow::files as wfiles;

const T0: i64 = 1_800_000_000;
const DAY: &str = "2026-12-12";
const NOW: i64 = 1_000;
const CK: [u8; 32] = [1u8; 32];
const WEEK: i64 = 7 * 86_400;

pub(super) struct World {
    pub root: PathBuf,
    pub mem: Memory,
    pub ref_: String,
    pub inner: Files,
    pub lock: LockFile,
}

/// A seller publishes a locked template and makes a key; this PC (slot `[3; 32]`) unlocks it. Nothing is installed yet.
pub(super) fn world(name: &str) -> World {
    lock::set_now_for_test(T0);
    lock::set_buyer_for_test([3u8; 32]);
    let root = root(name);
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let text = pack::lock(&base(), &CK, &key()).unwrap();
    let ref_ = mem.publish(&key(), "shop-keeper", 1, &CK).unwrap();
    let code = mem.new_key(&key(), &ref_, "Yuki").unwrap().code;
    let (lock, inner) = unlock_here(&mem, &text, &code).unwrap();
    World { root, mem, ref_, inner, lock }
}

/// What the app does to unlock on THIS PC (whatever buyer slot is set).
pub(super) fn unlock_here(mem: &Memory, text: &str, code: &str) -> Result<(LockFile, Files), String> {
    let Opened::Locked(lp) = pack::open(text)? else { return Err("not locked".into()) };
    let ref_ = lock::template_ref(&lp.head.id, &lp.key);
    let dev = lock::device_pub(&ref_)?;
    let nonce = keyservice::new_nonce();
    let g = mem.unlock(&UnlockReq { ref_: &ref_, version: lp.head.version, code, device_pub: dev.clone(), nonce: nonce.clone() }).map_err(|e| e.text())?;
    let lease = keyservice::check_granted(&g, &ref_, &dev, &nonce, &mem.public()).map_err(|e| e.text())?;
    let wrapped = g.wrapped.clone().unwrap();
    let content = lock::open_wrapped(&ref_, lp.head.version, &wrapped)?;
    let inner = pack::unlock(&lp, &content)?;
    Ok((LockFile { bot: "-".into(), id: lp.head.id, version: lp.head.version, ref_, key_id: lease.key, wrapped, lease_text: g.lease_text, lease_sig: g.lease_sig, seen: lock::now(), refused: String::new() }, inner))
}

fn hash(f: &Files) -> String {
    sha256(&pack::pack(f))
}

pub(super) fn install_into(w: &World, bot: &str) -> Result<usize, String> {
    let _ = store::add_bot(&w.root, bot, "fish", 1);
    install_with(&w.root, bot, &w.inner, None, &hash(&w.inner), &[], NOW, DAY, Some(w.lock.clone()))
}

/// The helper is installed, practised and switched on.
fn running(w: &World) -> String {
    install_into(w, "mochi").unwrap();
    let seen = wfiles::read(&w.root, "mochi", "new-order").loaded.unwrap().hash;
    wfiles::mark_practiced(&w.root, "mochi", "new-order", &seen).unwrap();
    wfiles::switch(&w.root, "mochi", "new-order", true, Some(&seen)).unwrap();
    seen
}

fn done(w: World) {
    let _ = std::fs::remove_dir_all(&w.root);
}

#[test]
fn a_locked_helper_runs_with_a_good_lease_and_pauses_when_it_runs_out() {
    let w = world("lease_run");
    running(&w);
    assert!(wfiles::is_live(&w.root, "mochi", "new-order").is_some());
    let s = lock::status(&w.root, "mochi").unwrap();
    assert_eq!((s.state, s.until, s.checked), (lock::State::Ok, T0 + WEEK, T0));
    // Offline for six days: still runs.
    lock::set_now_for_test(T0 + 6 * 86_400);
    assert!(wfiles::is_live(&w.root, "mochi", "new-order").is_some());
    // Past `until`: paused, with the reason, and switching on is refused too.
    lock::set_now_for_test(T0 + WEEK + 1);
    assert!(wfiles::is_live(&w.root, "mochi", "new-order").is_none());
    assert_eq!(lock::status(&w.root, "mochi").unwrap().state, lock::State::Offline);
    let seen = wfiles::read(&w.root, "mochi", "new-order").loaded.unwrap().hash;
    wfiles::switch(&w.root, "mochi", "new-order", false, None).unwrap();
    let e = wfiles::switch(&w.root, "mochi", "new-order", true, Some(&seen)).unwrap_err();
    assert!(e[0].msg.contains("connect to the internet"), "{e:?}");
    done(w);
}

#[test]
fn a_clock_set_back_counts_as_expired_and_time_only_moves_forward() {
    let w = world("lease_clock");
    running(&w);
    lock::set_now_for_test(T0 + 3 * 86_400);
    assert!(wfiles::is_live(&w.root, "mochi", "new-order").is_some());
    assert_eq!(lock::read(&w.root, &w.ref_).unwrap().seen, T0 + 3 * 86_400, "the highest time seen is kept");
    lock::set_now_for_test(T0 + 3 * 86_400 - 7_200);
    assert!(wfiles::is_live(&w.root, "mochi", "new-order").is_none(), "two hours back");
    assert!(lock::status(&w.root, "mochi").unwrap().say.contains("clock"));
    lock::set_now_for_test(T0 + 3 * 86_400 - 1_800);
    assert!(wfiles::is_live(&w.root, "mochi", "new-order").is_some(), "half an hour of drift is allowed");
    assert_eq!(lock::read(&w.root, &w.ref_).unwrap().seen, T0 + 3 * 86_400, "going back never lowers it");
    done(w);
}

#[test]
fn a_lease_for_another_pc_or_with_a_bad_signature_or_from_another_server_is_not_a_lease() {
    let w = world("lease_bad");
    running(&w);
    assert!(lock::gate(&w.root, "mochi").is_ok());
    // Another PC (a copied profile): the lease names the first PC's device.
    lock::set_buyer_for_test([4u8; 32]);
    assert!(lock::gate(&w.root, "mochi").unwrap_err().contains("not set up for this computer"));
    lock::set_buyer_for_test([3u8; 32]);
    // A signature that does not verify.
    let mut f = lock::read(&w.root, &w.ref_).unwrap();
    f.lease_sig = f.lease_sig.chars().rev().collect();
    lock::write(&w.root, &f).unwrap();
    assert!(lock::gate(&w.root, "mochi").is_err());
    // A lease text changed after it was signed (a longer `until`).
    let mut f = w.lock.clone();
    f.bot = "mochi".into();
    f.lease_text = f.lease_text.replace(&format!("until: {}", T0 + WEEK), &format!("until: {}", T0 + 10 * WEEK));
    lock::write(&w.root, &f).unwrap();
    assert!(lock::gate(&w.root, "mochi").is_err(), "an edited lease");
    // The real file again; a server key the app does not trust.
    let mut f = w.lock.clone();
    f.bot = "mochi".into();
    lock::write(&w.root, &f).unwrap();
    assert!(lock::gate(&w.root, "mochi").is_ok());
    let other = keyservice::Config { url: "http://127.0.0.1:1".into(), server_key: ed25519_other() };
    keyservice::set_config_for_test(Some(other));
    assert!(lock::gate(&w.root, "mochi").is_err(), "a lease signed by another server");
    keyservice::set_config_for_test(None);
    assert!(lock::gate(&w.root, "mochi").unwrap_err().contains("cannot check keys"), "no key server in this build: paused");
    done(w);
}

fn ed25519_other() -> [u8; 32] {
    crate::secure_core::sign::public_of(&crate::keys::SigningKey::from_bytes(&[0x77; 32]))
}

#[test]
fn a_signed_refusal_pauses_for_good_and_the_lock_outlives_the_workflows() {
    let w = world("lease_refuse");
    running(&w);
    lock::refuse(&w.root, &w.ref_, lock::Why::Revoked).unwrap();
    assert!(wfiles::is_live(&w.root, "mochi", "new-order").is_none());
    assert_eq!(lock::status(&w.root, "mochi").unwrap().state, lock::State::Revoked);
    // The buyer deletes every workflow: the gate is per helper, so nothing a new workflow could do gets around it.
    std::fs::remove_dir_all(w.root.join("workflows").join("mochi")).unwrap();
    assert!(lock::has_lock(&w.root, "mochi"));
    assert!(lock::gate(&w.root, "mochi").is_err());
    // And the helper still cannot be shared again, with no workflow left.
    let e = export::draft(&w.root, "mochi", "Mochi", "Fake Seller", DAY).err().unwrap();
    assert!(e.contains("locked template"), "{e}");
    done(w);
}

#[test]
fn one_key_is_one_helper_and_a_free_or_locked_template_needs_the_right_install() {
    let w = world("lease_one");
    install_into(&w, "mochi").unwrap();
    let e = install_into(&w, "second").unwrap_err();
    assert!(e.contains("already used"), "{e}");
    assert!(lock::read(&w.root, &w.ref_).unwrap().bot == "mochi", "the first helper keeps the key");
    // A helper that was erased lets the key go.
    crate::potato::erase::bot(&w.root, "mochi").unwrap();
    assert_eq!(install_into(&w, "second").unwrap(), 1);
    // A locked template cannot be installed without its key, and a free one cannot carry a key.
    let _ = store::add_bot(&w.root, "third", "fish", 1);
    let e = install_with(&w.root, "third", &w.inner, None, &hash(&w.inner), &[], NOW, DAY, None).unwrap_err();
    assert!(e.contains("locked"), "{e}");
    let free = signed();
    let e = install_with(&w.root, "third", &free, None, &hash(&free), &[], NOW, DAY, Some(w.lock.clone())).unwrap_err();
    assert!(e.contains("not locked"), "{e}");
    done(w);
}

#[test]
fn the_renewal_rules_of_the_server_move_the_lease_and_revoke_or_reset_ends_it() {
    let w = world("lease_renew");
    let ask = |at: i64, dev: &[u8]| {
        lock::set_now_for_test(at);
        w.mem.renew(&RenewReq { ref_: &w.ref_, key_id: &w.lock.key_id, version: 1, device_pub: dev.to_vec(), nonce: keyservice::new_nonce() })
    };
    let mine = lock::device_pub(&w.ref_).unwrap();
    let g = ask(T0 + 3_600, &mine).unwrap();
    assert!(g.wrapped.is_some());
    // A different PC is "moved", and so is this one after a reset; after a revoke it is "revoked".
    lock::set_buyer_for_test([4u8; 32]);
    let other = lock::device_pub(&w.ref_).unwrap();
    assert_eq!(ask(T0 + 3_700, &other).unwrap_err(), keyservice::KeyErr::Refused(lock::Why::Moved));
    lock::set_buyer_for_test([3u8; 32]);
    w.mem.reset(&key(), &w.ref_, &w.lock.key_id).unwrap();
    assert_eq!(ask(T0 + 3_800, &mine).unwrap_err(), keyservice::KeyErr::Refused(lock::Why::Moved));
    w.mem.revoke(&key(), &w.ref_, &w.lock.key_id).unwrap();
    assert_eq!(ask(T0 + 3_900, &mine).unwrap_err(), keyservice::KeyErr::Refused(lock::Why::Revoked));
    // A refusal that answers another request (another nonce) is not trusted: it is just an offline answer.
    let server = w.mem.public();
    let text = format!("ref: {}\nkey: {}\nnonce: {}\nrefused: revoked", w.ref_, w.lock.key_id, "o".repeat(20));
    let sig = crate::keys::crypto::b64(&crate::secure_core::sign::sign(&crate::keys::SigningKey::from_bytes(&[0x51; 32]), lock::D_REFUSAL, text.as_bytes()));
    assert!(matches!(keyservice::check_refusal(&text, &sig, &w.ref_, &w.lock.key_id, &"n".repeat(20), &server), Err(keyservice::KeyErr::Offline(_))), "an old refusal cannot be replayed");
    assert!(keyservice::check_refusal(&text, &sig, &w.ref_, &w.lock.key_id, &"o".repeat(20), &server).is_ok());
    assert!(matches!(keyservice::check_refusal(&text, &"A".repeat(86), &w.ref_, &w.lock.key_id, &"o".repeat(20), &server), Err(keyservice::KeyErr::Offline(_))), "an unsigned refusal pauses nothing");
    done(w);
}

#[test]
fn the_server_address_comes_from_the_app_and_only_this_pc_in_debug_builds() {
    let env = |url: &'static str, key: &'static str| move |k: &str| Some(if k == "POTATO_KEY_SERVICE_URL" { url } else { key }.to_string());
    let key = crate::keys::crypto::b64(&[5u8; 32]);
    let key: &'static str = Box::leak(key.into_boxed_str());
    let ok = keyservice::config_from(env("http://127.0.0.1:8799", key), true).unwrap();
    assert_eq!((ok.url.as_str(), ok.server_key), ("http://127.0.0.1:8799", [5u8; 32]));
    assert!(keyservice::config_from(env("http://127.0.0.1:8799", key), false).is_none(), "a release build ignores the variables");
    for bad in ["https://127.0.0.1:8799", "http://localhost:8799", "http://127.0.0.1", "http://127.0.0.1:8799/x", "http://127.0.0.1.evil.example:80", "http://user@127.0.0.1:80", "http://10.0.0.5:8799", "http://127.0.0.1:99999", "http://[::1]:80", "https://keys.example.com"] {
        assert!(keyservice::config_from(env(bad, key), true).is_none(), "{bad}");
    }
    assert!(keyservice::config_from(env("http://127.0.0.1:8799", "not-a-key"), true).is_none());
    assert!(keyservice::config_from(|_| None, true).is_none(), "nothing set: no server, and Locked stays off");
}

#[test]
fn a_built_in_server_must_be_https() {
    // Empty today; the day an address is put in, this keeps it from being a plain http one.
    assert!(keyservice::BUILT_IN.map_or(true, |(url, _)| url.starts_with("https://")));
}

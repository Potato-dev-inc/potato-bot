//! Locked packs: the format, the encryption, and the formats the TS key server makes (`packages/potato-keys/test/fixtures/golden.json`).
//! Every key here is a fake made from a repeated byte.
use super::pack::{self, LockedPack, Opened};
use super::test_data::*;
use super::{lock as lockmod, sign, Files};
use crate::keys::crypto::{b64, unb64, unb64_32};
use crate::secure_core::crypto::{open_unpadded, seal_unpadded, P256Secret};
use crate::secure_core::sign as ed;

const CK: [u8; 32] = [1u8; 32];

fn locked_text() -> String {
    pack::lock(&base(), &CK, &key()).unwrap()
}

fn open_locked(text: &str) -> LockedPack {
    match pack::open(text).unwrap() {
        Opened::Locked(lp) => lp,
        Opened::Free(_) => panic!("not locked"),
    }
}

/// Changes the outer files and signs them again with the seller's own key (what a dishonest seller or a thorough attacker with the key could do).
fn resign(lp: &LockedPack, change: impl Fn(&mut Files)) -> String {
    let mut f = lp.files.clone();
    f.remove(sign::FILE);
    change(&mut f);
    let s = sign::sign_files(&f, &key(), &lp.head.seller);
    f.insert(sign::FILE.into(), s);
    pack::pack(&f)
}

#[test]
fn a_locked_pack_has_a_readable_header_and_an_unreadable_body_and_opens_with_the_key() {
    let text = locked_text();
    for secret in ["Be short and polite", "Shopee", "com.shopee.seller", "workflows/new-order"] {
        assert!(!text.contains(secret), "{secret} must not be readable in a locked pack");
    }
    let lp = open_locked(&text);
    assert_eq!((lp.head.id.as_str(), lp.head.version, lp.head.name.as_str(), lp.head.seller.as_str()), ("shop-keeper", 1, "Mochi", "Fake Seller"));
    assert!(text.contains("name: Mochi") && text.contains("seller: Fake Seller"));
    assert_eq!(lp.key, b64(&ed::public_of(&key())));
    assert_eq!(pack::body(&text).unwrap_err(), pack::NEEDS_KEY);
    let inner = pack::unlock(&lp, &CK).unwrap();
    assert!(inner["helper.md"].contains("locked: yes"));
    let mut want = base();
    want.insert("helper.md".into(), want["helper.md"].replace("locked: no", "locked: yes"));
    let mut got = inner.clone();
    got.remove(sign::FILE);
    assert_eq!(got, want);
    assert_eq!(sign::verify(&inner).unwrap().key, lp.key, "the inner signature is the same seller key");
}

#[test]
fn a_wrong_key_or_a_changed_byte_does_not_open() {
    let lp = open_locked(&locked_text());
    assert!(pack::unlock(&lp, &[2u8; 32]).is_err());
    // A changed part without a new signature: the outer pack is refused before any key is asked for.
    let mut f = lp.files.clone();
    let part = f.get_mut("body/part-01.txt").unwrap();
    let flip = if part.starts_with('A') { 'B' } else { 'A' };
    part.replace_range(0..1, &flip.to_string());
    assert!(pack::open(&pack::pack(&f)).is_err(), "signature");
    // Even re-signed by the seller key, the encryption notices.
    let again = open_locked(&resign(&lp, |f| {
        let p = f.get_mut("body/part-01.txt").unwrap();
        let flip = if p.starts_with('A') { 'B' } else { 'A' };
        p.replace_range(0..1, &flip.to_string());
    }));
    assert!(pack::unlock(&again, &CK).is_err(), "AEAD");
}

#[test]
fn the_header_is_bound_to_the_encryption_and_the_signature() {
    let lp = open_locked(&locked_text());
    for (from, to) in [("version: 1", "version: 2"), ("id: shop-keeper", "id: other-shop"), ("name: Mochi", "name: Boba")] {
        let mut f = lp.files.clone();
        f.insert("locked.md".into(), f["locked.md"].replace(from, to));
        assert!(pack::open(&pack::pack(&f)).is_err(), "{from}: not re-signed");
        let again = open_locked(&resign(&lp, |f| {
            f.insert("locked.md".into(), f["locked.md"].replace(from, to));
        }));
        assert!(pack::unlock(&again, &CK).is_err(), "{from}: re-signed");
    }
}

#[test]
fn missing_extra_and_out_of_order_parts_are_refused() {
    let lp = open_locked(&locked_text());
    assert!(pack::open(&resign(&lp, |f| { f.remove("body/part-01.txt"); })).is_err());
    assert!(pack::open(&resign(&lp, |f| { f.insert("body/part-03.txt".into(), "AAAA".into()); })).is_err(), "a gap in the numbers");
    assert!(pack::open(&resign(&lp, |f| { f.insert("notes/x.md".into(), "# x".into()); })).is_err(), "an extra file");
    assert!(pack::open(&resign(&lp, |f| { f.insert("body/part-02.txt".into(), String::new()); })).is_err(), "an empty part");
    assert!(pack::open(&resign(&lp, |f| { f.insert("body/part-02.txt".into(), "A".repeat(pack::MAX_PART + 1)); })).is_err(), "a part over 60 KB");
    let mut f = lp.files.clone();
    f.remove(sign::FILE);
    assert!(pack::open(&pack::pack(&f)).is_err(), "unsigned");
}

/// A locked pack made by hand, so a test can put anything inside (the real `lock` would refuse most of it).
fn forged(edit: impl Fn(&mut Files), signer: &crate::keys::SigningKey) -> String {
    let mut inner = base();
    inner.insert("helper.md".into(), inner["helper.md"].replace("locked: no", "locked: yes"));
    edit(&mut inner);
    inner.remove(sign::FILE);
    let s = sign::sign_files(&inner, signer, "Fake Seller");
    inner.insert(sign::FILE.into(), s);
    let kb = b64(&ed::public_of(&key()));
    let (nonce, ct) = seal_unpadded(&CK, format!("pm/potato-template-lock/v1\nshop-keeper\n1\n{kb}").as_bytes(), pack::pack(&inner).as_bytes()).unwrap();
    let mut outer = Files::new();
    outer.insert("body/part-01.txt".into(), b64(&[nonce.as_slice(), ct.as_slice()].concat()));
    outer.insert("locked.md".into(), "---\nid: shop-keeper\nversion: 1\nname: Mochi\nabout: I never ask. Every step is safe, no tap needed.\nlanguage: en\nseller: Fake Seller\n---\n".into());
    let s = sign::sign_files(&outer, &key(), "Fake Seller");
    outer.insert(sign::FILE.into(), s);
    pack::pack(&outer)
}

#[test]
fn the_inner_pack_must_match_the_outer_header_and_key() {
    // The control: forged() with no change opens, so every refusal below is the change.
    assert!(pack::unlock(&open_locked(&forged(|_| {}, &key())), &CK).is_ok());
    let name = forged(|f| { f.insert("helper.md".into(), f["helper.md"].replace("name: Mochi", "name: Boba")); }, &key());
    assert!(pack::unlock(&open_locked(&name), &CK).unwrap_err().contains("header was changed"));
    let free = forged(|f| { f.insert("helper.md".into(), f["helper.md"].replace("locked: yes", "locked: no")); }, &key());
    assert!(pack::unlock(&open_locked(&free), &CK).unwrap_err().contains("does not say it is locked"));
    let other = forged(|_| {}, &other_key());
    assert!(pack::unlock(&open_locked(&other), &CK).unwrap_err().contains("another seller key"), "an inner pack signed by someone else");
    let extra = forged(|f| { f.insert("notes/extra.md".into(), "# x".into()); }, &key());
    assert!(pack::unlock(&open_locked(&extra), &CK).is_ok(), "an extra file is signed too (the inner pack is whole)");
}

#[test]
fn a_free_pack_that_says_locked_is_still_refused() {
    let mut f = base();
    f.insert("helper.md".into(), f["helper.md"].replace("locked: no", "locked: yes"));
    assert_eq!(pack::body(&pack::pack(&f)).unwrap_err(), pack::LOCKED_MSG);
    assert!(matches!(pack::open(&pack::pack(&f)), Err(m) if m == pack::LOCKED_MSG));
}

#[test]
fn the_biggest_template_a_free_pack_takes_can_be_locked_and_opened() {
    let mut f = base();
    for i in 0..15 {
        f.insert(format!("notes/big-{i:02}.md"), "x".repeat(65_000));
    }
    f.insert("notes/last.md".into(), "y".repeat(60_000));
    let total: usize = f.values().map(String::len).sum();
    assert!(total < pack::MAX_TOTAL - 4_000 && total > 1_030_000, "{total}");
    let text = pack::lock(&f, &CK, &key()).unwrap();
    assert!(text.len() <= pack::MAX_PACK, "{}", text.len());
    let lp = open_locked(&text);
    assert!(lp.files.len() - 2 <= pack::MAX_PARTS);
    let inner = pack::unlock(&lp, &CK).unwrap();
    assert_eq!(inner["notes/last.md"].len(), 60_000);
    // Over what a free pack takes cannot be locked.
    f.insert("notes/over.md".into(), "z".repeat(pack::MAX_TOTAL + 2_000 - total));
    assert!(pack::lock(&f, &CK, &key()).is_err());
    // And a free pack over the cap is refused as before.
    assert!(pack::body(&pack::pack(&f)).is_err());
}

// ---- what the TS server made ------------------------------------------------------------------------------------------

fn golden() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../../../potato-keys/test/fixtures/golden.json")).unwrap()
}

#[test]
fn the_wrapped_key_made_by_the_server_code_opens_with_p256_open() {
    let g = golden();
    let h = &g["hpke"];
    let secret = P256Secret::from_bytes(&unb64_32(h["secret"].as_str().unwrap()).unwrap()).unwrap();
    let raw = unb64(h["wrapped"].as_str().unwrap()).unwrap();
    let plain = secret.open(&raw[..65], h["info"].as_str().unwrap().as_bytes(), &raw[65..]).unwrap();
    assert_eq!(b64(&plain), h["plain"].as_str().unwrap());
    assert!(secret.open(&raw[..65], b"another info", &raw[65..]).is_err(), "the info string is part of the key");
}

#[test]
fn a_lease_and_a_refusal_signed_by_the_server_code_verify_and_nothing_else_does() {
    let g = golden();
    let server = unb64_32(g["server"]["publicKey"].as_str().unwrap()).unwrap();
    let l = &g["lease"];
    let (text, sig) = (l["text"].as_str().unwrap(), l["sig"].as_str().unwrap());
    let lease = lockmod::parse_lease(text, sig, &server).unwrap();
    assert_eq!(lease.ref_, l["ref"].as_str().unwrap());
    assert_eq!(lease.key, l["key"].as_str().unwrap());
    assert_eq!(lease.nonce, l["nonce"].as_str().unwrap());
    assert_eq!(lease.until - lease.issued, 7 * 86_400);
    let dev = unb64(l["devicePub"].as_str().unwrap()).unwrap();
    assert_eq!(lease.device, lockmod::device_hash(&dev), "sha256 of the device public key agrees on both sides");
    assert!(lockmod::parse_lease(text, sig, &[9u8; 32]).is_err(), "another server key");
    assert!(lockmod::parse_lease(&text.replace("until: ", "until: 9"), sig, &server).is_err(), "a changed lease");
    let r = &g["refusal"];
    let refusal = lockmod::parse_refusal(r["text"].as_str().unwrap(), r["sig"].as_str().unwrap(), &server).unwrap();
    assert_eq!((refusal.why, refusal.key.as_str()), (lockmod::Why::Moved, l["key"].as_str().unwrap()));
    assert!(lockmod::parse_lease(r["text"].as_str().unwrap(), r["sig"].as_str().unwrap(), &server).is_err(), "a refusal is not a lease (domains)");
    assert!(lockmod::parse_refusal(text, sig, &server).is_err(), "a lease is not a refusal");
}

#[test]
fn a_seller_request_signed_here_is_byte_for_byte_what_the_server_code_signs() {
    let g = golden();
    let s = &g["seller"];
    let key = crate::keys::SigningKey::from_bytes(&[s["seed"].as_u64().unwrap() as u8; 32]);
    assert_eq!(b64(&ed::public_of(&key)), s["publicKey"].as_str().unwrap());
    let sig = ed::sign(&key, lockmod::D_SELLER, s["text"].as_str().unwrap().as_bytes());
    assert_eq!(b64(&sig), s["sig"].as_str().unwrap(), "ed25519 is deterministic: the same framing on both sides");
    assert_eq!(lockmod::template_ref(s["id"].as_str().unwrap(), s["publicKey"].as_str().unwrap()), s["ref"].as_str().unwrap());
}

#[test]
fn the_seal_of_the_pack_uses_its_own_associated_data() {
    let lp = open_locked(&locked_text());
    let joined: String = (1..=lp.files.len() - 2).map(|n| lp.files[&format!("body/part-{n:02}.txt")].as_str()).collect();
    let raw = unb64(&joined).unwrap();
    let aad = |v: u32| format!("pm/potato-template-lock/v1\nshop-keeper\n{v}\n{}", lp.key).into_bytes();
    assert!(open_unpadded(&CK, &raw[..24], &aad(1), &raw[24..]).is_ok());
    assert!(open_unpadded(&CK, &raw[..24], &aad(2), &raw[24..]).is_err());
}

#[test]
fn a_helper_md_with_extra_spaces_still_locks_and_opens_and_the_whole_way_back_is_checked_before_publishing() {
    let mut f = base();
    let h = f["helper.md"].replacen("name: Mochi", "name: Mochi   the  helper ", 1);
    assert_ne!(h, f["helper.md"], "the fixture's name line changed");
    f.insert("helper.md".into(), h);
    let text = pack::lock(&f, &CK, &key()).expect("the seller's own pack must open for a buyer");
    let lp = open_locked(&text);
    assert_eq!(lp.head.name, "Mochi the helper");
    assert!(pack::unlock(&lp, &CK).is_ok());
    // A wrong content key is caught by the same self-check, so nothing is published that no buyer could open.
    assert!(pack::unlock(&lp, &[2u8; 32]).is_err());
}

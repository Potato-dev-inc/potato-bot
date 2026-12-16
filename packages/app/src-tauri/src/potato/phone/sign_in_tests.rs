//! A sign-in card answered from the Android app, on the real engine with a fake computer. What it shows: the Java side's
//! message opens here (shared vector), the password reaches the page tool and nothing else, and a replay, another card,
//! another site, an old value, another key, a changed message, another phone, an unpaired phone and a phone that may not
//! answer cards all get nothing filled and leave the card open.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};

use super::sign_in::{info, Refused, SignIn, GOOD_FOR_MS, TRIES};
use super::testkit::{kit, Kit};
use crate::mobile_pairing::{Cap, Caps};
use crate::potato::cards::{self, Kind, State};
use crate::potato::sandbox::{FakeSandbox, Sandbox};
use crate::potato::service_card_tests::{rig, DM};
use crate::potato::service_tests::Rig;
use crate::secure_core::crypto::{b64, p256_seal, unb64, P256Secret};

const USER: &str = "me@example.com";
const PASSWORD: &str = "fake-pw-Zq81x";
const SITE: &str = "https://login.example.com";
const SIGNED_IN: &str = r#"{"ok":true,"submitted":true,"origin":"https://login.example.com","clearedFromPage":false,"loginBoxStillShown":false,"stillOnPage":false}"#;

fn vector() -> HashMap<&'static str, &'static str> {
    include_str!("../../../../../android/src/test/resources/phone-login-vector.txt").lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.trim_end_matches('\r').split_once('=')).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn vector_key() -> P256Secret {
    P256Secret::from_bytes(&unhex(vector()["pc_secret"]).try_into().unwrap()).unwrap()
}

fn frame(user: &str, password: &str) -> Vec<u8> {
    let mut f = Vec::new();
    for s in [user, password] {
        f.extend_from_slice(&(s.len() as u16).to_be_bytes());
        f.extend_from_slice(s.as_bytes());
    }
    f.resize(3072, 0);
    f
}

fn setup(name: &str) -> (Rig, Arc<FakeSandbox>, Kit, String) {
    let (rig, fake) = rig(name);
    Sandbox::start(&*fake).unwrap();
    let k = kit(name, Some(rig.svc.clone()));
    let (_, token) = k.pair();
    (rig, fake, k, token)
}

fn login_card(rig: &Rig, site: &str) -> String {
    let new = cards::New {
        kind: Kind::Question, action: format!("Nimbus wants to sign in to {site}"), why: String::new(), choices: crate::potato::login::choices(), conversation: DM.into(), command_hash: None,
        classes: vec![], keep_going: None, connector: None, login: Some(site.into()), mcp_add: None, vault: None, speaker: "Nimbus".into(), home: None,
    };
    cards::raise(&rig.root, "nimbus", new, 2_000).unwrap().card.id
}

fn post(k: &Kit, token: &str, card: &str, tail: &str, body: &Value) -> (u16, Value) {
    let r = k.authed(token, "POST", &format!("/api/bots/nimbus/cards/{card}/login{tail}"), &body.to_string());
    (r.status, r.body_json())
}

fn start(k: &Kit, token: &str, card: &str) -> Value {
    let (status, v) = post(k, token, card, "/start", &json!({}));
    assert_eq!(status, 200, "{v}");
    v
}

/// What the app sends, sealed for `card` and `site` with what `start` gave.
fn sealed(v: &Value, card: &str, site: &str) -> Value {
    let key = unb64(v["key"].as_str().unwrap()).unwrap();
    let print = b64(&<sha2::Sha256 as sha2::Digest>::digest(&key));
    let once = v["once"].as_str().unwrap();
    let (enc, ct) = p256_seal(&key, &info("nimbus", card, site, once, &print), &frame(USER, PASSWORD));
    json!({ "once": once, "enc": b64(&enc), "ct": b64(&ct) })
}

fn still_open(rig: &Rig, fake: &FakeSandbox, card: &str) {
    assert!(fake.login_stdin().is_empty(), "nothing went to the page");
    assert_eq!(cards::find(&rig.root, "nimbus", card).map(|c| c.state), Some(State::Open));
}

// ---- both sides agree -----------------------------------------------------------------------------------------------

#[test]
fn the_message_the_java_side_makes_opens_here_and_only_for_its_own_card_and_site() {
    let v = vector();
    let key = vector_key();
    assert_eq!(key.public(), unhex(v["pc_public"]));
    let signer = SignIn::with_key(vector_key());
    assert_eq!(signer.fingerprint().unwrap(), v["fingerprint"]);
    assert_eq!(signer.code().unwrap(), v["code"]);
    let bound = info(v["bot"], v["card"], v["site"], v["once"], v["fingerprint"]);
    let opened = key.open(&unhex(v["pk_once"]), &bound, &unb64(v["sealed"]).unwrap()).unwrap();
    assert_eq!(opened, frame(v["user"], v["password"]));
    for (n, other) in [
        info("other", v["card"], v["site"], v["once"], v["fingerprint"]),
        info(v["bot"], "other", v["site"], v["once"], v["fingerprint"]),
        info(v["bot"], v["card"], "https://evil.example.com", v["once"], v["fingerprint"]),
        info(v["bot"], v["card"], v["site"], "other", v["fingerprint"]),
        info(v["bot"], v["card"], v["site"], v["once"], "other"),
    ].iter().enumerate() {
        assert!(key.open(&unhex(v["pk_once"]), other, &unb64(v["sealed"]).unwrap()).is_err(), "part {n} is bound");
    }
}

#[test]
fn a_one_time_value_is_for_one_phone_one_card_one_use_and_one_minute() {
    let s = SignIn::with_key(vector_key());
    let public = vector_key().public();
    let print = s.fingerprint().unwrap();
    let seal = |once: &str| p256_seal(&public, &info("nimbus", "c1", SITE, once, &print), &frame(USER, PASSWORD));
    let open = |device: &str, card: &str, site: &str, once: &str, now: u64| {
        let (enc, ct) = seal(once);
        s.open(device, "nimbus", card, site, once, &enc, &ct, now)
    };
    let new = || s.start("phone-1", "nimbus", "c1", SITE, 1_000).unwrap().1;

    let once = new();
    assert_eq!(open("phone-2", "c1", SITE, &once, 1_001), Err(Refused::Expired), "another phone's value");
    assert_eq!(open("phone-1", "c1", SITE, &once, 1_000 + GOOD_FOR_MS - 1), Ok((USER.into(), PASSWORD.into())));
    assert_eq!(open("phone-1", "c1", SITE, &once, 1_001), Err(Refused::Expired), "used once");
    let once = new();
    assert_eq!(open("phone-1", "c1", SITE, &once, 1_000 + GOOD_FOR_MS), Err(Refused::Expired), "a minute is over");
    let once = new();
    assert_eq!(open("phone-1", "c2", SITE, &once, 1_001), Err(Refused::Expired), "another card");
    let once = new();
    assert_eq!(open("phone-1", "c1", "https://other.example.com", &once, 1_001), Err(Refused::Expired), "the card is for another site now");
    let old = new();
    let newer = new();
    assert_eq!(open("phone-1", "c1", SITE, &old, 1_001), Err(Refused::Expired), "a newer value replaced it");
    assert!(open("phone-1", "c1", SITE, &newer, 1_001).is_ok());
}

// ---- over the phone's routes ----------------------------------------------------------------------------------------

#[test]
fn a_sealed_sign_in_fills_the_page_once_and_the_password_is_nowhere_else() {
    let (rig, fake, k, token) = setup("phone-login-ok");
    let card = login_card(&rig, SITE);
    let v = start(&k, &token, &card);
    assert_eq!((v["site"].as_str(), v["key"].as_str().map(str::len)), (Some(SITE), Some(87)));
    let msg = sealed(&v, &card, SITE);
    assert!(!msg.to_string().contains(PASSWORD) && !msg.to_string().contains(USER));
    fake.queue_browser_replies(&[&json!({"ok": true, "origin": SITE}).to_string(), SIGNED_IN]);
    let (status, answer) = post(&k, &token, &card, "", &msg);
    assert_eq!((status, &answer), (200, &json!({"ok": true})));
    let stdin = fake.login_stdin();
    assert_eq!(stdin.len(), 1);
    let line: Value = serde_json::from_slice(&stdin[0]).unwrap();
    assert_eq!(line, json!({"origin": SITE, "username": USER, "password": PASSWORD}));
    assert_eq!(cards::find(&rig.root, "nimbus", &card).map(|c| c.state), Some(State::Answered));
    for root in [&rig.root, &k.dir] {
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    stack.push(e.path());
                } else {
                    let text = String::from_utf8_lossy(&std::fs::read(e.path()).unwrap_or_default()).into_owned();
                    assert!(!text.contains(PASSWORD), "{}", e.path().display());
                }
            }
        }
    }
    // The same message again: the card is gone, so nothing is even opened.
    let (status, again) = post(&k, &token, &card, "", &msg);
    assert_eq!((status, again["error"].as_str()), (404, Some("card_not_open")));
    assert_eq!(fake.login_stdin().len(), 1);
}

#[test]
fn a_refused_password_leaves_the_card_open_and_the_message_cannot_be_played_again() {
    let (rig, fake, k, token) = setup("phone-login-replay");
    let card = login_card(&rig, SITE);
    let msg = sealed(&start(&k, &token, &card), &card, SITE);
    fake.queue_browser_replies(&[&json!({"ok": true, "origin": SITE}).to_string(), r#"{"ok":false,"code":"LOGIN_NOT_ACCEPTED"}"#]);
    let (status, v) = post(&k, &token, &card, "", &msg);
    assert_eq!((status, v["error"].as_str()), (400, Some("login_not_accepted")), "{v}");
    assert_eq!(cards::find(&rig.root, "nimbus", &card).map(|c| c.state), Some(State::Open));
    let (status, v) = post(&k, &token, &card, "", &msg);
    assert_eq!((status, v["error"].as_str()), (409, Some("login_expired")), "{v}");
    assert_eq!(fake.login_stdin().len(), 1, "the replay filled nothing");
}

#[test]
fn the_wrong_page_in_front_gets_nothing() {
    let (rig, fake, k, token) = setup("phone-login-front");
    let card = login_card(&rig, SITE);
    let msg = sealed(&start(&k, &token, &card), &card, SITE);
    fake.queue_browser_replies(&[&json!({"ok": true, "origin": "https://evil.example.com"}).to_string()]);
    let (status, v) = post(&k, &token, &card, "", &msg);
    assert_eq!((status, v["error"].as_str()), (400, Some("login_wrong_site")), "{v}");
    still_open(&rig, &fake, &card);
}

#[test]
fn another_card_another_site_another_key_a_changed_and_a_readable_message_get_nothing() {
    let (rig, fake, k, token) = setup("phone-login-bad");
    let card = login_card(&rig, SITE);
    // sealed for another card, or for another site than the card's
    for (c, site) in [("c-other", SITE), (card.as_str(), "https://evil.example.com")] {
        let msg = sealed(&start(&k, &token, &card), c, site);
        let (status, v) = post(&k, &token, &card, "", &msg);
        assert_eq!((status, v["error"].as_str()), (400, Some("login_sealed")), "{v}");
    }
    // sealed to another PC's key (someone in between swapped it)
    let mut v = start(&k, &token, &card);
    v["key"] = json!(b64(&P256Secret::generate().public()));
    let (status, r) = post(&k, &token, &card, "", &sealed(&v, &card, SITE));
    assert_eq!((status, r["error"].as_str()), (400, Some("login_sealed")), "{r}");
    // one bit changed on the way
    let mut msg = sealed(&start(&k, &token, &card), &card, SITE);
    let mut ct = unb64(msg["ct"].as_str().unwrap()).unwrap();
    ct[10] ^= 1;
    msg["ct"] = json!(b64(&ct));
    let (status, r) = post(&k, &token, &card, "", &msg);
    assert_eq!((status, r["error"].as_str()), (400, Some("login_sealed")), "{r}");
    // not sealed at all
    let once = start(&k, &token, &card)["once"].clone();
    let (status, _) = post(&k, &token, &card, "", &json!({"once": once, "username": USER, "password": PASSWORD}));
    assert_eq!(status, 400);
    still_open(&rig, &fake, &card);
}

#[test]
fn only_a_paired_phone_that_may_answer_cards_and_only_a_few_times() {
    let (rig, fake, k, token) = setup("phone-login-who");
    let card = login_card(&rig, SITE);
    let (_, watcher) = k.pair_with(Caps::all().with(Cap::Answer, false));
    for tail in ["/start", ""] {
        let (status, v) = post(&k, &watcher, &card, tail, &json!({}));
        assert_eq!((status, v["error"].as_str()), (403, Some("not_allowed")), "{v}");
        let (status, v) = post(&k, "bm90LWEtdG9rZW4", &card, tail, &json!({}));
        assert_eq!((status, v["error"].as_str()), (401, Some("unpaired")), "{v}");
        let path = format!("/api/bots/nimbus/cards/{card}/login{tail}");
        assert_eq!(k.call("POST", &path, &[], "{}").status, 401);
    }
    for _ in 0..TRIES {
        assert_ne!(post(&k, &token, &card, "", &json!({})).0, 429);
    }
    let msg = sealed(&start(&k, &token, &card), &card, SITE);
    let (status, v) = post(&k, &token, &card, "", &msg);
    assert_eq!((status, v["error"].as_str()), (429, Some("rate_limited")), "{v}");
    still_open(&rig, &fake, &card);
    // a card that is not a sign-in has nothing to start
    crate::potato::service_card_tests::ask(&rig, "a-1");
    let other = cards::open_cards(&rig.root, "nimbus").into_iter().find(|c| c.login.is_none()).unwrap().id;
    assert_eq!(post(&k, &token, &other, "/start", &json!({})).0, 400);
}

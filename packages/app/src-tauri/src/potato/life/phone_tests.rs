//! The Life routes of the phone API on the real engine: list, one notebook, a change, undo, and every refusal.

use serde_json::{json, Value};

use super::{labs_lock, store};
use crate::mobile_pairing::{Cap, Caps};
use crate::potato::phone::testkit::{kit, Kit};
use crate::potato::service_tests::Rig;

fn setup(name: &str) -> (Rig, Kit, String) {
    let rig = Rig::ready(name);
    let k = kit(name, Some(rig.svc.clone()));
    let (_, token) = k.pair();
    (rig, k, token)
}

fn get(k: &Kit, t: &str, path: &str) -> (u16, Value) {
    let r = k.authed(t, "GET", path, "");
    (r.status, r.body_json())
}

fn post(k: &Kit, t: &str, path: &str, body: &str) -> (u16, Value) {
    let r = k.authed(t, "POST", path, body);
    (r.status, r.body_json())
}

const ADD: &str = r#"{"op":"add","section":"todos","fields":{"text":"Hand in the essay","due":"2026-12-20"}}"#;

#[test]
fn off_in_labs_the_routes_are_not_there() {
    let _labs = labs_lock(false);
    let (rig, k, t) = setup("life-phone-off");
    let nb = store::create(&rig.root, "nimbus", "School", 1).unwrap();
    assert_eq!(get(&k, &t, "/api/bots/nimbus/life").0, 404);
    assert_eq!(get(&k, &t, &format!("/api/bots/nimbus/life/{}", nb.id)).0, 404);
    assert_eq!(post(&k, &t, &format!("/api/bots/nimbus/life/{}/ops", nb.id), ADD).0, 404);
    assert_eq!(store::get(&rig.root, "nimbus", &nb.id).unwrap().todos.len(), 0);
}

#[test]
fn list_open_change_and_undo() {
    let _labs = labs_lock(true);
    let (rig, k, t) = setup("life-phone-flow");
    assert_eq!(get(&k, &t, "/api/bots/nimbus/life"), (200, json!({"notebooks": []})));
    let nb = store::create(&rig.root, "nimbus", "School", 1).unwrap();
    let (status, v) = get(&k, &t, "/api/bots/nimbus/life");
    assert_eq!((status, v["notebooks"][0]["title"].as_str(), v["notebooks"][0]["openTodos"].as_u64()), (200, Some("School"), Some(0)));
    let base = format!("/api/bots/nimbus/life/{}", nb.id);
    let rev = k.ctx.changes.rev();
    let (status, v) = post(&k, &t, &format!("{base}/ops"), ADD);
    assert_eq!(status, 200, "{v}");
    let todo = &v["notebook"]["todos"][0];
    assert!(todo["source"].as_str().unwrap().starts_with("phone 2026-11-"), "{todo}");
    assert!(k.ctx.changes.rev() > rev, "a write tells the other screens");
    assert_eq!(get(&k, &t, &base).1["notebook"]["todos"][0]["text"], "Hand in the essay");
    let (status, v) = post(&k, &t, &format!("{base}/undo"), "");
    assert_eq!((status, v["notebook"]["todos"].as_array().unwrap().len()), (200, 0));
    let (status, v) = post(&k, &t, &format!("{base}/undo"), "");
    assert_eq!((status, v["error"].as_str()), (409, Some("nothing_to_undo")));
}

#[test]
fn unknown_and_odd_things_are_refused_plainly() {
    let _labs = labs_lock(true);
    let (rig, k, t) = setup("life-phone-refuse");
    let nb = store::create(&rig.root, "nimbus", "School", 1).unwrap();
    let base = format!("/api/bots/nimbus/life/{}", nb.id);
    // not found: a bot, a notebook, an id that is not an id at all
    for path in ["/api/bots/ghost/life", "/api/bots/ghost/life/lf-00000000", "/api/bots/nimbus/life/lf-00000000", "/api/bots/nimbus/life/..%2F..%2Fx", "/api/bots/nimbus/life/LF-ABC"] {
        let (status, v) = get(&k, &t, path);
        assert_eq!((status, v["error"].as_str()), (404, Some("not_found")), "{path}");
    }
    assert_eq!(post(&k, &t, "/api/bots/ghost/life/lf-00000000/ops", ADD).0, 404);
    assert_eq!(post(&k, &t, "/api/bots/nimbus/life/lf-00000000/ops", ADD).0, 404);
    // bad request: not JSON, an op nobody knows, a date that is not a day, nothing to write
    for body in ["nope", r#"{"op":"explode"}"#, r#"{"op":"add","section":"todos","fields":{"text":"x","due":"2026-02-30"}}"#, r#"{"op":"add","section":"todos","fields":{"text":"  "}}"#, r#"{"op":"add","section":"todos","fields":{"text":"x","source":"PC 2020-01-01"}}"#] {
        let (status, v) = post(&k, &t, &format!("{base}/ops"), body);
        assert_eq!((status, v["error"].as_str()), (400, Some("bad_request")), "{body}: {v}");
    }
    assert_eq!(store::get(&rig.root, "nimbus", &nb.id).unwrap().todos.len(), 0);
    // exists: a title another notebook has
    store::create(&rig.root, "nimbus", "Home", 1).unwrap();
    let (status, v) = post(&k, &t, &format!("{base}/ops"), r#"{"op":"set_title","fields":{"text":"home"}}"#);
    assert_eq!((status, v["error"].as_str()), (409, Some("exists")));
    // archived: only restore works
    assert_eq!(post(&k, &t, &format!("{base}/ops"), r#"{"op":"archive"}"#).0, 200);
    let (status, v) = post(&k, &t, &format!("{base}/ops"), ADD);
    assert_eq!((status, v["error"].as_str()), (409, Some("archived")));
    assert_eq!(post(&k, &t, &format!("{base}/ops"), r#"{"op":"restore"}"#).0, 200);
    // other routes under life stay closed
    assert_eq!(k.authed(&t, "DELETE", &base, "").status, 404);
}

#[test]
fn a_damaged_notebook_is_422_and_a_listing_skips_it() {
    let _labs = labs_lock(true);
    let (rig, k, t) = setup("life-phone-damaged");
    let good = store::create(&rig.root, "nimbus", "School", 1).unwrap();
    let dir = rig.root.join("brain").join("nimbus").join("vault").join("nodes").join("life");
    std::fs::write(dir.join("lf-deadbeef.md"), [0xffu8, 0xfe, 0x00, 0x80]).unwrap();
    let (status, v) = get(&k, &t, "/api/bots/nimbus/life");
    assert_eq!((status, v["notebooks"].as_array().unwrap().len(), v["notebooks"][0]["id"].as_str()), (200, 1, Some(good.id.as_str())));
    let (status, v) = get(&k, &t, "/api/bots/nimbus/life/lf-deadbeef");
    assert_eq!((status, v["error"].as_str()), (422, Some("damaged")));
    assert_eq!(post(&k, &t, "/api/bots/nimbus/life/lf-deadbeef/ops", ADD).0, 422);
    assert_eq!(std::fs::read(dir.join("lf-deadbeef.md")).unwrap(), vec![0xffu8, 0xfe, 0x00, 0x80]);
}

#[test]
fn a_phone_that_may_only_watch_cannot_change_a_notebook() {
    let _labs = labs_lock(true);
    let (rig, k, _) = setup("life-phone-caps");
    let nb = store::create(&rig.root, "nimbus", "School", 1).unwrap();
    let (_, watcher) = k.pair_with(Caps::none().with(Cap::Watch, true));
    assert_eq!(get(&k, &watcher, "/api/bots/nimbus/life").0, 200);
    assert_eq!(post(&k, &watcher, &format!("/api/bots/nimbus/life/{}/ops", nb.id), ADD).0, 403);
    assert_eq!(store::get(&rig.root, "nimbus", &nb.id).unwrap().todos.len(), 0);
}

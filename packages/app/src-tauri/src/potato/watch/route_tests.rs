//! The wake-up routes of the phone (`GET/POST /watches`, `POST/DELETE /watches/:id`, `POST /events`) on the real phone
//! server and the engine's fake rig: the happy paths, the limits, and what each ability may do. Fake apps and text only.

use std::sync::atomic::Ordering;

use parking_lot::Mutex;
use serde_json::{json, Value};

use crate::mobile_pairing::{Cap, Caps};
use crate::potato::labs;
use crate::potato::phone::testkit::{kit, Kit};
use crate::potato::service_tests::Rig;

/// The Labs switch is one flag for the whole process: tests of this file take turns.
static SWITCH: Mutex<()> = Mutex::new(());

const PKG: &str = "com.example.school";

struct T {
    _rig: Rig,
    k: Kit,
    token: String,
    _turn: parking_lot::MutexGuard<'static, ()>,
}

fn setup(name: &str) -> T {
    let turn = SWITCH.lock();
    labs::set_watch_for_test(true);
    let rig = Rig::new(name);
    let k = kit(name, Some(rig.svc.clone()));
    let (_, token) = k.pair();
    T { _rig: rig, k, token, _turn: turn }
}

impl T {
    fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let r = self.k.authed(&self.token, method, path, &if body.is_null() { String::new() } else { body.to_string() });
        (r.status, r.body_json())
    }
    fn watch(&self) -> Value {
        let (s, v) = self.call("POST", "/api/watches", json!({ "bot": "nimbus", "appName": "School", "job": "Tell me about homework", "package": PKG }));
        assert_eq!(s, 200, "{v}");
        v
    }
    fn events(&self, list: Value) -> (u16, Value) {
        self.call("POST", "/api/events", json!({ "events": list }))
    }
    fn root(&self) -> &std::path::Path {
        &self._rig.root
    }
}

impl Drop for T {
    fn drop(&mut self) {
        labs::set_watch_for_test(false);
    }
}

fn event(id: &str, text: &str) -> Value {
    json!({ "id": id, "package": PKG, "appName": "School", "title": "Class", "text": text, "postedAt": now(), "hidden": false, "catchUp": false })
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn waiting(t: &T) -> usize {
    std::fs::read_to_string(super::store::path(t.root())).ok().and_then(|s| serde_json::from_str::<super::store::File>(&s).ok()).map(|f| f.groups.len()).unwrap_or(0)
}

#[test]
fn a_watch_is_made_listed_changed_and_removed() {
    let t = setup("route-crud");
    let w = t.watch();
    let id = w["id"].as_str().unwrap().to_string();
    assert_eq!((w["maxPerDay"].clone(), w["enabled"].clone(), w["wokeToday"].clone()), (json!(20), json!(true), json!(0)));
    let (s, v) = t.call("GET", "/api/watches", Value::Null);
    assert_eq!((s, v["watches"].as_array().unwrap().len(), v["packages"].clone()), (200, 1, json!([PKG])));
    let (s, v) = t.call("POST", &format!("/api/watches/{id}"), json!({ "enabled": false, "keywords": ["quiz"] }));
    assert_eq!((s, v["enabled"].clone(), v["keywords"].clone(), v["job"].clone()), (200, json!(false), json!(["quiz"]), json!("Tell me about homework")));
    assert_eq!(t.call("GET", "/api/watches", Value::Null).1["packages"], json!([]));
    assert_eq!(t.call("DELETE", &format!("/api/watches/{id}"), Value::Null), (200, json!({ "ok": true })));
    assert_eq!(t.call("DELETE", &format!("/api/watches/{id}"), Value::Null).0, 404);
    assert_eq!(t.call("POST", &format!("/api/watches/{id}"), json!({ "job": "x" })).0, 404);
}

#[test]
fn a_bad_watch_is_a_400_with_a_plain_sentence() {
    let t = setup("route-bad");
    let (s, v) = t.call("POST", "/api/watches", json!({ "bot": "nimbus", "appName": "A", "job": "j", "package": "xyz.v7ren.potatobot" }));
    assert_eq!((s, v["error"].clone()), (400, json!("potato_watch_invalid")));
    assert!(v["message"].as_str().unwrap().contains("Potato"));
    assert_eq!(t.call("POST", "/api/watches", json!({ "bot": "ghost", "appName": "A", "job": "j" })).0, 400);
    let r = t.k.authed(&t.token, "POST", "/api/watches", "{ not json");
    assert_eq!(r.status, 400);
}

#[test]
fn a_change_bumps_the_change_feed() {
    let t = setup("route-bump");
    let rev = |t: &T| t.call("GET", "/api/changes?since=0&wait_ms=0", Value::Null).1["rev"].as_u64().unwrap();
    let before = rev(&t);
    t.watch();
    assert!(rev(&t) > before);
}

#[test]
fn events_form_one_group_and_a_replay_adds_nothing() {
    let t = setup("route-events");
    t.watch();
    let list: Vec<Value> = (0..20).map(|i| event(&format!("e{i}"), &format!("message {i}"))).collect();
    let (s, v) = t.events(json!(list.clone()));
    assert_eq!((s, v["accepted"].as_array().unwrap().len()), (200, 20));
    assert_eq!(waiting(&t), 1);
    t.events(json!(list));
    assert_eq!(waiting(&t), 1);
}

#[test]
fn more_than_twenty_events_or_a_wrong_body_is_a_400() {
    let t = setup("route-many");
    t.watch();
    let list: Vec<Value> = (0..21).map(|i| event(&format!("e{i}"), "x")).collect();
    assert_eq!(t.events(json!(list)).0, 400);
    assert_eq!(waiting(&t), 0);
    assert_eq!(t.call("POST", "/api/events", json!({ "nope": 1 })).0, 400);
    assert_eq!(t.call("POST", "/api/events", json!([1, 2])).0, 400);
}

#[test]
fn one_event_of_the_wrong_shape_is_skipped_and_its_id_accepted() {
    let t = setup("route-shape");
    t.watch();
    let (s, v) = t.events(json!([{ "id": "broken", "package": 5 }, { "package": "no id" }, 7, event("fine", "hello")]));
    assert_eq!(s, 200);
    let mut got: Vec<String> = v["accepted"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
    got.sort();
    assert_eq!(got, vec!["broken", "fine"]);
    assert_eq!(waiting(&t), 1);
}

#[test]
fn paused_bots_store_nothing_and_accept_nothing() {
    let t = setup("route-paused");
    t.watch();
    t.k.env.held.store(true, Ordering::SeqCst);
    assert_eq!(t.events(json!([event("1", "hi")])), (200, json!({ "accepted": [] })));
    assert_eq!(waiting(&t), 0);
    t.k.env.held.store(false, Ordering::SeqCst);
    assert_eq!(t.events(json!([event("1", "hi")])).1["accepted"], json!(["1"]));
}

#[test]
fn with_the_service_off_events_are_not_accepted_and_other_routes_are_not_ready() {
    let _turn = SWITCH.lock();
    labs::set_watch_for_test(true);
    let k = kit("route-noservice", None);
    let (_, token) = k.pair();
    let r = k.authed(&token, "POST", "/api/events", &json!({ "events": [event("1", "hi")] }).to_string());
    assert_eq!((r.status, r.body_json()), (200, json!({ "accepted": [] })));
    assert_eq!(k.authed(&token, "GET", "/api/watches", "").status, 503);
    labs::set_watch_for_test(false);
}

#[test]
fn with_labs_off_every_route_is_a_404() {
    let t = setup("route-off");
    t.watch();
    labs::set_watch_for_test(false);
    assert_eq!(t.call("GET", "/api/watches", Value::Null).0, 404);
    assert_eq!(t.call("POST", "/api/watches", json!({})).0, 404);
    assert_eq!(t.call("DELETE", "/api/watches/x", Value::Null).0, 404);
    assert_eq!(t.events(json!([event("1", "hi")])).0, 404);
    assert_eq!(waiting(&t), 0);
}

#[test]
fn abilities_decide_who_may_read_send_events_and_change() {
    let t = setup("route-caps");
    let id = t.watch()["id"].as_str().unwrap().to_string();
    let with = |caps: Caps| t.k.pair_with(caps).1;
    let call = |token: &str, m: &str, p: &str, b: Value| t.k.authed(token, m, p, &b.to_string()).status;
    let watch_only = with(Caps::none().with(Cap::Watch, true));
    let type_only = with(Caps::none().with(Cap::Type, true));
    let control_only = with(Caps::none().with(Cap::Control, true));
    let none = with(Caps::none());
    let ev = json!({ "events": [event("1", "hi")] });
    // Reading needs `watch`.
    assert_eq!(call(&watch_only, "GET", "/api/watches", Value::Null), 200);
    for token in [&type_only, &control_only, &none] {
        assert_eq!(call(token, "GET", "/api/watches", Value::Null), 403);
    }
    // Events need `type`.
    assert_eq!(call(&type_only, "POST", "/api/events", ev.clone()), 200);
    for token in [&watch_only, &control_only, &none] {
        assert_eq!(call(token, "POST", "/api/events", ev.clone()), 403);
    }
    // Making, changing and removing need `control`.
    let body = json!({ "job": "x" });
    assert_eq!(call(&control_only, "POST", &format!("/api/watches/{id}"), body.clone()), 200);
    for token in [&watch_only, &type_only, &none] {
        assert_eq!(call(token, "POST", &format!("/api/watches/{id}"), body.clone()), 403);
        assert_eq!(call(token, "POST", "/api/watches", body.clone()), 403);
        assert_eq!(call(token, "DELETE", &format!("/api/watches/{id}"), Value::Null), 403);
    }
    assert_eq!(call(&control_only, "DELETE", &format!("/api/watches/{id}"), Value::Null), 200);
}

#[test]
fn an_unpaired_caller_gets_nothing() {
    let t = setup("route-unpaired");
    assert_eq!(t.k.authed("not-a-token", "GET", "/api/watches", "").status, 401);
    assert_eq!(t.k.authed("not-a-token", "POST", "/api/events", "{}").status, 401);
    assert_eq!(t.k.call("GET", "/api/watches", &[], "").status, 401);
}

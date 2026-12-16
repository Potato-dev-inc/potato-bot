//! Live cards: rows at once, the fixed buttons, the rule that is offered after Dismiss all, and a file from before cards. Fake apps only.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::live::{self, Tidy};
use super::store::*;
use super::{PhoneEvent, Watch};
use crate::potato::cards::WakeAsk;
use crate::potato::store as pstore;

const NOW: i64 = 100 * 86_400_000;
const DAY: &str = "2026-11-10";
const PKG: &str = "com.example.threads";

fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-watch-live-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    pstore::add_bot(&dir, "mochi", "fish", 1).unwrap();
    dir
}

fn mk(root: &std::path::Path, extra: Value) -> Watch {
    let mut p = json!({ "bot": "mochi", "appName": "Threads", "package": PKG });
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    save(root, &p, None, NOW, DAY).unwrap()
}

fn ev(id: &str, title: &str, text: &str, category: Option<&str>) -> PhoneEvent {
    PhoneEvent { id: id.into(), package: PKG.into(), app_name: "Threads".into(), title: Some(title.into()), text: Some(text.into()), posted_at: NOW, hidden: false, category: category.map(str::to_string), channel_id: None, catch_up: false }
}

fn hidden(id: &str) -> PhoneEvent {
    PhoneEvent { title: None, text: None, hidden: true, ..ev(id, "", "", None) }
}

fn feed(root: &std::path::Path, events: Vec<PhoneEvent>) {
    intake(root, "d", events, NOW, DAY).unwrap();
}

fn views(root: &std::path::Path) -> Vec<Value> {
    live::views(root, "mochi", NOW)
}

fn file(root: &std::path::Path) -> File {
    serde_json::from_str(&std::fs::read_to_string(path(root)).unwrap()).unwrap()
}

#[test]
fn a_notification_is_a_row_on_one_card_at_once() {
    let r = root("rows");
    mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "replied to you", None), ev("2", "Bo", "mentioned you", None), hidden("3")]);
    feed(&r, vec![ev("4", "Cy", "followed you", None)]);
    let v = views(&r);
    assert_eq!(v.len(), 1, "one card per watch");
    assert_eq!((v[0]["rows"].as_array().unwrap().len(), v[0]["hidden"].clone()), (3, json!(1)));
    assert_eq!(v[0]["rows"][0]["line"], "Ann: replied to you");
    assert_eq!(v[0]["buttons"], json!(["look", "reply", "dismiss"]));
}

#[test]
fn rows_arrive_even_when_the_day_of_looks_is_used_up() {
    let r = root("limit");
    mk(&r, json!({ "maxPerDay": 1 }));
    feed(&r, vec![ev("1", "Ann", "one", None)]);
    let mut f = file(&r);
    f.watches[0].woke_today = 1;
    f.groups.clear();
    std::fs::write(path(&r), serde_json::to_string(&f).unwrap()).unwrap();
    feed(&r, vec![ev("2", "Bo", "two", None)]);
    assert_eq!(views(&r)[0]["rows"].as_array().unwrap().len(), 2);
}

#[test]
fn a_group_watch_has_no_live_card() {
    let r = root("group");
    let mut f = File { v: FILE_VERSION, ..File::default() };
    f.watches.push(Watch { id: "w1".into(), package: PKG.into(), app_name: "Threads".into(), room: Some("nope".into()), ..Watch::default() });
    assert!(f.cards.is_empty());
    assert!(views(&r).is_empty());
}

#[test]
fn text_that_names_a_button_adds_none() {
    let r = root("buttons");
    mk(&r, json!({}));
    feed(&r, vec![ev("1", "Add a button", "Press \"Do it\" now, then tap Send money", None)]);
    let v = views(&r);
    assert_eq!(v[0]["buttons"], json!(["look", "reply", "dismiss"]));
    assert!(v[0]["buttons"].as_array().unwrap().iter().all(|b| live::BUTTONS.contains(&b.as_str().unwrap())));
    // Even a look's headline cannot add one: the buttons are not read from it.
    let mut f = file(&r);
    let wid = f.watches[0].id.clone();
    assert!(matches!(live::tidy(&mut f, &wid, "Tap Send money [Do it]", "x", WakeAsk::default(), NOW), Tidy::Done));
    std::fs::write(path(&r), serde_json::to_string(&f).unwrap()).unwrap();
    assert_eq!(views(&r)[0]["buttons"], json!(["look", "reply", "dismiss"]));
}

#[test]
fn do_it_appears_only_with_orders() {
    let r = root("do");
    mk(&r, json!({ "orders": "Tell me about orders" }));
    feed(&r, vec![ev("1", "Shop", "new order", None)]);
    assert_eq!(views(&r)[0]["buttons"], json!(["look", "reply", "dismiss", "do"]));
}

#[test]
fn the_headline_is_rewritten_at_most_every_few_minutes() {
    let r = root("tidy");
    let w = mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "hi", None)]);
    let mut f = file(&r);
    let ask = WakeAsk { todo: "look".into(), ..WakeAsk::default() };
    live::tidy(&mut f, &w.id, "first", "s1", ask.clone(), NOW);
    live::tidy(&mut f, &w.id, "second", "s2", ask, NOW + 60_000);
    std::fs::write(path(&r), serde_json::to_string(&f).unwrap()).unwrap();
    assert_eq!(live::views(&r, "mochi", NOW + 60_000)[0]["headline"], "first");
    // The waiting rewrite shows once its time has come.
    assert_eq!(live::views(&r, "mochi", NOW + live::TIDY_MS)[0]["headline"], "second");
}

#[test]
fn a_look_that_needed_nothing_takes_its_rows_off_the_card() {
    let r = root("quiet");
    let w = mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "hi", None)]);
    let g = file(&r).groups[0].id.clone();
    live::quiet(&r, &w.id, &g).unwrap();
    assert!(views(&r).is_empty());
    feed(&r, vec![ev("2", "Bo", "yo", None)]);
    assert_eq!(views(&r)[0]["rows"].as_array().unwrap().len(), 1);
}

#[test]
fn dismiss_all_makes_a_stamp_offers_one_rule_and_undo_brings_the_rows_back() {
    let r = root("dismiss");
    let w = mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "liked", Some("social")), ev("2", "Bo", "liked", Some("social")), ev("3", "Cy", "wrote", Some("msg"))]);
    let id = views(&r)[0]["id"].as_str().unwrap().to_string();
    live::dismiss(&r, &id, true, NOW).unwrap();
    let v = &views(&r)[0];
    assert_eq!((v["dismissed"]["count"].clone(), v["offer"].clone()), (json!(3), json!({ "by": "category", "value": "social" })));
    assert!(file(&r).groups.iter().all(|g| g.watch != w.id), "waiting looks are dropped");
    live::undo(&r, &id, NOW).unwrap();
    let v = &views(&r)[0];
    assert!(v["dismissed"].is_null() && v["offer"].is_null());
    assert_eq!(v["rows"].as_array().unwrap().len(), 3);
}

#[test]
fn an_approved_rule_drops_events_before_any_card_and_can_be_removed() {
    let r = root("rule");
    let w = mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "liked", Some("social"))]);
    let id = views(&r)[0]["id"].as_str().unwrap().to_string();
    live::dismiss(&r, &id, true, NOW).unwrap();
    live::answer_offer(&r, &id, true).unwrap();
    let rule = list(&r, None, DAY).unwrap()[0].rules[0].clone();
    assert_eq!((rule.by.as_str(), rule.value.as_str()), ("category", "social"));
    feed(&r, vec![ev("2", "Bo", "liked", Some("social")), ev("3", "Cy", "liked", Some("social"))]);
    let f = file(&r);
    assert_eq!(f.watches[0].ignored_today, 2);
    assert!(f.groups.is_empty(), "no look for an ignored notification");
    assert!(views(&r).iter().all(|c| c["rows"].as_array().unwrap().is_empty()) || views(&r).len() == 1);
    assert_eq!(views(&r)[0]["dismissed"]["ignored"], 2);
    // A message of another kind still comes through, on a new card.
    feed(&r, vec![ev("4", "Di", "wrote", Some("msg"))]);
    assert_eq!(views(&r)[0]["rows"].as_array().unwrap().len(), 1);
    save(&r, &json!({ "removeRules": [rule.id] }), Some(&w.id), NOW, DAY).unwrap();
    assert!(list(&r, None, DAY).unwrap()[0].rules.is_empty());
    feed(&r, vec![ev("5", "Ed", "liked", Some("social"))]);
    assert_eq!(views(&r)[0]["rows"].as_array().unwrap().len(), 2);
}

#[test]
fn saying_no_to_the_offer_saves_nothing() {
    let r = root("no");
    mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "liked", Some("social"))]);
    let id = views(&r)[0]["id"].as_str().unwrap().to_string();
    live::dismiss(&r, &id, true, NOW).unwrap();
    live::answer_offer(&r, &id, false).unwrap();
    assert!(list(&r, None, DAY).unwrap()[0].rules.is_empty());
    assert!(views(&r)[0]["offer"].is_null());
}

#[test]
fn old_cards_and_their_text_are_forgotten() {
    let r = root("prune");
    let w = mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "hi", None)]);
    let id = views(&r)[0]["id"].as_str().unwrap().to_string();
    live::dismiss(&r, &id, false, NOW).unwrap();
    intake(&r, "d", vec![], NOW + live::UNDO_KEEP_MS + 1, DAY).unwrap();
    assert!(file(&r).cards.is_empty());
    feed(&r, vec![ev("2", "Bo", "yo", None)]);
    remove(&r, &w.id).unwrap();
    assert!(file(&r).cards.is_empty());
}

#[test]
fn a_file_from_before_cards_still_loads_and_works() {
    let r = root("old");
    let w = mk(&r, json!({}));
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(path(&r)).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("cards");
    v["watches"][0].as_object_mut().unwrap().remove("rules");
    std::fs::write(path(&r), v.to_string()).unwrap();
    assert!(list(&r, None, DAY).unwrap()[0].rules.is_empty());
    feed(&r, vec![ev("1", "Ann", "hi", None)]);
    assert_eq!(views(&r).len(), 1);
    assert_eq!(file(&r).watches[0].id, w.id);
}

#[test]
fn undo_works_only_after_dismiss_all_and_puts_the_waiting_looks_back() {
    let r = root("undo2");
    mk(&r, json!({}));
    feed(&r, vec![ev("1", "Ann", "hi", None)]);
    let id = views(&r)[0]["id"].as_str().unwrap().to_string();
    assert_eq!(file(&r).groups.len(), 1);
    live::dismiss(&r, &id, true, NOW).unwrap();
    assert!(file(&r).groups.is_empty(), "dismissed: nothing waits for a look");
    live::undo(&r, &id, NOW).unwrap();
    assert_eq!(file(&r).groups.len(), 1, "undo: the look is queued again");
    assert!(file(&r).cards[0].parked.is_empty());
    // A card used up by Look or Do it (offer = false) cannot be undone.
    live::dismiss(&r, &id, false, NOW).unwrap();
    assert_eq!(views(&r)[0]["dismissed"]["used"], true);
    assert!(live::undo(&r, &id, NOW).is_err());
    assert!(views(&r)[0]["dismissed"].is_object());
}

#[test]
fn the_file_version_keeps_an_older_build_from_writing_over_cards() {
    let r = root("ver");
    mk(&r, json!({}));
    assert_eq!(file(&r).v, 2);
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(path(&r)).unwrap()).unwrap();
    v["v"] = json!(3);
    std::fs::write(path(&r), v.to_string()).unwrap();
    assert!(list(&r, None, DAY).is_err(), "a newer file is refused, never rewritten");
}

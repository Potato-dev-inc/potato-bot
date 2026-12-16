//! Templates in the engine: open, the AI "fit it to me" turn (its tool, its refusals, who it can write), changes, install and export.
//! The turn is the workflow step turn with its own record; the model's answer is `workflow_step` with the files in `fills`.
//! Fake data only; nothing is fetched.
use serde_json::{json, Value};

use super::labs;
use super::store;
use super::service_card_tests::{rig, tool};
use super::service_tests::Rig;
use super::template::pack;
use super::template::test_data::*;
use super::workflow::files;
use super::workflow::live::Env as _;

fn on() {
    labs::set_workflows_for_test(true);
    labs::set_templates_for_test(true);
}

fn off() {
    labs::set_workflows_for_test(false);
    labs::set_templates_for_test(false);
}

fn open(rig: &Rig) -> (u32, String) {
    let v = rig.svc.template_open_text(&pack::pack(&signed()), None).unwrap();
    (v["incoming"].as_u64().unwrap() as u32, v["hash"].as_str().unwrap().to_string())
}

/// Starts the adapt turn and returns (its chat, run, token, send id).
fn adapt(rig: &Rig, n: u32) -> (String, String, String, String) {
    rig.svc.template_adapt(n, "nimbus", "I sell on Ruten, not Shopee").unwrap();
    let (items, _) = rig.inbox(0);
    let send = items.iter().rev().find(|i| i["type"] == "send" && i["capabilities"]["workflow"] == true).expect("an adapt turn");
    assert_eq!(send["from"]["id"], "routine");
    let ctx = send["context"].as_str().unwrap().to_string();
    let field = |k: &str| ctx.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").trim().to_string();
    assert!(send["text"].as_str().unwrap().contains("I sell on Ruten"), "the person's wish is in the app's words");
    assert!(ctx.contains("<template_data>") && ctx.contains("file: helper.md") && !ctx.contains("file: notes/"), "files fenced as data");
    (send["conversationId"].as_str().unwrap().to_string(), field("run:"), field("token:"), send["id"].as_str().unwrap().to_string())
}

#[test]
fn the_adapt_turn_writes_only_staging_and_the_app_lists_what_changed() {
    on();
    let (rig, _fake) = rig("tpl_adapt");
    let (n, hash) = open(&rig);
    let (chat, run, token, id) = adapt(&rig, n);
    assert!(chat.starts_with("app:wake:nimbus:") && run == format!("adapt-{n}"));
    // One step slot: a second adapt (or a step) waits.
    assert!(rig.svc.template_adapt(n, "nimbus", "again").is_err());
    let wf = "workflows/new-order/workflow.md";
    let new_wf = signed()[wf].replace("sites: seller.shopee.tw", "sites: seller.shopee.tw, seller.ruten.com.tw");
    // Wrong token, a file that is not in the template, a file that does not parse: refused, nothing written.
    let w = tool(&rig, &chat, "a1", "workflow_step", json!({"run": run, "token": "nope", "answer": "done", "fills": {wf: new_wf}}));
    assert!(w.to_string().contains("not the run"), "{w}");
    let extra = tool(&rig, &chat, "a2", "workflow_step", json!({"run": run, "token": token, "answer": "done", "fills": {"notes/new.md": "# New", "SIGNED.md": "x"}}));
    assert!(extra.to_string().contains("no such file"), "{extra}");
    let raised = tool(&rig, &chat, "a5", "workflow_step", json!({"run": run, "token": token, "answer": "done", "fills": {wf: signed()[wf].replace("20 runs a day", "30 runs a day")}}));
    assert!(raised.to_string().contains("lowered, not raised"), "a raised limit is refused by the app: {raised}");
    let (_, adapted) = (0, super::template::staging::read_files(&super::template::staging::incoming_dir(&rig.root, n).join("adapted")).unwrap());
    assert_eq!(adapted.get(wf), Some(&signed()[wf]), "nothing was written by the refused answers; keys {:?}", adapted.keys().collect::<Vec<_>>());
    // A good answer lands in staging only; the app lists the change itself.
    let ok = tool(&rig, &chat, "a6", "workflow_step", json!({"run": run, "token": token, "answer": "done", "fills": {wf: new_wf}}));
    assert!(ok.to_string().contains("noted"), "{ok}");
    let c = rig.svc.template_changes(n).unwrap();
    assert_eq!(c["status"], "done");
    let list = c["changes"].as_array().unwrap();
    assert!(list.iter().any(|x| x["what"].as_str().unwrap().contains("new site seller.ruten.com.tw") && x["needs_yes"] == true), "{list:?}");
    assert_ne!(c["hash"], hash, "the person now sees the adapted files, with their own hash");
    assert_eq!(c["originalHash"], json!(hash));
    assert!(files::list(&rig.root, "nimbus").is_empty(), "nothing was installed or written to the helper");
    // The reply frees the slot.
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":chat,"inReplyTo":id,"segments":["ok"]})]);
    assert!(rig.svc.turn_free("nimbus", true));
    // Keep original drops the adapted files.
    rig.svc.template_keep_original(n).unwrap();
    assert!(rig.svc.template_changes(n).unwrap()["changes"].as_array().unwrap().is_empty());
    off();
}

#[test]
fn a_turn_that_ends_without_an_answer_says_so_and_three_bad_answers_stop_it() {
    on();
    let (rig, _fake) = rig("tpl_adapt_end");
    let (n, _) = open(&rig);
    let (chat, run, token, id) = adapt(&rig, n);
    let bad = |c: &str| tool(&rig, &chat, c, "workflow_step", json!({"run": run, "token": token, "answer": "done", "fills": {"helper.md": "nope"}}));
    assert!(bad("b1").to_string().contains("Fix it"));
    assert!(bad("b2").to_string().contains("Fix it"));
    assert!(bad("b3").to_string().contains("last try"), "the third refusal tells the helper to stop");
    // Hard stop: even a good answer is refused now, and nothing is written.
    let wf = "workflows/new-order/workflow.md";
    let good = tool(&rig, &chat, "b4", "workflow_step", json!({"run": run, "token": token, "answer": "done", "fills": {wf: signed()[wf].replace("20 runs a day", "10 runs a day")}}));
    assert!(good.to_string().contains("finished"), "{good}");
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":chat,"inReplyTo":id,"segments":["ok"]})]);
    assert_eq!(rig.svc.template_changes(n).unwrap()["status"], "failed");
    off();
}

#[test]
fn the_switches_the_wish_and_the_chat_are_checked() {
    labs::set_workflows_for_test(true);
    labs::set_templates_for_test(false);
    let (rig, _fake) = rig("tpl_off");
    assert!(rig.svc.template_open_text(&pack::pack(&signed()), None).is_err(), "off means no commands");
    on();
    let (n, hash) = open(&rig);
    assert!(rig.svc.template_open_text(&pack::pack(&signed()), Some("00")).is_err(), "a hash that does not match is refused before the file is read");
    assert!(rig.svc.template_adapt(n, "nimbus", "   ").is_err(), "a wish is needed");
    // The owner's chat cannot answer an adapt turn, and the adapt tool does nothing outside its own chat.
    let (chat, run, token, _) = adapt(&rig, n);
    let from_dm = tool(&rig, super::service_card_tests::DM, "d1", "workflow_step", json!({"run": run, "token": token, "answer": "done", "fills": {}}));
    assert!(from_dm.to_string().contains("TOOL_NOT_ALLOWED"), "{from_dm}");
    let other = tool(&rig, &chat, "d2", "wake_dismiss", json!({}));
    assert!(other.to_string().contains("TOOL_NOT_ALLOWED"), "{other}");
    let _ = hash;
    off();
}

#[test]
fn install_makes_the_new_helper_paused_and_export_signs_after_the_review() {
    on();
    let (rig, _fake) = rig("tpl_install");
    store::add_bot(&rig.root, "fresh", "fish", rig.svc.now_ms()).unwrap();
    let (n, hash) = open(&rig);
    assert!(rig.svc.template_install(n, false, "wrong", &[], "fresh").is_err());
    let done = rig.svc.template_install(n, false, &hash, &[], "fresh").unwrap();
    assert_eq!(done["workflows"], 1);
    let e = files::read(&rig.root, "fresh", "new-order");
    assert!(!e.on && e.from.is_some() && !e.practiced);
    assert!(rig.svc.template_changes(n).is_err(), "the opened copy is gone after the install");
    // Practice runs to an end (every step is answered), marks the file, and only then may it be switched on.
    let p = rig.svc.workflow_practice("fresh", "new-order").unwrap();
    assert_eq!(p["passed"], true, "{p}");
    assert!(p["runs"].as_array().unwrap().iter().any(|r| r["outcome"] == "Done"), "{p}");
    assert!(files::read(&rig.root, "fresh", "new-order").practiced);
    // Export of that same helper: the review copy, edit, then the pack. The fake phone-number line has to be dealt with first.
    let d: Value = rig.svc.template_export_draft("fresh", "Fake Seller").unwrap();
    let id = d["id"].as_str().unwrap().to_string();
    let helper = d["files"]["helper.md"].as_str().unwrap().to_string();
    rig.svc.template_export_edit(&id, "helper.md", &helper.replace("Tell me about new orders.", "Tell me about new orders. Call 0912345678.")).unwrap();
    let k = key();
    let all: Vec<String> = d["files"].as_object().unwrap().keys().cloned().collect();
    let refused = rig.svc.template_export_pack(&id, &[], &all, &k, None).unwrap_err();
    assert!(refused.message.contains("may still hold something private"), "{}", refused.message);
    let keys: Vec<String> = rig.svc.template_export_edit(&id, "helper.md", &helper.replace("Tell me about new orders.", "Tell me about new orders. Call 0912345678.")).unwrap()["suspects"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap().to_string()).collect();
    assert!(!keys.is_empty());
    let unread = rig.svc.template_export_pack(&id, &keys, &all[1..], &k, None).unwrap_err();
    assert!(unread.message.contains("Read every file"), "the seller must mark every file as read: {}", unread.message);
    let packed = rig.svc.template_export_pack(&id, &keys, &all, &k, Some("https://files.example.com/x.potato-template.txt")).unwrap();
    let text = packed["text"].as_str().unwrap();
    assert_eq!(pack::sha256(text), packed["sha256"].as_str().unwrap());
    assert!(packed["shareText"].as_str().unwrap().ends_with(&format!("#potato-sha256={}", packed["sha256"].as_str().unwrap())));
    let again = rig.svc.template_open_text(text, packed["sha256"].as_str()).unwrap();
    assert_eq!(again["preview"]["seller"], "Fake Seller");
    off();
}

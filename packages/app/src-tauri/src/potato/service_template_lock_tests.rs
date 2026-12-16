//! Locked templates through the engine: the seller locks and makes keys, a buyer opens the header, unlocks, installs, and the lease
//! and the seller's revoke work as the plan says. `Memory` is the key server (same rules in RAM); no connection is opened.
use serde_json::Value;

use super::labs;
use super::service_card_tests::rig;
use super::store;
use super::template::keyservice::{self, Memory};
use super::template::lock;
use super::template::pack;
use super::template::test_data::*;
use super::workflow::files;
use super::workflow::live::Env as _;

const T0: i64 = 1_800_000_000;

fn on() {
    labs::set_workflows_for_test(true);
    labs::set_templates_for_test(true);
    labs::set_template_locks_for_test(true);
    lock::set_now_for_test(T0);
    lock::set_buyer_for_test([3u8; 32]);
}

fn off() {
    labs::set_workflows_for_test(false);
    labs::set_templates_for_test(false);
    labs::set_template_locks_for_test(false);
    keyservice::set_config_for_test(None);
}

/// The seller's side: the review of the bot "nimbus" (its name makes the template id), then the locked pack.
fn locked_pack(rig: &super::service_tests::Rig, mem: &Memory) -> (String, String, String) {
    // The seller's helper has one workflow (with a sample), so the buyer has something to practise and switch on.
    let samples = vec![("one.txt", "FAKE: Shopee: New order from a test buyer")];
    files::install_set(&rig.root, "nimbus", &[files::SetItem { folder: "new-order", text: WORKFLOW, samples }], "seed 1").unwrap();
    let d: Value = rig.svc.template_export_draft("nimbus", "Fake Seller").unwrap();
    let id = d["id"].as_str().unwrap().to_string();
    let all: Vec<String> = d["files"].as_object().unwrap().keys().cloned().collect();
    let made = rig.svc.template_export_locked(mem, &id, &[], &all, &key(), None).unwrap();
    assert_eq!(made["locked"], true);
    (made["text"].as_str().unwrap().to_string(), made["ref"].as_str().unwrap().to_string(), id)
}

#[test]
fn a_locked_template_goes_from_the_seller_through_a_key_to_a_paused_helper() {
    on();
    let (rig, _fake) = rig("lock_flow");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let (text, ref_, id) = locked_pack(&rig, &mem);
    assert!(rig.svc.template_locks_ready());
    assert_eq!(rig.svc.template_published("nimbus").unwrap()[0]["ref"], ref_.as_str());
    assert_eq!(id.is_empty(), false);

    // The seller makes two keys. The code is only in this answer.
    let yuki = rig.svc.template_key_new(&mem, &key(), &ref_, "Yuki").unwrap();
    let code = yuki["code"].as_str().unwrap().to_string();
    rig.svc.template_key_new(&mem, &key(), &ref_, "Tester").unwrap();
    assert!(rig.svc.template_key_new(&mem, &other_key(), &ref_, "x").is_err(), "another seller key cannot make keys");
    assert!(rig.svc.template_keys(&mem, &key(), "0".repeat(64).as_str()).is_err(), "only templates this PC published");

    // The buyer: header only. Nothing of the body, no preview, nothing installed.
    let opened = rig.svc.template_open_text(&text, None).unwrap();
    assert_eq!(opened["locked"], true);
    assert_eq!(opened["head"]["name"], "Nimbus");
    assert!(opened.get("preview").is_none() && !opened.to_string().contains("Shopee"), "{opened}");
    let n = opened["incoming"].as_u64().unwrap() as u32;
    assert!(rig.svc.template_changes(n).is_err(), "before the key there is nothing to look at");
    let wrong = rig.svc.template_unlock(&mem, n, "POTATO-AAAA-BBBB-CCCC").unwrap_err();
    assert!(wrong.message.contains("not right"), "{}", wrong.message);
    let unlocked = rig.svc.template_unlock(&mem, n, &code).unwrap();
    assert_eq!(unlocked["preview"]["id"], opened["head"]["id"]);
    assert!(unlocked["preview"]["seller"] == "Fake Seller");
    let hash = unlocked["hash"].as_str().unwrap().to_string();

    // Install into a fresh helper: paused, and its lock is on this helper.
    store::add_bot(&rig.root, "fresh", "fish", rig.svc.now_ms()).unwrap();
    rig.svc.template_install(n, false, &hash, &[], "fresh").unwrap();
    let st = rig.svc.template_lock_status("fresh").unwrap();
    assert_eq!(st["state"], "ok");
    assert_eq!(st["until"], T0 + 7 * 86_400);
    assert!(rig.svc.template_changes(n).is_err(), "the unlocked copy in staging is gone after the install");
    assert!(!rig.root.join("templates").join("incoming").join(n.to_string()).exists());
    assert!(rig.svc.template_export_draft("fresh", "Fake Seller").unwrap_err().message.contains("cannot be shared again"));

    // The same key on another PC: refused, and the seller sees one try.
    lock::set_buyer_for_test([4u8; 32]);
    let again = rig.svc.template_open_text(&text, None).unwrap();
    let n2 = again["incoming"].as_u64().unwrap() as u32;
    let e = rig.svc.template_unlock(&mem, n2, &code).unwrap_err();
    assert!(e.message.contains("another PC"), "{}", e.message);
    let rows = rig.svc.template_keys(&mem, &key(), &ref_).unwrap();
    let yuki_row = rows["keys"].as_array().unwrap().iter().find(|k| k["label"] == "Yuki").unwrap().clone();
    assert_eq!((yuki_row["state"].as_str(), yuki_row["otherTries"].as_u64()), (Some("in use"), Some(1)));
    assert!(yuki_row["pc"].as_str().unwrap().starts_with("PC-") && !yuki_row.to_string().contains("nimbus"), "a random label, never a PC name: {yuki_row}");
    // Reset frees it; the new PC can unlock, and the old one is then "moved" at its next check.
    rig.svc.template_key_reset(&mem, &key(), &ref_, yuki["keyId"].as_str().unwrap()).unwrap();
    assert!(rig.svc.template_unlock(&mem, n2, &code).is_ok());
    lock::set_buyer_for_test([3u8; 32]);
    let c = rig.svc.template_lock_check(&mem, "fresh").unwrap();
    assert_eq!(c["status"]["state"], "moved", "{c}");
    off();
}

#[test]
fn revoke_pauses_at_the_next_check_and_an_outage_does_not() {
    on();
    let (rig, _fake) = rig("lock_revoke");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let (text, ref_, _) = locked_pack(&rig, &mem);
    let k = rig.svc.template_key_new(&mem, &key(), &ref_, "Yuki").unwrap();
    let n = rig.svc.template_open_text(&text, None).unwrap()["incoming"].as_u64().unwrap() as u32;
    let hash = rig.svc.template_unlock(&mem, n, k["code"].as_str().unwrap()).unwrap()["hash"].as_str().unwrap().to_string();
    store::add_bot(&rig.root, "fresh", "fish", rig.svc.now_ms()).unwrap();
    rig.svc.template_install(n, false, &hash, &[], "fresh").unwrap();
    let p = rig.svc.workflow_practice("fresh", "new-order");
    let seen = files::read(&rig.root, "fresh", "new-order").loaded.unwrap().hash;
    assert!(p.is_ok());
    rig.svc.workflow_switch("fresh", "new-order", true, Some(&seen)).unwrap();
    assert!(files::is_live(&rig.root, "fresh", "new-order").is_some());

    // The server is down: the check says so, and the helper keeps running until its lease ends.
    mem.online(false);
    lock::set_now_for_test(T0 + 3 * 86_400);
    let c = rig.svc.template_lock_check(&mem, "fresh").unwrap();
    assert!(c["problem"].as_str().unwrap().contains("Could not reach"), "{c}");
    assert_eq!(c["status"]["state"], "ok");
    assert!(files::is_live(&rig.root, "fresh", "new-order").is_some());
    // Back online: the lease moves forward by a week from now.
    mem.online(true);
    let c = rig.svc.template_lock_check(&mem, "fresh").unwrap();
    assert_eq!(c["status"]["until"], T0 + 10 * 86_400, "{c}");
    // The background renewal only touches leases older than a day.
    assert_eq!(rig.svc.template_renew_leases(&mem), 0);
    lock::set_now_for_test(T0 + 5 * 86_400);
    assert_eq!(rig.svc.template_renew_leases(&mem), 1);

    // The seller turns the key off: the next check pauses the helper at once. Its lock stays.
    rig.svc.template_key_revoke(&mem, &key(), &ref_, k["keyId"].as_str().unwrap()).unwrap();
    let c = rig.svc.template_lock_check(&mem, "fresh").unwrap();
    assert_eq!(c["status"]["state"], "revoked", "{c}");
    assert!(files::is_live(&rig.root, "fresh", "new-order").is_none());
    assert!(c["status"]["say"].as_str().unwrap().contains("seller turned off"));
    assert!(lock::has_lock(&rig.root, "fresh"));
    off();
}

#[test]
fn locking_needs_the_labs_switch_and_a_server_and_never_a_server_from_the_pack() {
    on();
    let (rig, _fake) = rig("lock_off");
    let mem = Memory::new();
    // No server set up (a release build today): Locked is not offered, and nothing is made.
    keyservice::set_config_for_test(None);
    assert!(!rig.svc.template_locks_ready());
    let d: Value = rig.svc.template_export_draft("nimbus", "Fake Seller").unwrap();
    let id = d["id"].as_str().unwrap().to_string();
    let all: Vec<String> = d["files"].as_object().unwrap().keys().cloned().collect();
    let e = rig.svc.template_export_locked(&mem, &id, &[], &all, &key(), None).unwrap_err();
    assert!(e.message.contains("Not set up yet"), "{}", e.message);
    // A locked pack opens as a header even with no server, but unlocking says why it cannot.
    keyservice::set_config_for_test(Some(mem.config()));
    let (text, ..) = locked_pack(&rig, &mem);
    let n = rig.svc.template_open_text(&text, None).unwrap()["incoming"].as_u64().unwrap() as u32;
    keyservice::set_config_for_test(None);
    assert!(rig.svc.template_unlock(&mem, n, "POTATO-AAAA-BBBB-CCCC").unwrap_err().message.contains("Not set up yet"));
    // The Labs switch off: no locked packs at all.
    keyservice::set_config_for_test(Some(mem.config()));
    labs::set_template_locks_for_test(false);
    assert!(rig.svc.template_open_text(&text, None).is_err());
    assert!(rig.svc.template_unlock(&mem, n, "x").is_err());
    // A free pack is not affected by the keys switch.
    assert!(rig.svc.template_open_text(&pack::pack(&signed()), None).is_ok());
    off();
}

/// A seller with one key, a buyer who unlocked it and installed it into "fresh", practised and switched on. Returns what tests need.
struct Bought {
    text: String,
    ref_: String,
    key_id: String,
    code: String,
}

fn bought(rig: &super::service_tests::Rig, mem: &Memory) -> Bought {
    let (text, ref_, _) = locked_pack(rig, mem);
    let k = rig.svc.template_key_new(mem, &key(), &ref_, "Yuki").unwrap();
    let code = k["code"].as_str().unwrap().to_string();
    let n = rig.svc.template_open_text(&text, None).unwrap()["incoming"].as_u64().unwrap() as u32;
    let hash = rig.svc.template_unlock(mem, n, &code).unwrap()["hash"].as_str().unwrap().to_string();
    store::add_bot(&rig.root, "fresh", "fish", rig.svc.now_ms()).unwrap();
    rig.svc.template_install(n, false, &hash, &[], "fresh").unwrap();
    rig.svc.workflow_practice("fresh", "new-order").unwrap();
    let seen = files::read(&rig.root, "fresh", "new-order").loaded.unwrap().hash;
    rig.svc.workflow_switch("fresh", "new-order", true, Some(&seen)).unwrap();
    Bought { text, ref_, key_id: k["keyId"].as_str().unwrap().to_string(), code }
}

#[test]
fn the_lease_tick_runs_from_the_workflow_tick_without_a_panic_and_only_with_the_keys_switch() {
    on();
    let (rig, _fake) = rig("lock_tick");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    rig.svc.workflow_tick();
    rig.svc.template_lease_tick();
    labs::set_template_locks_for_test(false);
    rig.svc.template_lease_tick();
    off();
}

#[test]
fn a_deleted_locked_helper_takes_its_lock_with_it_and_a_new_helper_of_that_name_is_free() {
    on();
    let (rig, _fake) = rig("lock_erase");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let b = bought(&rig, &mem);
    assert!(lock::has_lock(&rig.root, "fresh"));
    // The seller turns the key off, the buyer deletes the helper, then makes a new one with the same name.
    rig.svc.template_key_revoke(&mem, &key(), &b.ref_, &b.key_id).unwrap();
    rig.svc.template_lock_check(&mem, "fresh").unwrap();
    assert!(lock::gate(&rig.root, "fresh").is_err());
    super::erase::bot(&rig.root, "fresh").unwrap();
    assert!(!lock::has_lock(&rig.root, "fresh"));
    assert!(lock::all(&rig.root).is_empty(), "nothing is left to phone the key server about");
    store::add_bot(&rig.root, "fresh", "fish", rig.svc.now_ms()).unwrap();
    assert_eq!(lock::gate(&rig.root, "fresh"), Ok(()));
    assert!(rig.svc.template_lock_status("fresh").unwrap().is_null());
    assert!(rig.svc.template_export_draft("fresh", "Fake Seller").is_ok(), "a new helper is not a locked one");
    off();
}

#[test]
fn a_good_renewal_clears_a_clock_that_was_wrong_once() {
    on();
    let (rig, _fake) = rig("lock_clock");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let b = bought(&rig, &mem);
    // The clock jumped a year ahead for a while: the highest time seen is far in the future.
    lock::update(&rig.root, &b.ref_, |f| {
        f.seen = T0 + 365 * 86_400;
        true
    })
    .unwrap();
    assert!(lock::gate(&rig.root, "fresh").unwrap_err().contains("clock"));
    // Offline it stays paused; one good check online (the server's own time) brings it back.
    mem.online(false);
    rig.svc.template_lock_check(&mem, "fresh").unwrap();
    assert!(lock::gate(&rig.root, "fresh").is_err());
    mem.online(true);
    assert_eq!(rig.svc.template_lock_check(&mem, "fresh").unwrap()["status"]["state"], "ok");
    assert_eq!(lock::gate(&rig.root, "fresh"), Ok(()));
    off();
}

#[test]
fn a_locked_helper_cannot_be_copied_or_exported() {
    on();
    let (rig, _fake) = rig("lock_copy");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    bought(&rig, &mem);
    let e = rig.svc.export_bot_text("fresh", super::service::portable::BotInfo::default(), true).unwrap_err();
    assert!(e.message.contains("locked template"), "{}", e.message);
    assert!(rig.svc.copy_bot_into("fresh", "nimbus").unwrap_err().message.contains("locked template"));
    assert!(rig.svc.export_bot_text("nimbus", super::service::portable::BotInfo::default(), true).is_ok());
    let out = std::env::temp_dir().join("pb-lock-account-test");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let dir = rig.svc.account_export(&out, &|_| super::service::portable::BotInfo::default(), false).unwrap();
    assert!(dir.join("bots").join("nimbus").exists() && !dir.join("bots").join("fresh").exists());
    let _ = std::fs::remove_dir_all(&out);
    off();
}

#[test]
fn a_helper_paused_by_a_reset_or_a_revoke_comes_back_with_a_key_the_server_accepts() {
    on();
    let (rig, _fake) = rig("lock_rebind");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let b = bought(&rig, &mem);
    let reopen = |code: &str| {
        let n = rig.svc.template_open_text(&b.text, None).unwrap()["incoming"].as_u64().unwrap() as u32;
        rig.svc.template_unlock(&mem, n, code)
    };
    // A seller reset (by mistake, or for a new PC that never came): the helper pauses at the next check ...
    rig.svc.template_key_reset(&mem, &key(), &b.ref_, &b.key_id).unwrap();
    assert_eq!(rig.svc.template_lock_check(&mem, "fresh").unwrap()["status"]["state"], "moved");
    assert!(files::is_live(&rig.root, "fresh", "new-order").is_none());
    // ... and entering the key again on the same PC re-attaches the same helper (nothing is installed again).
    let back = reopen(&b.code).unwrap();
    assert_eq!((back["rebound"].clone(), back["bot"].clone()), (Value::Bool(true), Value::from("fresh")));
    assert_eq!(lock::gate(&rig.root, "fresh"), Ok(()));
    assert!(files::is_live(&rig.root, "fresh", "new-order").is_some());
    // A revoked key: the same helper takes a NEW key; a wrong key changes nothing.
    rig.svc.template_key_revoke(&mem, &key(), &b.ref_, &b.key_id).unwrap();
    assert_eq!(rig.svc.template_lock_check(&mem, "fresh").unwrap()["status"]["state"], "revoked");
    assert!(reopen("POTATO-AAAA-BBBB-CCCC").is_err());
    assert!(lock::gate(&rig.root, "fresh").is_err());
    let second = rig.svc.template_key_new(&mem, &key(), &b.ref_, "Second").unwrap();
    assert_eq!(reopen(second["code"].as_str().unwrap()).unwrap()["rebound"], true);
    assert_eq!(lock::gate(&rig.root, "fresh"), Ok(()));
    assert_eq!(lock::of_bot(&rig.root, "fresh").len(), 1);
    off();
}

#[test]
fn a_bad_key_file_from_the_server_is_refused_and_a_damaged_lock_file_never_sets_a_helper_free() {
    on();
    let (rig, _fake) = rig("lock_damaged");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let b = bought(&rig, &mem);
    let before = lock::read(&rig.root, &b.ref_).unwrap();
    lock::set_now_for_test(T0 + 2 * 86_400);
    mem.junk_key_file(true);
    let c = rig.svc.template_lock_check(&mem, "fresh").unwrap();
    assert!(c["problem"].as_str().unwrap().contains("not valid"), "{c}");
    let after = lock::read(&rig.root, &b.ref_).unwrap();
    assert_eq!((after.wrapped, after.lease_text), (before.wrapped, before.lease_text), "the old one is kept");
    mem.junk_key_file(false);
    // Damage the file (a stray line break in a field, and then a file too big): the helper pauses and still counts as locked.
    let path = lock::locks_dir(&rig.root).join(format!("{}.md", b.ref_));
    let good = std::fs::read_to_string(&path).unwrap();
    for broken in [good.replacen("wrapped: ", "wrapped: x\ny", 1), format!("{good}{}", "z".repeat(20_000))] {
        std::fs::write(&path, broken).unwrap();
        assert!(lock::has_lock(&rig.root, "fresh"));
        assert!(lock::gate(&rig.root, "fresh").unwrap_err().contains("damaged"));
        assert!(files::is_live(&rig.root, "fresh", "new-order").is_none());
        assert!(rig.svc.template_export_draft("fresh", "Fake Seller").is_err());
    }
    // The damaged file is not a way to a second helper: the key entered again re-attaches the helper it names.
    let n = rig.svc.template_open_text(&b.text, None).unwrap()["incoming"].as_u64().unwrap() as u32;
    let back = rig.svc.template_unlock(&mem, n, &b.code).unwrap();
    assert_eq!((back["rebound"].clone(), back["bot"].clone()), (Value::Bool(true), Value::from("fresh")), "{back}");
    assert_eq!(lock::gate(&rig.root, "fresh"), Ok(()));
    assert_eq!(lock::of_bot(&rig.root, "fresh").len(), 1);
    assert!(files::is_live(&rig.root, "fresh", "new-order").is_some());
    off();
}

#[test]
fn keys_stay_with_the_helper_they_were_made_from_after_a_rename() {
    on();
    let (rig, _fake) = rig("lock_rename");
    let mem = Memory::new();
    keyservice::set_config_for_test(Some(mem.config()));
    let (_, ref_, _) = locked_pack(&rig, &mem);
    assert_eq!(rig.svc.template_published("nimbus").unwrap()[0]["ref"], ref_.as_str());
    // The published line holds the helper id, so the match does not depend on what the helper is called today.
    let path = rig.root.join("templates").join("published.md");
    let line = std::fs::read_to_string(&path).unwrap();
    assert!(line.trim().ends_with(" nimbus"), "{line}");
    let parts: Vec<&str> = line.trim().split(' ').collect();
    std::fs::write(&path, format!("{} an-older-name {} nimbus
", parts[0], parts[2])).unwrap();
    assert_eq!(rig.svc.template_published("nimbus").unwrap()[0]["ref"], ref_.as_str());
    off();
}

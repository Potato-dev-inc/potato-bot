//! The Rust half of the Life end-to-end proof. The calls the real bundled brain sent in `potato-brain/test/life-e2e.test.ts`
//! (written to `life-e2e-calls.json`) are replayed through the real Service: offer card, the owner's yes, a filed to-do, undo.

use serde_json::Value;

use super::{labs_lock, store};
use crate::potato::service_card_tests::{ok, rig, tool, DM};
use crate::potato::{labs, store as pstore};

const CALLS: &str = include_str!("../../../../../potato-brain/test/fixtures/life-e2e-calls.json");
const BRAIN_ID: &str = "lf-3f9a1c2e"; // the id the canned TS bridge made up; the real one replaces it
const DAY: &str = "2026-11-01"; // the fake host's day

#[test]
fn the_brains_calls_offer_file_and_undo_through_the_real_service() {
    let _labs = labs_lock(true);
    let (rig, _) = rig("life-e2e");
    let calls: Vec<Value> = serde_json::from_str(CALLS).unwrap();
    assert_eq!(calls.iter().map(|c| c["tool"].as_str().unwrap()).collect::<Vec<_>>(), ["life_propose", "life_write"]);

    // 1. life_propose -> an open card, nothing made yet
    let offer = tool(&rig, DM, "c1", "life_propose", calls[0]["args"].clone());
    assert!(ok(&offer) && offer["result"]["card"] == true, "{offer}");
    let card = offer["result"]["cardId"].as_str().unwrap().to_string();
    assert_eq!(rig.svc.open_cards("nimbus").unwrap().len(), 1);
    assert!(store::list(&rig.root, "nimbus", DAY).unwrap().is_empty());

    // 2. the owner says yes: the notebook exists and the decision reaches the bot
    rig.svc.answer_card("nimbus", &card, "0").unwrap();
    let made = store::list(&rig.root, "nimbus", DAY).unwrap();
    assert_eq!((made.len(), made[0].title.as_str()), (1, "School"));
    let id = made[0].id.clone();
    let told = rig.inbox(0).0.into_iter().rfind(|i| i["type"] == "send").unwrap()["text"].as_str().unwrap().to_string();
    assert!(told.contains("said yes") && told.contains(&id), "{told}");

    // 3. life_write add (the brain's args, with the real notebook id)
    let args: Value = serde_json::from_str(&calls[1]["args"].to_string().replace(BRAIN_ID, &id)).unwrap();
    let wrote = tool(&rig, DM, "c2", "life_write", args);
    assert!(ok(&wrote), "{wrote}");
    let todo = &store::get(&rig.root, "nimbus", &id).unwrap().todos[0];
    assert_eq!((todo.text.as_str(), todo.due.as_deref(), todo.source.as_str()), ("Exam prep", Some("2026-12-20"), "chat 2026-11-01"));
    let file = pstore::vault_dir(&rig.root, "nimbus").unwrap().join("nodes").join("life").join(format!("{id}.md"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("- [ ] Exam prep | due=2026-12-20 | src=chat 2026-11-01"), "{text}");

    // 4. a person edits the file by hand, then "undo that": the to-do goes, the hand-written line stays
    std::fs::write(&file, format!("{text}\nMy own line, written by hand\n")).unwrap();
    let back = store::undo(&rig.root, "nimbus", &id).unwrap();
    assert!(back.todos.is_empty());
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(!after.contains("Exam prep") && after.contains("My own line, written by hand"), "{after}");
    labs::set_life_for_test(false);
}

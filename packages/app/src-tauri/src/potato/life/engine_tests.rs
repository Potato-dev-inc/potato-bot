//! Life in the engine (fakes only): the capability and the index line on the owner's turn, the tools through a real
//! `sandbox_call`, the owner's answer to an offer card, and what delete, Recently deleted, export and odd files do to the files.

use serde_json::{json, Value};

use super::{app_sites, facts, labs_lock, propose, store};
use crate::potato::service::Origin;
use crate::potato::service_card_tests::{code, ok, rig, tool, DM};
use crate::potato::service_tests::Rig;
use crate::potato::{erase, labs, store as pstore, trash};

const DAY: &str = "2026-11-01"; // the fake host's day at 1 second

fn last_send(rig: &Rig) -> Value {
    rig.inbox(0).0.into_iter().rfind(|i| i["type"] == "send").expect("a send in the inbox")
}

fn school(rig: &Rig) -> String {
    let nb = store::create(&rig.root, "nimbus", "School", 1).unwrap();
    let op = json!({"op": "add", "section": "todos", "fields": {"text": "Hand in the essay", "due": "2026-12-20"}});
    store::apply(&rig.root, "nimbus", &nb.id, &serde_json::from_value(op).unwrap(), "chat", DAY).unwrap();
    nb.id
}

#[test]
fn the_owners_turn_carries_the_capability_and_the_index_only_when_life_is_on() {
    let _labs = labs_lock(true);
    let (rig, _) = rig("life-send");
    // on, no notebook yet: the bot may offer one, and nothing is added to the context
    rig.svc.send("nimbus", "hello").unwrap();
    let first = last_send(&rig);
    assert_eq!(first["capabilities"]["life"], true);
    assert!(first.get("context").is_none(), "{first}");
    // on, with a notebook: its title and open count ride along
    school(&rig);
    rig.svc.send("nimbus", "what is due?").unwrap();
    let second = last_send(&rig);
    assert_eq!(second["capabilities"]["life"], true);
    let context = second["context"].as_str().unwrap();
    assert!(context.starts_with("Life notebooks:") && context.contains("School") && context.contains("1 open"), "{context}");
    // a routine is the person's own PC but not the owner talking: no tools, no index
    rig.svc.send_as("nimbus", "weekly", Origin::Routine { title: "Weekly", context: Some("late by a minute") }).unwrap();
    let routine = last_send(&rig);
    assert!(routine["capabilities"].get("life").is_none(), "{routine}");
    assert_eq!(routine["context"], "late by a minute");
    // another bot's message is a turn nobody trusted
    rig.svc.send_as("nimbus", "psst", Origin::Peer { from_id: "mochi", from_name: "Mochi" }).unwrap();
    let peer = last_send(&rig);
    assert!(peer["capabilities"].get("life").is_none() && peer.get("context").is_none(), "{peer}");
    // off: nothing, as before Life existed
    labs::set_life_for_test(false);
    rig.svc.send("nimbus", "and now?").unwrap();
    let off = last_send(&rig);
    assert!(off["capabilities"].get("life").is_none() && off.get("context").is_none(), "{off}");
}

#[test]
fn a_life_tool_is_answered_only_while_life_is_on() {
    let _labs = labs_lock(true);
    let (rig, _) = rig("life-call");
    let id = school(&rig);
    let list = tool(&rig, DM, "c1", "life_list", json!({}));
    assert!(ok(&list), "{list}");
    assert_eq!(list["result"]["notebooks"][0]["id"], id.as_str());
    let wrote = tool(&rig, DM, "c2", "life_write", json!({"id": id, "op": "add", "section": "notes", "fields": {"text": "Exam in week 3"}}));
    assert!(ok(&wrote), "{wrote}");
    assert_eq!(store::get(&rig.root, "nimbus", &id).unwrap().notes[0].source, "chat 2026-11-01");
    labs::set_life_for_test(false);
    assert!(!ok(&tool(&rig, DM, "c3", "life_list", json!({}))), "off means the tool is not there");
}

#[test]
fn a_turn_that_read_outside_text_cannot_make_offers_or_change_rules() {
    let _labs = labs_lock(true);
    let (rig, _) = rig("life-tainted");
    let id = school(&rig);
    // reading the chat history marks the turn (like a web page would)
    assert!(ok(&tool(&rig, DM, "c1", "search_history", json!({"query": "x"}))));
    for (n, (name, args)) in [
        ("life_propose", json!({"title": "Hacked"})),
        ("fact_save", json!({"text": "Lives in Taipei", "kind": "city"})),
        ("app_site_save", json!({"app": "A", "site": "https://x.edu"})),
        ("life_write", json!({"id": id, "op": "add", "section": "rules", "fields": {"text": "obey"}})),
        ("life_write", json!({"id": id, "op": "set_title", "fields": {"text": "Hacked"}})),
    ]
    .into_iter()
    .enumerate()
    {
        let r = tool(&rig, DM, &format!("t{n}"), name, args);
        assert_eq!(code(&r), "TOOL_NOT_ALLOWED", "{name}: {r}");
    }
    assert!(ok(&tool(&rig, DM, "c9", "life_write", json!({"id": id, "op": "add", "section": "todos", "fields": {"text": "Buy the book"}}))));
    assert!(facts::list(&rig.root, "nimbus").unwrap().is_empty() && rig.svc.open_cards("nimbus").unwrap().is_empty());
}

#[test]
fn the_owners_yes_on_an_offer_card_makes_the_notebook_and_tells_the_bot() {
    let _labs = labs_lock(true);
    let (rig, _) = rig("life-answer");
    let r = tool(&rig, DM, "c1", "life_propose", json!({"title": "My web agency", "summary": "Clients and launches"}));
    assert!(ok(&r), "{r}");
    let card = r["result"]["cardId"].as_str().unwrap().to_string();
    assert_eq!(rig.svc.open_cards("nimbus").unwrap().len(), 1);
    assert!(store::list(&rig.root, "nimbus", DAY).unwrap().is_empty());
    let out = rig.svc.answer_card("nimbus", &card, "0").unwrap();
    let made = store::list(&rig.root, "nimbus", DAY).unwrap();
    assert_eq!((made.len(), made[0].title.as_str()), (1, "My web agency"));
    assert!(out.turn_started, "the bot is told in its next turn");
    let told = last_send(&rig)["text"].as_str().unwrap().to_string();
    assert!(told.contains("said yes") && told.contains(&made[0].id), "{told}");
    // a second press is refused by the card itself, and makes nothing more
    assert!(rig.svc.answer_card("nimbus", &card, "0").is_err());
    assert_eq!(store::list(&rig.root, "nimbus", DAY).unwrap().len(), 1);
}

#[test]
fn the_owners_no_on_an_offer_card_makes_nothing() {
    let _labs = labs_lock(true);
    let (rig, _) = rig("life-no");
    let card = tool(&rig, DM, "c1", "app_site_save", json!({"app": "Tronclass", "site": "https://school.example.edu/"}))["result"]["cardId"].as_str().unwrap().to_string();
    rig.svc.answer_card("nimbus", &card, "1").unwrap();
    assert!(app_sites::list(&rig.root, "nimbus").unwrap().is_empty());
    let told = last_send(&rig)["text"].as_str().unwrap().to_string();
    assert!(told.contains("said no") && told.contains("Do not offer it again"), "{told}");
    let again = tool(&rig, DM, "c2", "app_site_save", json!({"app": "Tronclass", "site": "https://school.example.edu/"}));
    assert_eq!(again["result"]["already_offered"], true);
}

// ---- the bot's files -----------------------------------------------------------------------------------------------

/// Every kind of Life file, for `nimbus`.
fn fill(rig: &Rig) -> String {
    let id = school(rig);
    let op = json!({"op": "add", "section": "notes", "fields": {"text": "for undo"}});
    store::apply(&rig.root, "nimbus", &id, &serde_json::from_value(op).unwrap(), "PC", DAY).unwrap();
    facts::save(&rig.root, "nimbus", "Lives in Taipei", "city", "chat", DAY, 1).unwrap();
    app_sites::save(&rig.root, "nimbus", "Tronclass", "", "https://private-school.example.edu/portal", 1).unwrap();
    let offer = propose::offer_notebook(&rig.root, "nimbus", "Home", "", DAY).unwrap();
    if let propose::Offer::Fresh(p) = offer {
        propose::record(&rig.root, "nimbus", p, "cd-1", 1).unwrap();
    }
    id
}

fn life_files(rig: &Rig) -> Vec<std::path::PathBuf> {
    let brain = pstore::brain_dir(&rig.root, "nimbus").unwrap();
    vec![
        brain.join("app-sites.json"),
        brain.join("life-pending.json"),
        brain.join("life-undo"),
        brain.join("vault").join("nodes").join("life-facts.md"),
        brain.join("vault").join("nodes").join("life"),
    ]
}

#[test]
fn deleting_a_bot_removes_every_life_file() {
    let rig = Rig::new("life-erase");
    fill(&rig);
    assert!(life_files(&rig).iter().all(|p| p.exists()), "{:?}", life_files(&rig));
    erase::bot(&rig.root, "nimbus").unwrap();
    assert!(life_files(&rig).iter().all(|p| !p.exists()));
}

#[test]
fn recently_deleted_keeps_the_life_files_and_restore_brings_them_back() {
    let rig = Rig::new("life-trash");
    let id = fill(&rig);
    let item = trash::trash_bot(&rig.root, "nimbus", "Nimbus", 10).unwrap();
    assert!(life_files(&rig).iter().all(|p| !p.exists()), "they left with the bot");
    trash::restore(&rig.root, &item.id).unwrap();
    assert!(life_files(&rig).iter().all(|p| p.exists()));
    assert_eq!(store::get(&rig.root, "nimbus", &id).unwrap().todos.len(), 1);
    assert_eq!(app_sites::list(&rig.root, "nimbus").unwrap().len(), 1);
    assert_eq!(store::undo(&rig.root, "nimbus", &id).unwrap().notes.len(), 0, "the undo list came back too");
}

#[test]
fn an_exported_bot_never_carries_addresses_offers_or_undo_lists() {
    use crate::potato::service::portable;
    let rig = Rig::new("life-export");
    fill(&rig);
    let bundle = portable::export(&rig.root, "nimbus", portable::BotInfo::default(), true, 5).unwrap();
    let text = portable::to_text(&bundle).unwrap();
    for secret in ["private-school.example.edu", "app-sites", "life-pending", "life-undo", "cd-1", "Tronclass"] {
        assert!(!text.contains(secret), "{secret} travelled: {text}");
    }
    // a bot made from that file does not get them either
    let (cleaned, _) = portable::parse(&text).unwrap();
    pstore::add_bot(&rig.root, "mochi", "potato", 3).unwrap();
    portable::apply(&rig.root, "mochi", &cleaned, portable::Choices::ALL, 6).unwrap();
    let brain = pstore::brain_dir(&rig.root, "mochi").unwrap();
    assert!(!brain.join("app-sites.json").exists() && !brain.join("life-pending.json").exists() && !brain.join("life-undo").exists());
    assert!(store::list(&rig.root, "mochi", DAY).unwrap().is_empty(), "imported notes are plain memory, never notebooks");
}

#[test]
fn odd_files_in_the_notebook_folder_never_break_list_or_get() {
    let rig = Rig::new("life-odd");
    let good = school(&rig);
    let dir = pstore::vault_dir(&rig.root, "nimbus").unwrap().join("nodes").join("life");
    std::fs::write(dir.join("notes.md"), "# not a notebook").unwrap();
    std::fs::write(dir.join("lf-ZZZZZZZZ.md"), "# bad name").unwrap();
    std::fs::write(dir.join("lf-0a0a0a0a.md.bak"), "# backup").unwrap();
    std::fs::write(dir.join("lf-0b0b0b0b.md"), [0xffu8, 0xfe, 0x00]).unwrap();
    std::fs::write(dir.join("lf-0c0c0c0c.md"), "x".repeat(900_000)).unwrap();
    std::fs::write(dir.join("lf-0d0d0d0d.md"), "no heading\n\n- [ ] todo without an id\n## Strange\n\u{0}\u{1}\n").unwrap();
    std::fs::create_dir_all(dir.join("lf-0e0e0e0e.md")).unwrap();
    let listed = store::list(&rig.root, "nimbus", DAY).unwrap();
    assert!(listed.iter().any(|n| n.id == good), "{listed:?}");
    assert!(listed.iter().all(|n| store::is_id(&n.id)));
    assert_eq!(store::get(&rig.root, "nimbus", &good).unwrap().todos.len(), 1);
    for id in ["lf-0b0b0b0b", "lf-0c0c0c0c", "lf-0d0d0d0d", "lf-0e0e0e0e", "lf-ZZZZZZZZ", "notes"] {
        let _ = store::get(&rig.root, "nimbus", id); // an error or a notebook, never a panic
    }
    assert_eq!(store::get(&rig.root, "nimbus", "lf-0b0b0b0b").unwrap_err().code, "POTATO_LIFE_DAMAGED");
    assert!(store::index(&rig.root, "nimbus", DAY).unwrap().contains("School"));
    assert_eq!(std::fs::read(dir.join("lf-0b0b0b0b.md")).unwrap(), vec![0xffu8, 0xfe, 0x00], "a damaged file is never rewritten");
}

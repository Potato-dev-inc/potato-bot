//! The history tools' `ownerBack` count: 0 is the message being written now, so the owner's "second-to-last message" is 1.

use serde_json::json;

use super::history;
use super::store::{self, FromKind, Message, MsgKind};

#[test]
fn the_owners_messages_are_counted_back_from_the_one_he_is_writing_now() {
    let root = std::env::temp_dir().join(format!("pm-history-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let bot = store::add_bot(&root, "nimbus", "fish", 1).map(|b| b.id).expect("a bot");
    let conversation = store::app_conversation(&bot);
    let mut put = |kind: FromKind, id: &str, text: &str, clean: bool| {
        let mut m = Message::new(1_000, kind, None, MsgKind::Text, text);
        m.id = id.to_string();
        m.clean = clean;
        store::append_message(&root, &conversation, m, None).unwrap();
    };
    put(FromKind::You, "m-1", "first fact: teal-77", false);
    put(FromKind::Bot, "m-2", "noted", true);
    put(FromKind::You, "m-3", "second fact: amber-12", false);
    put(FromKind::Bot, "m-4", "noted too", true);
    put(FromKind::You, "m-5", "what were the exact words of my second-to-last message?", false);
    let (result, _) = history::call(&root, &bot, "search_history", &json!({"query": "fact"})).unwrap();
    let back = |id: &str| result["hits"].as_array().unwrap().iter().find(|h| h["id"] == id).map(|h| h["ownerBack"].clone());
    assert_eq!(back("m-3"), Some(json!(1)), "the second-to-last message of the owner");
    assert_eq!(back("m-1"), Some(json!(2)));
    let (read, _) = history::call(&root, &bot, "read_history", &json!({"id": "m-3"})).unwrap();
    let bot_line = read["messages"].as_array().unwrap().iter().find(|m| m["id"] == "m-4").unwrap();
    assert!(bot_line["ownerBack"].is_null());
    let _ = std::fs::remove_dir_all(&root);
}

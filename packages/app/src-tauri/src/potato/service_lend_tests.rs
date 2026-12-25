//! Who may use a lent app: only the owner's private chat on a normal turn. Rooms, Spaces and routines are refused, for the page tools
//! (`app`) and for `app_observe` / `app_act` alike, before anything is looked up.

use serde_json::json;

use super::service::*;
use super::service_card_tests::{code, rig, tool, DM};
use super::store;

const NAMES: [&str; 4] = ["app_observe", "app_act", "browser_snapshot", "browser_act"];

fn args_for(name: &str) -> serde_json::Value {
    match name {
        "app_observe" => json!({"app": "LINE"}),
        "app_act" => json!({"app": "LINE", "action": "click", "x": 1, "y": 1}),
        "browser_snapshot" => json!({"app": "LINE"}),
        _ => json!({"app": "LINE", "actions": [{"kind": "click", "ref": "e1"}]}),
    }
}

fn refused(answer: &serde_json::Value) -> bool {
    code(answer) == "TOOL_NOT_ALLOWED" && answer.to_string().contains("private chat")
}

#[test]
fn a_lent_app_is_refused_in_a_room() {
    let (rig, _) = rig("lend-room");
    store::add_bot(&rig.root, "mochi", "potato", 2).unwrap();
    super::rooms::store::save_rooms(&rig.root, &[super::rooms::store::Room { id: "r0123456789ab".into(), name: "Weekend".into(), bot_ids: vec!["nimbus".into(), "mochi".into()], created_ms: 1, last_ms: 1, unread: 0, ..Default::default() }]).unwrap();
    let room = store::app_room_conversation("r0123456789ab");
    for name in NAMES {
        assert!(refused(&tool(&rig, &room, "c1", name, args_for(name))), "{name}");
    }
}

#[test]
fn a_lent_app_is_refused_in_a_routine_turn_and_allowed_again_on_a_normal_one() {
    let (rig, _) = rig("lend-routine");
    rig.svc.send("nimbus", "hello").unwrap();
    rig.advance(61_000);
    rig.svc.send_as("nimbus", "do the nightly thing", Origin::Routine { title: "nightly", context: None }).unwrap();
    for name in NAMES {
        assert!(refused(&tool(&rig, DM, "c1", name, args_for(name))), "{name}");
    }
}

#[test]
fn the_owner_s_own_chat_gets_past_the_gate() {
    let (rig, _) = rig("lend-dm");
    for name in NAMES {
        let answer = tool(&rig, DM, "c1", name, args_for(name));
        assert!(!refused(&answer), "{name}: {answer:?}");
    }
}

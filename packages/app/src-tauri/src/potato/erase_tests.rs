//! Delete forever: a bot's files, schedules, keys and place in groups all go and nothing lands in Recently deleted; other
//! bots are untouched; a group goes with its lines and its bots stay. Temp folders and fakes only.

use std::path::Path;

use super::rooms::store::{self as rstore, Room};
use super::routines::{self, RoutineInput, Schedule};
use super::service::provider_secret_name;
use super::service_tests::Rig;
use super::store;
use super::{bot_settings, notify, skills, trash, waits};

const ROOM: &str = "r0123456789ab";

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn rig(name: &str) -> Rig {
    let rig = Rig::new(name);
    store::add_bot(&rig.root, "mochi", "potato", 2).unwrap();
    rstore::save_rooms(&rig.root, &[Room { id: ROOM.into(), name: "Weekend".into(), bot_ids: vec!["nimbus".into(), "mochi".into()], created_ms: 1, last_ms: 1, unread: 0, ..Default::default() }]).unwrap();
    rig
}

fn input(title: &str) -> RoutineInput {
    RoutineInput { title: title.into(), prompt: "Sweep.".into(), schedule: Schedule::Daily { time: "06:00".into() }, watch: None }
}

#[test]
fn erasing_a_bot_removes_all_of_it_and_nothing_of_the_others() {
    let rig = rig("erase_bot");
    let root = &rig.root;
    for bot in ["nimbus", "mochi"] {
        write(&store::vault_dir(root, bot).unwrap().join("note.md"), "memory");
        write(&skills::dir(root, bot).unwrap().join("tidy.md"), "# Tidy
Description: Tidy up

Do it.
");
        write(&root.join("artifacts").join(bot).join("a.txt"), "x");
        write(&root.join("file-undo").join(bot).join("j").join("f"), "x");
        routines::create(root, bot, &input("Sweep"), 5).unwrap();
        notify::set(root, bot, notify::Notify::Never).unwrap();
        store::mark_read(root, bot, 9).unwrap();
        write(&store::conversation_path(root, &store::app_conversation(bot)).unwrap(), "{}\n");
        write(&bot_settings::path(root, bot).unwrap(), "{}");
        rig.host.secrets.lock().insert(provider_secret_name(bot), "sk-test-key".into());
    }
    store::set_archived(root, "nimbus", true).unwrap();
    waits::create(root, waits::make("nimbus", &serde_json::json!({"check": "http://localhost:1/", "every": "1m", "timeout": "1h"}), true, 1).unwrap()).unwrap();

    rig.svc.erase_bot("nimbus").unwrap();

    assert!(!root.join("brain").join("nimbus").exists());
    assert!(!root.join("artifacts").join("nimbus").exists() && !root.join("file-undo").join("nimbus").exists());
    assert!(!store::conversation_path(root, &store::app_conversation("nimbus")).unwrap().exists());
    assert!(!bot_settings::path(root, "nimbus").unwrap().exists());
    assert!(routines::list(root, Some("nimbus")).unwrap().is_empty(), "its schedules are cancelled");
    assert!(waits::list(root, Some("nimbus")).unwrap().is_empty());
    assert!(!store::load_reads(root).unwrap().contains_key("nimbus") && !store::load_archived(root).unwrap().contains("nimbus"));
    assert!(rig.host.secrets.lock().get(&provider_secret_name("nimbus")).is_none(), "its key is gone from the OS store");
    assert!(trash::list(root).unwrap().is_empty(), "nothing is kept in Recently deleted");
    assert_eq!(store::load_bots(root).unwrap().iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), vec!["mochi"]);
    assert_eq!(rstore::load_rooms(root).unwrap()[0].bot_ids, vec!["mochi".to_string()], "taken out of the group, which stays");

    // The other bot is untouched.
    assert!(store::vault_dir(root, "mochi").unwrap().join("note.md").exists());
    assert_eq!(skills::list(root, "mochi").unwrap().len(), 1);
    assert!(root.join("artifacts").join("mochi").exists() && root.join("file-undo").join("mochi").exists());
    assert_eq!(routines::list(root, Some("mochi")).unwrap().len(), 1);
    assert!(rig.host.secrets.lock().contains_key(&provider_secret_name("mochi")));
    assert_eq!(notify::get(root, "mochi").unwrap(), notify::Notify::Never);
    assert!(store::load_reads(root).unwrap().contains_key("mochi"));
    assert_eq!(rig.svc.erase_bot("nimbus").unwrap_err().code, "POTATO_BOT_NOT_FOUND");
}

#[test]
fn erasing_a_group_removes_it_and_its_lines_but_keeps_its_bots() {
    let rig = rig("erase_room");
    let root = &rig.root;
    write(&rstore::lines_path(root, ROOM).unwrap(), "{}\n");
    crate::potato::erase::room(root, ROOM).unwrap();
    assert!(rstore::load_rooms(root).unwrap().is_empty());
    assert!(!rstore::lines_path(root, ROOM).unwrap().exists());
    assert_eq!(store::load_bots(root).unwrap().len(), 2, "its bots stay");
    assert!(trash::list(root).unwrap().is_empty());
    assert!(crate::potato::erase::room(root, ROOM).is_err());
}

#[test]
fn delete_now_removes_a_trash_item_for_good() {
    let rig = rig("delete_now");
    let item = trash::trash_bot(&rig.root, "mochi", "Mochi", 5).unwrap();
    assert_eq!(trash::delete_now(&rig.root, &item.id).unwrap().bot, "mochi");
    assert!(trash::list(&rig.root).unwrap().is_empty());
    assert!(trash::restore(&rig.root, &item.id).is_err());
    assert!(trash::delete_now(&rig.root, "../x").is_err());
}

#[test]
fn the_live_store_removes_only_a_bots_own_key_names() {
    use crate::potato::erase::is_bot_secret_name as own;
    assert!(own(&provider_secret_name("nimbus")) && own(&crate::potato::mcp_oauth::secret_name("nimbus", "files")));
    assert!(own(&crate::potato::custom_agents::agent_secret_name("nimbus", "helper", "API_KEY")) && own(&crate::potato::mcp::env_secret("nimbus", "files")));
    for shared in ["potato_provider_key", "potato_provider_key_", "potato_go_key", "deepseek_api_key", "discord_bot_token", "potato_provider_key_../x", "potato_mcp_oauth_", "potato_mcp_env__x"] {
        assert!(!own(shared), "{shared}");
    }
    let mut settings = bot_settings::BotSettings::default();
    settings.mcp_servers.push(serde_json::from_value(serde_json::json!({"name": "files", "command": "x", "args": []})).unwrap());
    let names = crate::potato::erase::secret_names("nimbus", &settings);
    assert!(names.contains(&crate::potato::mcp_oauth::secret_name("nimbus", "files")) && names.contains(&crate::potato::mcp::env_secret("nimbus", "files")));
    assert!(names.iter().all(|n| own(n)));
}

#[test]
fn erasing_keeps_the_keys_an_older_copy_in_recently_deleted_still_needs() {
    let rig = rig("erase_older_copy");
    trash::trash_bot(&rig.root, "mochi", "Mochi", 5).unwrap();
    store::add_bot(&rig.root, "mochi", "potato", 6).unwrap();
    rig.host.secrets.lock().insert(provider_secret_name("mochi"), "sk-test-key".into());
    rig.svc.erase_bot("mochi").unwrap();
    assert!(rig.host.secrets.lock().contains_key(&provider_secret_name("mochi")));
}

/// A link inside a bot's folders (or the folder itself a link) is removed, never followed into the person's own files.
#[cfg(windows)]
#[test]
fn erasing_never_follows_a_junction() {
    let rig = rig("erase_junction");
    let root = &rig.root;
    let outside = root.parent().unwrap().join(format!("erase_junction_outside_{}", std::process::id()));
    write(&outside.join("keep.txt"), "mine");
    let junction = |link: &Path| {
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(&outside).output().unwrap().status.success();
        assert!(ok, "mklink /J");
    };
    junction(&store::vault_dir(root, "nimbus").unwrap().join("linked"));
    junction(&root.join("artifacts").join("nimbus"));
    rig.svc.erase_bot("nimbus").unwrap();
    assert!(!root.join("brain").join("nimbus").exists() && !root.join("artifacts").join("nimbus").exists());
    assert_eq!(std::fs::read_to_string(outside.join("keep.txt")).unwrap(), "mine");
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn erasing_removes_the_old_brain_copies_and_can_empty_a_group() {
    let rig = rig("erase_old_brains");
    let root = &rig.root;
    store::add_bot(root, "mochi-2", "potato", 3).unwrap();
    for name in ["nimbus-1700000000000", "mochi-1700000000000", "mochi-2-1700000000000", "mochi-notes"] {
        write(&root.join(".removed").join(name).join("vault").join("note.md"), "old");
    }
    rig.svc.erase_bot("mochi").unwrap();
    let left: Vec<bool> = ["nimbus-1700000000000", "mochi-1700000000000", "mochi-2-1700000000000", "mochi-notes"].iter().map(|n| root.join(".removed").join(n).exists()).collect();
    assert_eq!(left, vec![true, false, true, true], "only mochi's own copies go");
    rig.svc.erase_bot("nimbus").unwrap();
    assert!(rstore::load_rooms(root).unwrap()[0].bot_ids.is_empty(), "a group can lose all its bots and still load");
}

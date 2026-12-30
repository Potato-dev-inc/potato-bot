//! The phone routes on the real engine (with its fake clock, host and launcher): the bot list, a chat, sending text and
//! a photo, answering every kind of card, the job Stop, Pause all, and groups. And what must never happen: a password
//! or key passing through, a sign-in card answered, a connector opened, "Always allow" reached.

use serde_json::{json, Value};

use super::testkit::{kit, Kit};
use crate::potato::cards::{self, Kind};
use crate::potato::rooms::store::{self as rstore, Room};
use crate::potato::service_card_tests::{ask, one_card, rig, DM};
use crate::potato::service_tests::{Rig, KEY};

fn setup(name: &str) -> (Rig, Kit, String) {
    let (rig, _fake) = rig(name);
    let k = kit(name, Some(rig.svc.clone()));
    let (_, token) = k.pair();
    (rig, k, token)
}

fn get(k: &Kit, token: &str, path: &str) -> (u16, Value) {
    let r = k.authed(token, "GET", path, "");
    (r.status, r.body_json())
}

fn post(k: &Kit, token: &str, path: &str, body: Value) -> (u16, Value) {
    let r = k.authed(token, "POST", path, &body.to_string());
    (r.status, r.body_json())
}

fn new_card(kind: Kind, action: &str, choices: &[&str]) -> cards::New {
    cards::New {
        kind,
        action: action.into(),
        why: "because".into(),
        choices: choices.iter().map(|c| c.to_string()).collect(),
        conversation: DM.into(),
        command_hash: None,
        classes: vec![],
        keep_going: None,
        connector: None,
        login: None,
        mcp_add: None,
        vault: None,
        speaker: "Nimbus".into(),
        home: None,
    }
}

fn raise(rig: &Rig, new: cards::New) -> cards::Card {
    cards::raise(&rig.root, "nimbus", new, 2_000).unwrap().card
}

#[test]
fn the_bot_list_has_a_last_line_a_state_and_needs_you() {
    let (rig, k, token) = setup("phone-list");
    let (status, v) = get(&k, &token, "/api/bots");
    assert_eq!(status, 200, "{v}");
    let bots = v["bots"].as_array().unwrap();
    let nimbus = bots.iter().find(|b| b["id"] == "nimbus").unwrap();
    assert_eq!(nimbus["name"], "Nimbus");
    assert_eq!(nimbus["lastLine"], "ok", "the last line is what the bot said last");
    assert_eq!(nimbus["state"], "idle");
    assert_eq!(nimbus["openCards"], 0);
    assert_eq!(nimbus.get("quiet"), None, "a bot that notifies on replies is not quiet");
    crate::potato::notify::set(rig.svc.root(), "nimbus", crate::potato::notify::Notify::NeedsYou).unwrap();
    let (_, q) = get(&k, &token, "/api/bots");
    assert_eq!(q["bots"].as_array().unwrap().iter().find(|b| b["id"] == "nimbus").unwrap()["quiet"], true);
    crate::potato::notify::set(rig.svc.root(), "nimbus", crate::potato::notify::Notify::Reply).unwrap();
    assert!(v["rev"].as_u64().unwrap() >= 1 && v["paused"] == json!(false) && v["rooms"].is_array());

    ask(&rig, "a-1");
    let (_, v) = get(&k, &token, "/api/bots");
    let nimbus = v["bots"].as_array().unwrap().iter().find(|b| b["id"] == "nimbus").unwrap().clone();
    assert_eq!(nimbus["state"], "needs_you");
    assert_eq!(nimbus["stateText"], "Needs you");
    assert_eq!(nimbus["openCards"], 1);
}

#[test]
fn a_chat_has_history_open_cards_and_no_internal_fields() {
    let (rig, k, token) = setup("phone-chat");
    ask(&rig, "a-1");
    let (status, v) = get(&k, &token, "/api/bots/nimbus");
    assert_eq!(status, 200);
    assert_eq!(v["bot"]["id"], "nimbus");
    let texts: Vec<_> = v["messages"].as_array().unwrap().iter().filter_map(|m| m["text"].as_str()).collect();
    assert!(texts.contains(&"hello") && texts.contains(&"ok"), "{texts:?}");
    let cards = v["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["kind"], "approval");
    assert_eq!(cards[0]["action"], "Deploy to staging");
    for hidden in ["commandHash", "conversation", "classes"] {
        assert!(cards[0].get(hidden).is_none(), "{hidden} is not for the phone");
    }
    for m in v["messages"].as_array().unwrap() {
        assert!(m.get("paneId").is_none() && m.get("costNano").is_none());
    }
    assert!(v.get("job").is_some() && v.get("work").is_some() && v["typing"] == json!(false));
    assert_eq!(get(&k, &token, "/api/bots/ghost").0, 404);
    assert!(!serde_json::to_string(&v).unwrap().contains(KEY), "a key never goes to a phone");
}

#[test]
fn a_phone_cannot_be_the_first_to_start_an_agent_of_this_pc() {
    let (rig, k, token) = setup("phone-pc-first");
    let pc = crate::potato::acp_host_tests::on_this_pc(&rig, "modes=default");
    std::fs::remove_dir_all(rig.root.join("acp-brains").join("started")).unwrap();
    for (path, body) in [("/api/bots/nimbus/send", json!({"text": "hi"})), ("/api/bots/nimbus/retry", json!({}))] {
        let (status, v) = post(&k, &token, path, body);
        assert_eq!((status, v["error"].as_str()), (409, Some("open_on_pc")), "{path}: {v}");
    }
    assert_eq!(pc.starts.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn sending_a_message_saves_it_and_says_delivered() {
    let (rig, k, token) = setup("phone-send");
    let (status, v) = post(&k, &token, "/api/bots/nimbus/send", json!({"text": "How is it going?"}));
    assert_eq!(status, 200, "{v}");
    assert!(v["id"].as_str().unwrap().starts_with("m-"));
    assert_eq!(v["delivered"], true);
    assert!(rig.thread().iter().any(|m| m.text == "How is it going?"));
    assert!(k.ctx.changes.rev() >= 2, "the phone's own change wakes the other phones");
    for bad in [json!({"text": ""}), json!({"text": "   "}), json!({}), json!({"text": "x".repeat(9000)})] {
        assert_eq!(post(&k, &token, "/api/bots/nimbus/send", bad).0, 400);
    }
    assert_eq!(post(&k, &token, "/api/bots/ghost/send", json!({"text": "hi"})).0, 404);
}

#[test]
fn a_message_sent_while_the_bot_works_shows_as_queued() {
    let (rig, k, token) = setup("phone-queued");
    rig.post(vec![json!({"v":1,"type":"typing","conversationId":DM,"on":true})]);
    let id = post(&k, &token, "/api/bots/nimbus/send", json!({"text": "also check the logs"})).1["id"].as_str().unwrap().to_string();
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    let m = v["messages"].as_array().unwrap().iter().find(|m| m["id"] == id.as_str()).unwrap();
    assert_eq!(m["queued"], true, "{m}");
}

// a 1x1 PNG
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

#[test]
fn a_photo_is_saved_in_the_bots_folder_and_the_bot_is_told() {
    let (rig, k, token) = setup("phone-photo");
    let (status, v) = post(&k, &token, "/api/bots/nimbus/send", json!({"text": "what is this?", "files": [{"name": "look.png", "kind": "image", "data": PNG}]}));
    assert_eq!(status, 200, "{v}");
    let last = rig.thread().into_iter().rev().find(|m| m.text.contains("what is this?")).unwrap();
    assert_eq!(last.text, "what is this?", "the thread shows the words only");
    assert_eq!(last.attachments.len(), 1);
    assert_eq!(last.attachments[0].name, "look.png");
    assert!(last.attachments[0].file.ends_with("-look.png"), "{:?}", last.attachments);
    // Something that is not an image, and five files, are refused and nothing is kept.
    let (bad, _) = post(&k, &token, "/api/bots/nimbus/send", json!({"text": "x", "files": [{"name": "a.exe", "kind": "image", "data": "AAAA"}]}));
    assert_eq!(bad, 400);
    let too_many: Vec<_> = (0..5).map(|i| json!({"name": format!("{i}.png"), "kind": "image", "data": PNG})).collect();
    assert_eq!(post(&k, &token, "/api/bots/nimbus/send", json!({"text": "x", "files": too_many})).0, 400);
    assert_eq!(post(&k, &token, "/api/bots/nimbus/send", json!({"text": "x", "files": "nope"})).0, 400);
}

#[test]
fn a_chat_picture_is_served_to_a_signed_in_phone_and_only_pictures() {
    use base64::Engine as _;
    let (rig, k, token) = setup("phone-pics");
    // A sent photo: the saved name is in the message line, and the file comes back as the same bytes.
    post(&k, &token, "/api/bots/nimbus/send", json!({"text": "look", "files": [{"name": "look.png", "kind": "image", "data": PNG}]}));
    let name = rig.thread().into_iter().rev().find(|m| !m.attachments.is_empty()).unwrap().attachments[0].file.clone();
    let r = k.authed(&token, "GET", &format!("/api/bots/nimbus/attachment/{name}"), "");
    assert_eq!((r.status, r.content_type.as_str()), (200, "image/png"));
    assert_eq!(r.body, base64::engine::general_purpose::STANDARD.decode(PNG).unwrap());
    // A picture the bot made.
    let png = base64::engine::general_purpose::STANDARD.decode(PNG).unwrap();
    let a = crate::potato::artifacts::put(&rig.root, "nimbus", "chart.png", &png, 5_000).unwrap();
    assert_eq!(k.authed(&token, "GET", &format!("/api/bots/nimbus/artifact/{}", a.id), "").status, 200);
    // Not a phone that signed in; not a path; not a picture; not a file that is not there.
    assert_eq!(k.authed("wrong", "GET", &format!("/api/bots/nimbus/attachment/{name}"), "").status, 401);
    for bad in ["..%2Fsecret.png", "..", ".hidden.png", "a%2Fb.png", "nope.png", "NUL", "CON", "COM1", "PRN.png", "AUX", "a%00.png", "a%5Cb.png", "%2E%2E"] {
        assert_eq!(k.authed(&token, "GET", &format!("/api/bots/nimbus/attachment/{bad}"), "").status, 404, "{bad}");
    }
    assert_eq!(k.authed(&token, "GET", "/api/bots/..%2Fnimbus/attachment/x.png", "").status, 404);
    let html = crate::potato::artifacts::put(&rig.root, "nimbus", "page.html", b"<script>alert(1)</script>", 5_000).unwrap();
    assert_eq!(k.authed(&token, "GET", &format!("/api/bots/nimbus/artifact/{}", html.id), "").status, 404, "only pictures");
    let dir = rig.root.join("brain").join("nimbus").join("attachments");
    std::fs::write(dir.join("2-1-my photo.png"), &png).unwrap();
    assert_eq!(k.authed(&token, "GET", "/api/bots/nimbus/attachment/2-1-my%20photo.png", "").status, 200, "a name with a space");
    std::fs::write(dir.join("3-1-螢幕截圖.png"), &png).unwrap();
    assert_eq!(k.authed(&token, "GET", "/api/bots/nimbus/attachment/3-1-%E8%9E%A2%E5%B9%95%E6%88%AA%E5%9C%96.png", "").status, 200, "a name in Chinese");
    assert_eq!(k.authed(&token, "GET", "/api/bots/nimbus/attachment/3-1-a%3Ab.png", "").status, 404, "no colon");
    std::fs::write(dir.join("1-1-fake.png"), b"<svg onload=alert(1)>").unwrap();
    assert_eq!(k.authed(&token, "GET", "/api/bots/nimbus/attachment/1-1-fake.png", "").status, 404, "bytes decide, not the name");
}

#[test]
fn a_file_the_bot_sent_downloads_in_any_kind_old_rows_get_a_card_and_a_missing_file_says_so() {
    use crate::potato::store::{self, FromKind, MsgKind, Message};
    let (rig, k, token) = setup("phone-files");
    let put = |name: &str, bytes: &[u8]| crate::potato::artifacts::put(&rig.root, "nimbus", name, bytes, 5_000).unwrap();
    let video = put("clip.mp4", b"   ftypmp42");
    let doc = put("page.html", b"<script>alert(1)</script>");
    // Any kind comes back as the same bytes; the type is picked from the name, html is never served as a page.
    let r = k.authed(&token, "GET", &format!("/api/bots/nimbus/file/{}?dl=1", video.id), "");
    assert_eq!((r.status, r.content_type.as_str()), (200, "video/mp4"));
    assert!(r.headers.iter().any(|(n, v)| n == "content-disposition" && v.contains("clip.mp4")));
    let has = |n: &str, v: &str| r.headers.iter().any(|(a, b)| a.eq_ignore_ascii_case(n) && b.contains(v));
    assert!(has("x-content-type-options", "nosniff") && has("cache-control", "no-store") && has("content-security-policy", "sandbox"), "{:?}", r.headers);
    let r = k.authed(&token, "GET", &format!("/api/bots/nimbus/file/{}", doc.id), "");
    assert_eq!((r.status, r.content_type.as_str()), (200, "application/octet-stream"));
    // Not signed in, a traversal attempt, another bot's folder, an unknown id, a file deleted from the folder.
    assert_eq!(k.authed("wrong", "GET", &format!("/api/bots/nimbus/file/{}", video.id), "").status, 401);
    for bad in ["..", "..%2F..%2Fsecret", "%2E%2E%2Findex", "a%5Cb", "a-000000000000", "%00"] {
        assert_eq!(k.authed(&token, "GET", &format!("/api/bots/nimbus/file/{bad}"), "").status, 404, "{bad}");
    }
    assert_eq!(k.authed(&token, "GET", &format!("/api/bots/..%2Fnimbus/file/{}", video.id), "").status, 404);
    assert_eq!(k.authed(&token, "GET", &format!("/api/bots/other/file/{}", video.id), "").status, 404);
    // Chat rows: a new card, an older row with only the "Sent a file" text, a name nobody kept, and a card whose file is gone.
    let said = |text: &str, card: Option<store::FileCard>| {
        let mut m = Message::new(6_000, FromKind::Bot, Some("Nimbus"), MsgKind::Text, text);
        m.file = card;
        store::append_message(&rig.root, crate::potato::service_card_tests::DM, m, None).unwrap();
    };
    said("Sent a file: clip.mp4", Some(store::FileCard { id: video.id.clone(), name: video.name.clone(), kind: video.kind, size: video.size }));
    said("Sent a file: CLIP.mp4
the short cut", None);
    said("Sent a file: lost.zip", None);
    let page = put("gone.pdf", b"%PDF-1.4");
    said("Sent a file: gone.pdf", Some(store::FileCard { id: page.id.clone(), name: page.name.clone(), kind: page.kind, size: page.size }));
    std::fs::remove_file(rig.root.join("artifacts").join("nimbus").join(&page.file)).unwrap();
    // A newer clip.mp4 kept after the old row was written is not the file that row sent.
    crate::potato::artifacts::put(&rig.root, "nimbus", "clip.mp4", b"later", 9_000).unwrap();
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    let files: Vec<&Value> = v["messages"].as_array().unwrap().iter().filter(|m| m["text"].as_str().is_some_and(|t| t.starts_with("Sent a file"))).map(|m| &m["file"]).collect();
    assert_eq!(files.len(), 4, "{v}");
    assert_eq!((files[0]["id"].as_str(), files[0]["kind"].as_str()), (Some(video.id.as_str()), Some("other")));
    assert_eq!((files[1]["id"].as_str(), files[1]["size"].as_u64()), (Some(video.id.as_str()), Some(video.size)), "an old row finds the kept file by name");
    assert_eq!((files[2]["gone"].as_bool(), files[2]["name"].as_str()), (Some(true), Some("lost.zip")));
    assert_eq!(files[3]["gone"].as_bool(), Some(true), "the file left the folder");
    assert_eq!(k.authed(&token, "GET", &format!("/api/bots/nimbus/file/{}", page.id), "").status, 404);
    // A link in the folder in place of a kept file is never followed.
    let outside = rig.root.join("secret.txt");
    std::fs::write(&outside, b"secret").unwrap();
    let kept = rig.root.join("artifacts").join("nimbus").join(&video.file);
    std::fs::remove_file(&kept).unwrap();
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&outside, &kept).is_ok();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, &kept).is_ok();
    if linked {
        assert_eq!(k.authed(&token, "GET", &format!("/api/bots/nimbus/file/{}", video.id), "").status, 404, "a link is not served");
    }
}

// ---- cards ---------------------------------------------------------------------------------------------------------

#[test]
fn an_approval_is_answered_allow_once_allow_for_this_job_or_deny() {
    for (word, name) in [("allow_once", "once"), ("allow_job", "job"), ("deny", "deny")] {
        let (rig, k, token) = setup(&format!("phone-approve-{name}"));
        ask(&rig, "a-1");
        let card = one_card(&rig);
        let (status, v) = post(&k, &token, &format!("/api/bots/nimbus/cards/{}/answer", card.id), json!({"answer": word}));
        assert_eq!(status, 200, "{word}: {v}");
        assert_eq!(v["answer"], word);
        assert!(crate::potato::cards::open_cards(&rig.root, "nimbus").is_empty(), "{word} closed the card");
        let again = post(&k, &token, &format!("/api/bots/nimbus/cards/{}/answer", card.id), json!({"answer": word}));
        assert_eq!(again.0, 404, "one answer only");
    }
}

#[test]
fn an_approval_refuses_words_it_does_not_offer_including_always_allow() {
    let (rig, k, token) = setup("phone-approve-bad");
    ask(&rig, "a-1");
    let card = one_card(&rig);
    for bad in ["always", "allow_always", "0", "yes please", "", "ALLOW_ONCE; rm -rf /"] {
        let (status, v) = post(&k, &token, &format!("/api/bots/nimbus/cards/{}/answer", card.id), json!({"answer": bad}));
        assert_eq!(status, 400, "{bad:?}: {v}");
    }
    assert_eq!(cards::open_cards(&rig.root, "nimbus").len(), 1, "still waiting");
    assert_eq!(post(&k, &token, "/api/bots/nimbus/cards/card-ffffffffffff/answer", json!({"answer": "deny"})).0, 404);
}

#[test]
fn a_question_is_answered_with_a_choice_number() {
    let (rig, k, token) = setup("phone-question");
    let card = raise(&rig, new_card(Kind::Question, "Which server?", &["staging", "production"]));
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    assert_eq!(v["cards"][0]["choices"], json!(["staging", "production"]));
    assert_eq!(post(&k, &token, &format!("/api/bots/nimbus/cards/{}/answer", card.id), json!({"answer": "7"})).0, 400);
    let (status, v) = post(&k, &token, &format!("/api/bots/nimbus/cards/{}/answer", card.id), json!({"answer": "1"}));
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["answer"], "choice:1");
}

#[test]
fn a_wake_card_shows_the_notebooks_title_and_never_its_id() {
    let (rig, k, token) = setup("phone-wake-card");
    let ask = cards::WakeAsk { app: "School".into(), todo: "Essay".into(), notebook: Some("lf-1234abcd".into()), notebook_title: Some("College".into()), line_id: Some("m-1".into()), ..Default::default() };
    cards::raise_wake(&rig.root, "nimbus", new_card(Kind::Question, "Do it?", &["Yes", "No", "Other", "Dismiss"]), ask, 1_000).unwrap();
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    assert_eq!(v["cards"][0]["wake"], json!({ "app": "School", "todo": "Essay", "notebook": "College" }));
}

#[test]
fn keep_going_or_stop_is_a_question_the_phone_can_answer() {
    let (rig, k, token) = setup("phone-keep-going");
    let mut new = new_card(Kind::Question, "Your job reached its limit", &["Keep going", "Stop"]);
    new.keep_going = Some("steps".into());
    let card = raise(&rig, new);
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    assert!(v["cards"][0]["keepGoing"].is_string());
    assert_eq!(post(&k, &token, &format!("/api/bots/nimbus/cards/{}/answer", card.id), json!({"answer": "1"})).0, 200);
}

#[test]
fn a_connector_card_cannot_open_pc_settings_from_the_phone() {
    let (rig, k, token) = setup("phone-connector");
    let mut new = new_card(Kind::Question, "Nimbus wants to use GitHub", &["Connect in Settings", "Not now"]);
    new.connector = Some("GitHub".into());
    let card = raise(&rig, new);
    let path = format!("/api/bots/nimbus/cards/{}/answer", card.id);
    let (status, v) = post(&k, &token, &path, json!({"answer": "0"}));
    assert_eq!(status, 403, "{v}");
    assert_eq!(v["error"], "pc_only");
    assert_eq!(cards::open_cards(&rig.root, "nimbus").len(), 1, "still waiting for the PC");
    assert_eq!(post(&k, &token, &path, json!({"answer": "1"})).0, 200, "Not now is fine");
}

#[test]
fn a_sign_in_card_can_only_be_dismissed_and_no_password_is_ever_read() {
    let (rig, k, token) = setup("phone-login");
    let mut new = new_card(Kind::Question, "Nimbus wants to sign in to shop.example.com", &["Sign in", "Take over", "Not now"]);
    new.login = Some("https://shop.example.com".into());
    let card = raise(&rig, new);
    let path = format!("/api/bots/nimbus/cards/{}/answer", card.id);
    for secret_try in [
        json!({"answer": "0", "username": "ren", "password": "hunter2"}),
        json!({"answer": "1", "password": "hunter2"}),
        json!({"answer": "sign_in", "password": "hunter2"}),
    ] {
        let (status, v) = post(&k, &token, &path, secret_try);
        assert!(status == 403 || status == 400, "{status} {v}");
        assert!(!v.to_string().contains("hunter2"));
    }
    assert_eq!(cards::open_cards(&rig.root, "nimbus").len(), 1, "nothing answered it");
    let (status, _) = post(&k, &token, &path, json!({"answer": "2", "password": "hunter2"}));
    assert_eq!(status, 200, "Not now is allowed");
    // The password was never read, so it is nowhere in what the engine kept.
    let all: String = std::fs::read_dir(&rig.root).unwrap().flatten().flat_map(|e| walk(&e.path())).collect();
    assert!(!all.contains("hunter2"), "a password must not reach any file");
    // And the phone's view of the sign-in card says where to sign in.
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    assert!(v["cards"].as_array().unwrap().is_empty());
}

fn walk(path: &std::path::Path) -> Vec<String> {
    if path.is_dir() {
        std::fs::read_dir(path).map(|d| d.flatten().flat_map(|e| walk(&e.path())).collect()).unwrap_or_default()
    } else {
        vec![std::fs::read_to_string(path).unwrap_or_default()]
    }
}

#[test]
fn the_sign_in_card_reaches_the_phone_with_its_origin_and_no_secret_field() {
    let (rig, k, token) = setup("phone-login-view");
    let mut new = new_card(Kind::Question, "Nimbus wants to sign in to shop.example.com", &["Sign in", "Take over", "Not now"]);
    new.login = Some("https://shop.example.com".into());
    raise(&rig, new);
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    assert_eq!(v["cards"][0]["login"], "https://shop.example.com");
    let text = v.to_string().to_lowercase();
    assert!(!text.contains("password\":") && !text.contains("secret"), "{text}");
}

// ---- job, pause, groups ---------------------------------------------------------------------------------------------

#[test]
fn stop_ends_the_job_and_pause_all_then_start_again_toggle_the_hold() {
    let (_rig, k, token) = setup("phone-stop");
    assert_eq!(post(&k, &token, "/api/bots/nimbus/stop", json!({})).0, 200);
    assert_eq!(post(&k, &token, "/api/bots/ghost/stop", json!({})).0, 404);
    assert_eq!(post(&k, &token, "/api/pause-all", json!({})).1["paused"], true);
    assert_eq!(get(&k, &token, "/api/bots").1["paused"], true);
    assert_eq!(get(&k, &token, "/api/me").1["paused"], true);
    assert_eq!(post(&k, &token, "/api/resume-all", json!({})).1["paused"], false);
}

#[test]
fn me_tells_the_phone_which_theme_the_pc_shows() {
    let (_rig, k, token) = setup("phone-theme");
    assert_eq!(get(&k, &token, "/api/me").1["theme"], "dark");
    assert_eq!(get(&k, &token, "/api/me").1["version"], env!("CARGO_PKG_VERSION"));
    *k.env.theme.lock() = "pastel".into();
    assert_eq!(get(&k, &token, "/api/me").1["theme"], "pastel");
}

#[test]
fn groups_are_listed_opened_and_written_to_only_when_the_switch_is_on() {
    let (rig, k, token) = setup("phone-groups");
    rig.svc.add_bot("mochi").ok();
    let room = Room { id: "rabc123def456".into(), name: "Team".into(), bot_ids: vec!["nimbus".into(), "mochi".into()], created_ms: 1, last_ms: 5, unread: 2, ..Default::default() };
    rstore::save_rooms(&rig.root, &[room]).unwrap();

    k.env.groups.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(get(&k, &token, "/api/bots").1["rooms"], json!([]));
    assert_eq!(get(&k, &token, "/api/rooms/rabc123def456").0, 404);
    assert_eq!(post(&k, &token, "/api/rooms/rabc123def456/send", json!({"text": "hi"})).0, 404);

    k.env.groups.store(true, std::sync::atomic::Ordering::SeqCst);
    let (_, v) = get(&k, &token, "/api/bots");
    assert_eq!(v["rooms"][0]["name"], "Team");
    assert_eq!(v["rooms"][0]["bots"], json!(["Nimbus", "Mochi"]));
    assert_eq!(v["rooms"][0]["unread"], 2);
    assert_eq!(v["rooms"][0]["botIds"], json!(["nimbus", "mochi"]));
    assert_eq!(get(&k, &token, "/api/me").1["groups"], true);
    let (status, v) = get(&k, &token, "/api/rooms/rabc123def456");
    assert_eq!(status, 200, "{v}");
    assert!(v["lines"].is_array() && v["work"].is_array() && v["typing"].is_array());
    let (status, v) = post(&k, &token, "/api/rooms/rabc123def456/send", json!({"text": "hello team"}));
    assert_eq!(status, 200, "{v}");
    let (_, v) = get(&k, &token, "/api/rooms/rabc123def456");
    assert!(v["lines"].as_array().unwrap().iter().any(|l| l["text"] == "hello team"));
    assert_eq!(get(&k, &token, "/api/rooms/not-a-room").0, 400);
    assert_eq!(get(&k, &token, "/api/rooms/rffffffffffff").0, 404);
}

#[test]
fn the_engine_missing_is_a_plain_503_not_a_crash() {
    let k = kit("phone-no-engine", None);
    let (_, token) = k.pair();
    let r = k.authed(&token, "GET", "/api/bots", "");
    assert_eq!(r.status, 503);
    assert_eq!(r.body_json()["error"], "not_ready");
}

#[test]
fn opening_a_chat_on_the_phone_can_mark_it_read() {
    let (rig, k, token) = setup("phone-read");
    assert_eq!(post(&k, &token, "/api/bots/nimbus/read", json!({})).0, 200);
    let _ = rig;
}

#[test]
fn a_save_workflow_card_cannot_be_saved_from_the_phone() {
    let (rig, k, token) = setup("phone-wf-save");
    let new = new_card(Kind::Question, "Save this workflow?", &["Save", "Not now"]);
    let card = cards::raise_wf_save(&rig.root, "nimbus", new, cards::WfSave { folder: "tiny".into(), text: "# Tiny".into() }, 1_000).unwrap().card;
    let (_, v) = get(&k, &token, "/api/bots/nimbus");
    assert_eq!(v["cards"][0]["wfSave"]["text"], "# Tiny", "the phone page can tell it is a save card");
    let path = format!("/api/bots/nimbus/cards/{}/answer", card.id);
    let (status, v) = post(&k, &token, &path, json!({"answer": "0"}));
    assert_eq!(status, 403, "{v}");
    assert_eq!(v["error"], "pc_only");
    assert_eq!(cards::open_cards(&rig.root, "nimbus").len(), 1, "still waiting for the PC");
    assert_eq!(post(&k, &token, &path, json!({"answer": "1"})).0, 200, "Not now is fine");
}

#[test]
fn the_phones_try_again_goes_through_the_same_decision_as_the_desktop() {
    let (rig, k, token) = setup("phone-retry");
    let sent = rig.svc.send("nimbus", "pay the bill").unwrap();
    rig.post(vec![json!({"v":1,"type":"error","code":"PROVIDER_LIMIT","steps":3,"conversationId":DM,"inReplyTo":sent.id})]);
    let (status, v) = post(&k, &token, "/api/bots/nimbus/retry", json!({}));
    assert_eq!(status, 200, "{v}");
    assert!(rig.notes().iter().any(|n| n == "Checking what was already done, then going on."), "{:?}", rig.notes());
}

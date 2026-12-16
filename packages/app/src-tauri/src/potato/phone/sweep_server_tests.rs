//! A hand-run server for the phone sweep: the REAL phone web files and the REAL routes over a socket, with a few fake bots.
//! `cargo test --lib sweep_server -- --ignored` with PM_SWEEP_DIR (a folder for the notes it writes) and PM_SWEEP_PORT.
//! It writes `ready.json` (port + pairing codes) and stops when `stop` appears in that folder. Never used by the normal run.

use std::sync::Arc;

use super::gate::{Changes, Ctx};
use super::http::start;
use super::rate::Limiter;
use super::testkit::kit;
use crate::mobile_pairing::Caps;
use crate::potato::cards::{self, Kind};
use crate::potato::service_card_tests::{rig, DM};
use crate::potato::store::{self, FromKind, Message, MsgKind};

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn sweep_server() {
    let dir = std::path::PathBuf::from(std::env::var("PM_SWEEP_DIR").expect("PM_SWEEP_DIR"));
    let port: u16 = std::env::var("PM_SWEEP_PORT").expect("PM_SWEEP_PORT").parse().unwrap();
    let (rig, _fake) = rig("sweep");
    for b in ["mochi", "hoot"] {
        store::add_bot(&rig.root, b, if b == "hoot" { "potato" } else { "fish" }, 1).unwrap();
        store::ensure_brain_dirs(&rig.root, b).unwrap();
    }
    let say = |bot: &str, at: i64, from: FromKind, text: &str| {
        let who = if from == FromKind::You { None } else { Some(bot) };
        store::append_message(&rig.root, &format!("app:dm:{bot}"), Message::new(at, from, who, MsgKind::Text, text), None).unwrap();
    };
    for i in 0..70 {
        say("nimbus", 10_000 + i * 1000, if i % 2 == 0 { FromKind::You } else { FromKind::Bot }, &format!("Line {i}: a short test message about the weather and lunch."));
    }
    for i in 0..230 {
        say("mochi", 1_000 + i, if i % 2 == 0 { FromKind::You } else { FromKind::Bot }, &format!("Old {i}: earlier talk."));
    }
    say("mochi", 5_000, FromKind::You, "Hi Mochi");
    say("mochi", 6_000, FromKind::Bot, "Hello! Here is a **list**:\n\n- one\n- two\n\nAnd `code`.");
    say("hoot", 5_000, FromKind::You, "Are you there?");
    say("hoot", 6_000, FromKind::Bot, "Yes, I am here.");
    let mut files = Vec::new();
    for (name, bytes) in [("clip.mp4", &b"\0\0\0\x18ftypmp42"[..]), ("notes.pdf", b"%PDF-1.4 test"), ("sound.mp3", b"ID3\x03"), ("chart.png", PNG), ("data.zip", b"PK\x03\x04")] {
        let a = crate::potato::artifacts::put(&rig.root, "nimbus", name, bytes, 90_000).unwrap();
        let mut m = Message::new(100_000 + files.len() as i64, FromKind::Bot, Some("nimbus"), MsgKind::Text, &format!("Sent a file: {name}"));
        m.file = Some(store::FileCard { id: a.id.clone(), name: a.name.clone(), kind: a.kind, size: a.size });
        store::append_message(&rig.root, DM, m, None).unwrap();
        files.push(a.id);
    }
    let state = store::state_dir(&rig.root, "nimbus").unwrap();
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("mood.json"), r#"{"mood":"hungry","intensity":2}"#).unwrap();
    cards::raise(&rig.root, "nimbus", cards::New {
        kind: Kind::Question, action: "Which day should I send the weekly report?".into(), why: "You asked for it".into(), choices: vec!["Monday".into(), "Friday".into()], conversation: DM.into(), command_hash: None,
        classes: vec![], keep_going: None, connector: None, login: None, mcp_add: None, vault: None, speaker: "Nimbus".into(), home: None,
    }, 120_000).unwrap();
    let room = crate::potato::rooms::store::Room { id: "rabc123def456".into(), name: "Team".into(), bot_ids: vec!["nimbus".into(), "mochi".into()], created_ms: 1, last_ms: 5, unread: 0, ..Default::default() };
    crate::potato::rooms::store::save_rooms(&rig.root, &[room]).unwrap();

    let k = kit("sweep", Some(rig.svc.clone()));
    let (_hub, _clk, a, _b, space) = crate::spaces::service_tests::pair().await;
    k.env.spaces_on.store(true, std::sync::atomic::Ordering::SeqCst);
    *k.env.spaces.lock() = Some(a.svc.clone());
    for t in ["Welcome to the book club", "Who has read chapter 3?"] {
        crate::spaces::service_tests::say(&a, &space, t).await;
    }
    a.svc.set_observer(super::live::space_observer_for(k.ctx.changes.clone()));
    struct Everyone;
    impl crate::push::hub::DeviceDirectory for Everyone {
        fn device_exists(&self, _: &str) -> bool { true }
        fn device_can_answer(&self, _: &str) -> bool { true }
        fn device_can_watch(&self, _: &str) -> bool { true }
    }
    let vapid = crate::push::vapid::VapidKeys::load_or_create(&dir.join("vapid.json")).unwrap();
    let subs = crate::push::store::SubscriptionStore::load(dir.join("subs.json"), vapid.public_key_b64url());
    *k.env.push.lock() = Some(Arc::new(crate::push::hub::PushHub::new(vapid, subs, Box::new(Everyone))));
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("phone");
    let ctx = Arc::new(Ctx { pairing: k.pairing.clone(), env: k.env.clone(), limiter: Limiter::default(), changes: k.ctx.changes.clone(), assets: Some(assets), sign_in: Default::default() });
    let server = start("127.0.0.1".parse().unwrap(), port, ctx).expect("bind");
    // Only the newest code works, so a code is minted whenever a `mint` file appears (the file is removed, `code.txt` written).
    std::fs::write(dir.join("ready.json"), serde_json::json!({ "port": port, "files": files }).to_string()).unwrap();
    while !dir.join("stop").exists() {
        if dir.join("mint").exists() {
            let _ = std::fs::remove_file(dir.join("mint"));
            let code = k.pairing.lock().mint_phone_code(format!("http://127.0.0.1:{port}"), Caps::all(), None).unwrap().code;
            std::fs::write(dir.join("code.txt"), code).unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    server.stop();
}

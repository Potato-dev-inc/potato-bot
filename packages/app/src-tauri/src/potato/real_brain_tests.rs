//! The engine with the REAL launcher, the REAL bundled brain (`resources/potato-brain/brain.mjs`) and the REAL
//! bridge gate: the node process starts, says hello and polls the gate. Every other test uses a fake launcher or
//! the fake brain, and the fake brain is started from a plain path; the real app is handed its resource folder
//! by Tauri, and on Windows that path is the canonical `\\?\C:\...` form. Node cannot run a script named like
//! that (it dies at once with `EISDIR ... lstat 'C:'`), so before the fix the brain of a Windows dev build or
//! installed app crashed five times in 18 seconds and stopped with "Press Start again" and no reason.
//!
//! No model is asked: the test only starts the brain and waits for `hello`, so there is no network and no key.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::auth::Brains;
use super::service::*;
use super::service_tests::{FakeHost, KEY};
use super::sidecar::{Launcher, NodeState, RealLauncher};
use super::store::{self, MsgKind};

fn real_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A placeholder written by `scripts/ensure-tauri-resources.mjs` so the app compiles without the real bundle.
fn is_stub(brain: &Path) -> bool {
    std::fs::read_to_string(brain).map(|text| text.contains("potato-brain stub")).unwrap_or(true)
}

/// The generated brain folder of this source tree, built on the spot when it is missing. `None` (with a
/// printed reason) when it cannot be built here, e.g. no `esbuild` installed.
fn bundled_brain() -> Option<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = manifest.join("resources").join("potato-brain");
    if !dir.join("brain.mjs").is_file() || is_stub(&dir.join("brain.mjs")) {
        let script = manifest.join("..").join("..").join("..").join("scripts").join("bundle-potato-brain.mjs");
        let built = std::process::Command::new("node").arg(&script).status().map(|s| s.success()).unwrap_or(false);
        if !built || !dir.join("brain.mjs").is_file() || is_stub(&dir.join("brain.mjs")) {
            eprintln!("skipped: resources/potato-brain/brain.mjs is not built (node scripts/bundle-potato-brain.mjs)");
            return None;
        }
    }
    Some(dir)
}

/// A service on a temp folder with a bot called `mochi`, the real launcher, and the real gate's listener.
struct Live {
    svc: Arc<Service>,
    host: Arc<FakeHost>,
    root: PathBuf,
}

fn live(name: &str, resources: PathBuf) -> Option<Live> {
    if !matches!(RealLauncher::new().node(), NodeState::Ready { .. }) {
        eprintln!("skipped: no Node 20+ on the path");
        return None;
    }
    let root = std::env::temp_dir().join(format!("pm-potato-real-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("potato");
    let host = Arc::new(FakeHost {
        now: AtomicI64::new(real_ms()),
        secrets: Mutex::new(HashMap::from([(SECRET_DEEPSEEK.to_string(), KEY.to_string())])),
        changes: Mutex::new(Vec::new()),
        resources: Mutex::new(Some(resources)),
        url: Mutex::new(None),
    });
    let brains = Arc::new(Brains::new());
    brains.set_enabled(true);
    let svc = Service::new(data.clone(), host.clone(), Arc::new(RealLauncher::new()), brains.clone());
    store::add_bot(&data, "mochi", "fish", 1).unwrap();
    let addr = crate::bridge::spawn_potato_listener(brains, svc.clone());
    *host.url.lock() = Some(format!("http://{addr}"));
    Some(Live { svc, host, root })
}

impl Live {
    fn state(&self) -> BrainState {
        self.svc.state().unwrap().bots.iter().find(|b| b.id == "mochi").unwrap().brain_state
    }

    /// Runs the supervisor (the app's own thread does this every half second) until `done` or the time is up.
    fn run_until(&self, limit: Duration, done: impl Fn(&Live) -> bool) -> bool {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            self.host.now.store(real_ms(), Ordering::SeqCst);
            self.svc.tick();
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    fn notes(&self) -> Vec<String> {
        self.svc.messages("mochi", 100).unwrap().into_iter().filter(|m| m.kind == MsgKind::Note).map(|m| m.text).collect()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.svc.stop_all(Duration::ZERO);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_real_brain_starts_from_the_path_tauri_gives_the_app() {
    let Some(plain) = bundled_brain() else { return };
    // What `app.path().resolve("resources/potato-brain", Resource)` returns on Windows: canonical, so `\\?\C:\...`.
    let handed = std::fs::canonicalize(&plain).unwrap();
    let Some(rig) = live("verbatim", handed.clone()) else { return };
    rig.svc.start_bot("mochi").unwrap();
    let ready = rig.run_until(Duration::from_secs(25), |r| r.state() == BrainState::Ready || r.state() == BrainState::Stopped);
    let log = rig.svc.log_lines("mochi");
    assert!(ready && rig.state() == BrainState::Ready, "the brain never said hello from {handed:?}; state {:?}; notes {:?}; log {log:?}", rig.state(), rig.notes());
    assert!(log.iter().any(|l| l.contains("ready")), "{log:?}");
}

#[test]
fn the_real_brain_starts_from_a_plain_path_too() {
    let Some(plain) = bundled_brain() else { return };
    let Some(rig) = live("plain", plain) else { return };
    rig.svc.start_bot("mochi").unwrap();
    assert!(rig.run_until(Duration::from_secs(25), |r| r.state() == BrainState::Ready), "state {:?}; log {:?}", rig.state(), rig.svc.log_lines("mochi"));
}

/// The backup brain takes over after a step already ran: the real brain program must get the careful note under the
/// same id, with what was asked as unfinished history, and answer once.
/// The DeepSeek address override is one variable for the whole test process.
static DEEPSEEK_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn a_backup_brain_on_the_real_channel_goes_on_after_a_step_that_ran() {
    use super::fake_http::{serve, Reply};
    let Some(plain) = bundled_brain() else { return };
    let _env = DEEPSEEK_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let calls = Arc::new(AtomicI64::new(0));
    let counted = calls.clone();
    let main = serve(move |_| match counted.fetch_add(1, Ordering::SeqCst) {
        0 => Reply::json(200, r#"{"choices":[{"message":{"content":"","tool_calls":[{"id":"c1","type":"function","function":{"name":"list_files","arguments":"{}"}}]}}]}"#),
        _ => Reply::json(429, "{}"),
    });
    let backup = serve(|_| Reply::json(200, r#"{"choices":[{"message":{"content":"all done"}}]}"#));
    // Read by the DeepSeek brain's environment in debug builds only; no other test sends a DeepSeek request.
    std::env::set_var("FISHD_DEEPSEEK_BASE_URL", backup.base());
    let Some(rig) = live("backup", plain) else { return };
    rig.host.secrets.lock().insert(super::service::SECRET_PROVIDER.to_string(), KEY.to_string());
    let custom = store::CustomProvider { base_url: format!("{}/v1", main.base()), model: "m".into() };
    rig.svc.set_settings(store::Settings { brain: store::BrainKind::Custom, custom, fallbacks: vec![store::BrainKind::Deepseek], ..Default::default() }).unwrap();
    rig.svc.send("mochi", "pay the bill").unwrap();
    let answered = rig.run_until(Duration::from_secs(40), |r| r.svc.messages("mochi", 100).unwrap().iter().any(|m| m.text == "all done"));
    std::env::remove_var("FISHD_DEEPSEEK_BASE_URL");
    assert!(answered, "notes {:?}; log {:?}; main {} backup {:?}", rig.notes(), rig.svc.log_lines("mochi"), main.requests().len(), backup.requests().iter().map(|r| r.body.chars().rev().take(1500).collect::<String>().chars().rev().collect::<String>()).collect::<Vec<_>>());
    let asked = backup.requests().pop().unwrap().body;
    let body: serde_json::Value = serde_json::from_str(&asked).unwrap();
    let last = body["messages"].as_array().unwrap().iter().rfind(|m| m["role"] == "user").unwrap()["content"].to_string();
    assert!(last.contains("continue") && last.contains("already ran 1 step") && last.contains("pay the bill"), "{last}");
    assert_eq!(rig.svc.messages("mochi", 100).unwrap().iter().filter(|m| m.text == "all done").count(), 1);
}

#[test]
fn after_a_switch_the_failed_lines_stay_retryable_and_are_not_told_as_handled() {
    use super::fake_http::{serve, Reply};
    let Some(plain) = bundled_brain() else { return };
    let _env = DEEPSEEK_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let main = serve(|_| Reply::json(401, "{}"));
    let other = serve(|_| Reply::json(200, r#"{"choices":[{"message":{"content":"all done"}}]}"#));
    std::env::set_var("FISHD_DEEPSEEK_BASE_URL", other.base());
    let Some(rig) = live("switched", plain) else { return };
    rig.host.secrets.lock().insert(super::service::SECRET_PROVIDER.to_string(), KEY.to_string());
    let custom = store::CustomProvider { base_url: format!("{}/v1", main.base()), model: "m".into() };
    let settings = store::Settings { brain: store::BrainKind::Custom, custom, ..Default::default() };
    rig.svc.set_settings(settings.clone()).unwrap();
    for (words, failed) in [("zzq first", 1), ("zz5 stuck", 2)] {
        rig.svc.send("mochi", words).unwrap();
        assert!(rig.run_until(Duration::from_secs(40), |r| r.notes().len() >= failed), "{:?}", rig.notes());
    }
    rig.svc.set_settings(store::Settings { brain: store::BrainKind::Deepseek, ..settings }).unwrap();
    let card = |r: &Live| r.svc.state().unwrap().bots.iter().find(|b| b.id == "mochi").unwrap().last_error.clone();
    assert!(rig.run_until(Duration::from_secs(20), |r| card(r).as_deref() == Some("unanswered")), "{:?}", card(&rig));
    rig.svc.retry("mochi").unwrap();
    let answered = rig.run_until(Duration::from_secs(40), |r| r.svc.messages("mochi", 100).unwrap().iter().any(|m| m.text == "all done"));
    std::env::remove_var("FISHD_DEEPSEEK_BASE_URL");
    assert!(answered, "{:?} {:?}", rig.notes(), rig.svc.log_lines("mochi"));
    let asked = other.requests().pop().unwrap().body;
    assert!(asked.contains("zzq first") && asked.contains("zz5 stuck") && !asked.contains("already handled"), "{asked}");
}

//! The whole web lend on the real parts, off the main screen: the lab Electron app (folder in `LEND_WEB_LAB_APP`, x=-1800), the real hub and filter, the real guest relay
//! program and the real page tool in lend mode (the last two run by the host's Python instead of inside the computer, over the same pipe
//! lines and the same TCP port). Run by hand: `cargo test --lib live_proof -- --ignored --nocapture`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::filter::Page;
use super::launch::{restart_normally, restart_with_port, Detected, Kind, LaunchOs};
use super::launch_win::RealLaunch;
use super::proxy::{Hub, LendWeb, LocalLink};
use crate::potato::sandbox::wsl::{Pipe, WslError};

/// The guest relay, run by the host's Python with stdin/stdout as the pipe.
struct RelayPipe {
    child: Child,
    lines: Receiver<String>,
}

impl Pipe for RelayPipe {
    fn send(&mut self, line: &str) -> Result<(), WslError> {
        let stdin = self.child.stdin.as_mut().ok_or_else(|| WslError::Start("closed".into()))?;
        writeln!(stdin, "{line}").and_then(|_| stdin.flush()).map_err(|e| WslError::Start(e.to_string()))
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        match self.lines.recv_timeout(timeout) {
            Ok(l) => Ok(Some(l)),
            Err(RecvTimeoutError::Timeout) => Err(WslError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Ok(None),
        }
    }
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    fn stop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
    }
}

const DRIVER: &str = r#"
import importlib.machinery, importlib.util, os, sys, threading
loader = importlib.machinery.SourceFileLoader("relay", sys.argv[1])
spec = importlib.util.spec_from_loader("relay", loader)
mod = importlib.util.module_from_spec(spec)
loader.exec_module(mod)
sys.stdout.reconfigure(newline="\n")
relay = mod.Relay(sys.stdout, port=int(sys.argv[2]))
relay.bind()
relay.send({"t": "ready"})
threading.Thread(target=relay.accept_loop, daemon=True).start()
relay.read_loop(sys.stdin, lambda: os._exit(0))
"#;

fn guest(rel: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../potato-sandbox/guest").join(rel).canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_string()
}

/// One call of the page tool in lend mode: the token on stdin, the relay's port in the environment. Returns what it printed.
fn page_tool(relay_port: u16, token: &str, args: &[String]) -> String {
    let mut child = Command::new("python")
        .args(["-I", &guest("page-browser/pm-sbx-page-browser")])
        .args(args)
        .env("PM_SBX_LEND", "1")
        .env("PM_SBX_CDP_PORT", relay_port.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python runs the page tool");
    writeln!(child.stdin.as_mut().unwrap(), "{token}").unwrap();
    // stdin stays open until the tool is done (it exits when it is closed)
    child.wait_with_output_timeout(Duration::from_secs(60))
}

trait WaitOut {
    fn wait_with_output_timeout(self, limit: Duration) -> String;
}

impl WaitOut for Child {
    fn wait_with_output_timeout(mut self, limit: Duration) -> String {
        let mut stdout = self.stdout.take().unwrap();
        let mut stderr = self.stderr.take().unwrap();
        let (tx, rx) = channel();
        let t2 = tx.clone();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = std::io::Read::read_to_string(&mut stdout, &mut s);
            let _ = tx.send(("out", s));
        });
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = std::io::Read::read_to_string(&mut stderr, &mut s);
            let _ = t2.send(("err", s));
        });
        let mut out = String::new();
        let mut err = String::new();
        let start = std::time::Instant::now();
        while out.is_empty() && start.elapsed() < limit {
            if let Ok((which, s)) = rx.recv_timeout(Duration::from_millis(200)) {
                if which == "out" {
                    out = s;
                } else {
                    err = s;
                }
            }
        }
        let _ = self.kill();
        if !err.trim().is_empty() {
            println!("page tool stderr: {}", err.trim());
        }
        out
    }
}

fn last_json(text: &str) -> Value {
    text.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok()).unwrap_or(Value::Null)
}

#[test]
#[ignore = "starts the lab Electron app at x=-1800 and runs the real relay and page tool"]
fn live_proof_of_a_web_lend_end_to_end() {
    let app = &std::env::var("LEND_WEB_LAB_APP").expect("LEND_WEB_LAB_APP: folder of the lab app");
    let exe = format!(r"{app}\node_modules\electron\dist\electron.exe");
    let os = RealLaunch;
    let first = Command::new(&exe).arg(app).current_dir(app).spawn().expect("lab app starts");
    let detected = Detected { kind: Kind::Electron, pid: first.id(), exe: exe.clone(), args: format!("\"{app}\""), squirrel: None };
    let mut hwnd = 0;
    for _ in 0..50 {
        if let Some((h, _)) = os.find_window(&exe) {
            hwnd = h;
            break;
        }
        os.sleep(200);
    }
    assert_ne!(hwnd, 0, "the lab window showed");
    let orig = os.rect(hwnd).unwrap();
    assert!(orig.x < 0, "the lab app must sit off the main screen: {orig:?}");
    let r = restart_with_port(&os, &LocalLink, &detected, orig, hwnd).expect("restart with a door");
    println!("LIVE app restarted with its door on port {} (pid {}), {} page(s)", r.port, r.pid, r.pages.len());

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prove(&r.pages, r.port)));

    // Stop what this test started, by its own pids only.
    let now = os.rect(r.hwnd);
    let ended = restart_normally(&os, &detected, r.pid, now);
    let (_, pid) = os.find_window(&exe).unwrap_or((0, 0));
    if pid != 0 {
        os.close_windows(&os.tree(pid));
        os.sleep(1500);
        os.kill(&os.tree(pid).into_iter().map(|p| (p, os.stamp(p))).collect::<Vec<_>>());
    }
    println!("cleanup: {ended:?}");
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

fn prove(pages: &[Page], door: u16) {
    let hub = Arc::new(Hub::new(Arc::new(LocalLink), Box::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0))));
    hub.add_lend("L1", LendWeb { app_port: door, pages: pages.iter().take(1).cloned().collect(), person_holds: Arc::new(|| false) });

    // the relay, over the host's Python, on a free port
    let relay_port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child = Command::new("python")
        .args(["-I", "-c", DRIVER, &guest("control/pm-sbx-cdp-relay"), &relay_port.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("python runs the relay");
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line.trim_end().to_string());
        }
    });
    hub.start(Box::new(RelayPipe { child, lines: rx }));
    assert!(hub.wait_ready(Duration::from_secs(10)), "the relay said ready");
    println!("LIVE relay listens on 127.0.0.1:{relay_port}, door of the app on {door}");

    let run = |label: &str, args: &[String]| -> Value {
        let token = hub.mint("L1", "proofbot").expect("a token");
        let out = page_tool(relay_port, &token, args);
        let v = last_json(&out);
        println!("LIVE {label}: ok={} {}", v["ok"], v.to_string().chars().take(600).collect::<String>());
        println!("LIVE journal so far: {:?}", hub.journal("L1"));
        v
    };
    let snapshot_args = crate::potato::sandbox::browser::snapshot_args();
    let first = run("snapshot 1", &snapshot_args);
    assert_eq!(first["ok"], true, "{first}");
    let tree = first.to_string();
    assert!(tree.contains("Press me") && tree.contains("Idle"), "the snapshot sees the button and the status: {tree}");
    let reference = first["elements"].as_array().unwrap().iter().find(|e| e["name"] == "Press me").and_then(|e| e["ref"].as_str()).expect("a ref for the button").to_string();
    println!("LIVE button ref: {reference}");

    let act = crate::potato::sandbox::browser::act_args(&[json!({ "kind": "click", "ref": reference })]).unwrap();
    let clicked = run("click", &act);
    assert_eq!(clicked["ok"], true, "{clicked}");
    let after = run("snapshot 2", &snapshot_args);
    assert!(after.to_string().contains("Clicked 1 times"), "the click reached the page: {after}");
    let journal = hub.journal("L1");
    println!("LIVE journal: {journal:?}");
    assert!(journal.iter().any(|l| l.starts_with("clicked")), "a clicked line: {journal:?}");
    // typing into the note box works; the password box is refused by the page tool itself
    let element = |from: &Value, name: &str| from["elements"].as_array().unwrap().iter().find(|e| e["name"] == name).and_then(|e| e["ref"].as_str()).unwrap().to_string();
    let typed = run("fill note", &crate::potato::sandbox::browser::act_args(&[json!({ "kind": "fill", "ref": element(&after, "Note"), "text": "hello fake note" })]).unwrap());
    assert_eq!(typed["ok"], true, "{typed}");
    let refused = run("fill password", &crate::potato::sandbox::browser::act_args(&[json!({ "kind": "fill", "ref": element(&typed, "Secret"), "text": "fake-secret" })]).unwrap());
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(refused.to_string().contains("password box"), "{refused}");
    let journal = hub.journal("L1");
    println!("LIVE journal at the end: {journal:?}");
    // (a fill runs as a script in the page, so it leaves no journal line; the click does)
    assert!(journal.iter().any(|l| l.starts_with("clicked")), "{journal:?}");
    assert!(!journal.iter().any(|l| l.contains("fake-secret")), "no typed text in the journal");
    hub.shutdown();
}

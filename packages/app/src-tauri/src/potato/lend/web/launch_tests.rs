//! The restart flow against a fake Windows and a fake app door: detection by kind, quit, relaunch, putting the window back, the Node check.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{json, Value};

use super::filter::Page;
use super::launch::*;
use super::proxy::{AppLink, AppSocket, Recv};
use crate::potato::lend::Rect;

// ---- detection ----

#[derive(Default)]
pub(super) struct FakeProbe {
    pub exe: HashMap<u32, String>,
    pub cmd: HashMap<u32, String>,
    pub kids: HashMap<u32, Vec<u32>>,
    pub names: HashMap<u32, String>,
    pub files: HashSet<String>,
    /// This app and its ancestors (own first).
    pub own: Vec<u32>,
}

impl Probe for FakeProbe {
    fn exe_path(&self, pid: u32) -> Option<String> {
        self.exe.get(&pid).cloned()
    }
    fn cmdline(&self, pid: u32) -> Option<String> {
        self.cmd.get(&pid).cloned()
    }
    fn children(&self, pid: u32) -> Vec<u32> {
        self.kids.get(&pid).cloned().unwrap_or_default()
    }
    fn own_pids(&self) -> Vec<u32> {
        self.own.clone()
    }
    fn exe_name_of(&self, pid: u32) -> Option<String> {
        self.names.get(&pid).cloned()
    }
    fn file_exists(&self, path: &str) -> bool {
        self.files.contains(path)
    }
}

#[test]
fn a_folder_with_an_asar_is_electron_and_a_webview2_child_is_webview2_and_the_rest_is_neither() {
    let mut p = FakeProbe::default();
    p.exe.insert(1, r"C:\Apps\Chatty\chatty.exe".into());
    p.files.insert(r"C:\Apps\Chatty\resources\app.asar".into());
    let d = detect(&p, 1).unwrap();
    assert_eq!(d.kind, Kind::Electron);
    assert_eq!(d.squirrel, None);

    p.exe.insert(2, r"C:\Apps\Native\native.exe".into());
    p.kids.insert(2, vec![3]);
    p.names.insert(3, "MSEdgeWebView2.exe".into());
    assert_eq!(detect(&p, 2).unwrap().kind, Kind::WebView2);

    p.exe.insert(4, r"C:\Windows\notepad.exe".into());
    assert_eq!(detect(&p, 4), None);
    assert_eq!(detect(&p, 99), None);
}

#[test]
fn a_squirrel_install_is_started_through_update_exe_and_an_old_debug_switch_is_dropped() {
    let mut p = FakeProbe::default();
    p.exe.insert(1, r"C:\Users\a\AppData\Local\Chatty\app-1.2.3\chatty.exe".into());
    p.cmd.insert(1, r#""C:\Users\a\AppData\Local\Chatty\app-1.2.3\chatty.exe" --remote-debugging-port=9999 --inspect-brk=5858 --remote-allow-origins=* --flag"#.into());
    p.files.insert(r"C:\Users\a\AppData\Local\Chatty\app-1.2.3\resources\app.asar".into());
    p.files.insert(r"C:\Users\a\AppData\Local\Chatty\Update.exe".into());
    let d = detect(&p, 1).unwrap();
    assert_eq!(d.squirrel.as_deref(), Some(r"C:\Users\a\AppData\Local\Chatty\Update.exe"));
    assert_eq!(d.args, "--flag");
    let plan = debug_plan(&d, 9301);
    assert!(plan.exe.ends_with("Update.exe"));
    assert!(plan.args.contains("--processStart \"chatty.exe\""));
    assert!(plan.args.contains("--remote-debugging-port=9301"));
    assert!(plan.args.contains("CalculateNativeWinOcclusion"));
    assert!(!plan.args.contains("9999") && !plan.args.contains("inspect") && !plan.args.contains("allow-origins"));
}

#[test]
fn the_door_is_on_loopback_switches_for_electron_and_the_child_environment_for_webview2() {
    let electron = Detected { kind: Kind::Electron, pid: 1, exe: r"C:\A\a.exe".into(), args: "--x".into(), squirrel: None };
    let plan = debug_plan(&electron, 9400);
    assert_eq!(plan.exe, r"C:\A\a.exe");
    assert!(plan.args.starts_with("--x --remote-debugging-port=9400"));
    for flag in ANTI_THROTTLE {
        assert!(plan.args.contains(flag));
    }
    assert!(plan.env.is_empty());
    let web = Detected { kind: Kind::WebView2, ..electron.clone() };
    let plan = debug_plan(&web, 9400);
    assert_eq!(plan.args, "--x");
    assert_eq!(plan.env[0].0, "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    assert!(plan.env[0].1.contains("--remote-debugging-port=9400"));
    // the plain start is what it was before
    assert_eq!(plain_plan(&electron).args, "--x");
    assert!(plain_plan(&electron).env.is_empty());
}

#[test]
fn a_command_line_splits_with_or_without_quotes() {
    assert_eq!(split_cmdline(r#""C:\a b\x.exe" --k v"#), (r"C:\a b\x.exe".into(), "--k v".into()));
    assert_eq!(split_cmdline(r"C:\x.exe --k"), (r"C:\x.exe".into(), "--k".into()));
    assert_eq!(split_cmdline(r"C:\x.exe"), (r"C:\x.exe".into(), String::new()));
}

// ---- the flow ----

#[derive(Default)]
pub(super) struct OsState {
    pub alive: HashSet<u32>,
    pub kids: Vec<u32>,
    pub killed: Vec<u32>,
    /// Creation stamps that differ from the default (pid * 10), to play a reused process id.
    pub stamps: HashMap<u32, u64>,
    /// These ids are taken by another program as soon as the close is asked for.
    pub reuse_on_close: Vec<u32>,
    pub own: Vec<u32>,
    pub closed: Vec<u32>,
    pub launched: Vec<Plan>,
    pub ignores_close: bool,
    pub ignores_kill: bool,
    pub launch_fails: bool,
    pub window: Option<(isize, u32)>,
    pub rect: Option<Rect>,
    pub placed: Vec<Rect>,
    pub obeys_place: bool,
    pub foreground: isize,
    pub focus_stolen: bool,
}

pub(super) struct FakeOs {
    pub s: Mutex<OsState>,
    clock: AtomicU64,
}

impl FakeOs {
    pub(super) fn new(s: OsState) -> FakeOs {
        FakeOs { s: Mutex::new(s), clock: AtomicU64::new(0) }
    }
}

impl LaunchOs for FakeOs {
    fn tree(&self, pid: u32) -> Vec<u32> {
        let s = self.s.lock();
        let mut t = vec![pid];
        // a number that another program took over (a changed creation time) is not this app's child
        t.extend(s.kids.iter().copied().filter(|k| s.alive.contains(k) && !s.stamps.contains_key(k)));
        t
    }
    fn alive(&self, pid: u32) -> bool {
        self.s.lock().alive.contains(&pid)
    }
    fn stamp(&self, pid: u32) -> u64 {
        self.s.lock().stamps.get(&pid).copied().unwrap_or(u64::from(pid) * 10)
    }
    fn own_pids(&self) -> Vec<u32> {
        self.s.lock().own.clone()
    }
    fn close_windows(&self, pids: &[u32]) {
        let mut s = self.s.lock();
        s.closed.extend_from_slice(pids);
        for p in s.reuse_on_close.clone() {
            s.stamps.insert(p, 777);
        }
        if !s.ignores_close {
            for p in pids {
                s.alive.remove(p);
            }
        }
    }
    fn kill(&self, procs: &[(u32, u64)]) {
        let mut s = self.s.lock();
        for (p, stamp) in procs {
            // like the real one: only the process that still has the recorded creation time
            if s.stamps.get(p).copied().unwrap_or(u64::from(*p) * 10) != *stamp {
                continue;
            }
            s.killed.push(*p);
            if !s.ignores_kill {
                s.alive.remove(p);
            }
        }
    }
    fn free_port(&self) -> Option<u16> {
        Some(9411)
    }
    fn launch(&self, plan: &Plan) -> Result<u32, String> {
        let mut s = self.s.lock();
        s.launched.push(plan.clone());
        if s.launch_fails {
            return Err("no".into());
        }
        s.alive.insert(500);
        if s.focus_stolen {
            s.foreground = 777;
        }
        Ok(500)
    }
    fn find_window(&self, _exe: &str) -> Option<(isize, u32)> {
        let s = self.s.lock();
        s.window
    }
    fn rect(&self, _hwnd: isize) -> Option<Rect> {
        self.s.lock().rect
    }
    fn place(&self, _hwnd: isize, rect: Rect) -> bool {
        let mut s = self.s.lock();
        s.placed.push(rect);
        if s.obeys_place {
            s.rect = Some(rect);
        }
        true
    }
    fn foreground(&self) -> isize {
        self.s.lock().foreground
    }
    fn sleep(&self, ms: u64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }
}

struct FakeLink {
    pages: Mutex<Vec<Page>>,
    /// Pages show after this many polls.
    after: AtomicU64,
    polls: AtomicU64,
}

impl AppLink for FakeLink {
    fn connect(&self, _port: u16) -> Result<Box<dyn AppSocket>, String> {
        Err("not used".into())
    }
    fn pages(&self, _port: u16) -> Result<Vec<Page>, String> {
        if self.polls.fetch_add(1, Ordering::SeqCst) < self.after.load(Ordering::SeqCst) {
            return Err("refused".into());
        }
        Ok(self.pages.lock().clone())
    }
}

pub(super) fn page() -> Page {
    Page { id: "P1".into(), title: "Lab".into(), url: "file:///lab".into() }
}

pub(super) fn detected() -> Detected {
    Detected { kind: Kind::Electron, pid: 10, exe: r"C:\A\a.exe".into(), args: String::new(), squirrel: None }
}

pub(super) fn running() -> OsState {
    OsState { alive: HashSet::from([10, 11]), kids: vec![11], window: Some((42, 500)), obeys_place: false, foreground: 5, ..Default::default() }
}

pub(super) const WAS: Rect = Rect { x: -1920, y: 40, w: 700, h: 500 };

#[test]
fn it_quits_the_apps_own_tree_relaunches_with_the_door_and_puts_the_window_back() {
    let os = FakeOs::new(OsState { rect: Some(Rect { x: 10, y: 10, w: 700, h: 500 }), obeys_place: true, ..running() });
    let link = FakeLink { pages: Mutex::new(vec![page()]), after: AtomicU64::new(3), polls: AtomicU64::new(0) };
    let r = restart_with_port(&os, &link, &detected(), WAS, 42).unwrap();
    assert_eq!(r.port, 9411);
    assert_eq!(r.pages, vec![page()]);
    assert!(r.placed);
    assert!(!r.foreground_changed);
    let s = os.s.lock();
    assert_eq!(s.closed, vec![10, 11], "WM_CLOSE went to the tree only");
    assert!(s.killed.is_empty(), "a polite close was enough");
    assert!(s.launched[0].args.contains("--remote-debugging-port=9411"));
    assert_eq!(s.rect, Some(WAS));
}

#[test]
fn a_tray_app_that_only_hides_is_ended_by_pid_and_nothing_else() {
    let os = FakeOs::new(OsState { ignores_close: true, rect: Some(WAS), ..running() });
    let link = FakeLink { pages: Mutex::new(vec![page()]), after: AtomicU64::new(0), polls: AtomicU64::new(0) };
    restart_with_port(&os, &link, &detected(), WAS, 42).unwrap();
    let s = os.s.lock();
    assert_eq!(s.killed, vec![10, 11]);
}

#[test]
fn an_app_that_will_not_close_fails_before_anything_is_started() {
    let os = FakeOs::new(OsState { ignores_close: true, ignores_kill: true, rect: Some(WAS), ..running() });
    let link = FakeLink { pages: Mutex::new(vec![]), after: AtomicU64::new(0), polls: AtomicU64::new(0) };
    let f = restart_with_port(&os, &link, &detected(), WAS, 42).unwrap_err();
    assert_eq!(f.code, "CLOSE_FAILED");
    assert_eq!(f.hwnd, Some(42), "the window is still there, so a picture lend is possible");
    assert!(os.s.lock().launched.is_empty());
}

#[test]
fn an_app_with_no_door_falls_back_to_a_picture_with_its_window() {
    let os = FakeOs::new(OsState { rect: Some(WAS), ..running() });
    let link = FakeLink { pages: Mutex::new(vec![]), after: AtomicU64::new(0), polls: AtomicU64::new(0) };
    let f = restart_with_port(&os, &link, &detected(), WAS, 42).unwrap_err();
    assert_eq!(f.code, "NO_DEBUG_PORT");
    assert_eq!(f.hwnd, Some(42));
}

#[test]
fn when_the_start_fails_the_app_is_started_once_more_the_plain_way() {
    let os = FakeOs::new(OsState { launch_fails: true, ..running() });
    let link = FakeLink { pages: Mutex::new(vec![]), after: AtomicU64::new(0), polls: AtomicU64::new(0) };
    let f = restart_with_port(&os, &link, &detected(), WAS, 42).unwrap_err();
    assert_eq!(f.code, "LAUNCH_FAILED");
    let s = os.s.lock();
    assert_eq!(s.launched.len(), 2);
    assert!(!s.launched[1].args.contains("remote-debugging"));
}

#[test]
fn a_window_that_ignores_the_position_is_reported_as_not_placed_and_a_focus_change_is_noticed() {
    let os = FakeOs::new(OsState { rect: Some(Rect { x: 0, y: 0, w: 1, h: 1 }), obeys_place: false, focus_stolen: true, ..running() });
    let link = FakeLink { pages: Mutex::new(vec![page()]), after: AtomicU64::new(0), polls: AtomicU64::new(0) };
    let r = restart_with_port(&os, &link, &detected(), WAS, 42).unwrap();
    assert!(!r.placed);
    assert!(r.foreground_changed);
}

#[test]
fn a_minimized_parking_spot_is_never_a_place_to_put_the_window_back() {
    assert!(!usable_rect(Rect { x: -32000, y: -32000, w: 160, h: 28 }));
    assert!(!usable_rect(Rect { x: 0, y: 0, w: 0, h: 0 }));
    assert!(usable_rect(WAS));
}

#[test]
fn restart_normally_starts_it_plain_and_does_nothing_when_it_is_not_running() {
    let os = FakeOs::new(OsState { rect: Some(WAS), obeys_place: true, window: Some((42, 500)), ..running() });
    assert_eq!(restart_normally(&os, &detected(), 10, Some(WAS)), Ok(true));
    {
        let s = os.s.lock();
        assert!(!s.launched[0].args.contains("remote-debugging"));
        assert_eq!(s.placed, vec![WAS]);
    }
    let gone = FakeOs::new(OsState::default());
    assert_eq!(restart_normally(&gone, &detected(), 10, None), Ok(false));
    assert!(gone.s.lock().launched.is_empty());
}

// ---- the Node check ----

/// An app that has these execution contexts and answers the probe with the given values (None: the context is gone).
pub(super) struct NodeApp {
    pub contexts: Vec<(i64, Option<bool>)>,
}

struct NodeSocket {
    contexts: Vec<(i64, Option<bool>)>,
    out: VecDeque<String>,
}

impl AppLink for NodeApp {
    fn connect(&self, _port: u16) -> Result<Box<dyn AppSocket>, String> {
        Ok(Box::new(NodeSocket { contexts: self.contexts.clone(), out: VecDeque::new() }))
    }
    fn pages(&self, _port: u16) -> Result<Vec<Page>, String> {
        Ok(vec![page()])
    }
}

impl AppSocket for NodeSocket {
    fn send(&mut self, text: &str) -> Result<(), String> {
        let m: Value = serde_json::from_str(text).unwrap();
        let id = m["id"].clone();
        match m["method"].as_str().unwrap() {
            "Target.attachToTarget" => self.out.push_back(json!({ "id": id, "result": { "sessionId": "S" } }).to_string()),
            "Runtime.enable" => {
                self.out.push_back(json!({ "id": id, "result": {} }).to_string());
                for (c, _) in &self.contexts {
                    self.out.push_back(json!({ "method": "Runtime.executionContextCreated", "sessionId": "S", "params": { "context": { "id": c } } }).to_string());
                }
            }
            "Runtime.evaluate" => {
                let c = m["params"]["contextId"].as_i64().unwrap();
                let hit = self.contexts.iter().find(|(i, _)| *i == c).and_then(|(_, v)| *v);
                self.out.push_back(match hit {
                    Some(v) => json!({ "id": id, "sessionId": "S", "result": { "result": { "type": "boolean", "value": v } } }),
                    None => json!({ "id": id, "sessionId": "S", "error": { "message": "Cannot find context" } }),
                }.to_string());
            }
            other => panic!("unexpected {other}"),
        }
        Ok(())
    }
    fn recv(&mut self, _wait: Duration) -> Recv {
        self.out.pop_front().map_or(Recv::Idle, Recv::Msg)
    }
}

#[test]
fn a_page_where_no_context_reaches_node_passes() {
    assert_eq!(node_check(&NodeApp { contexts: vec![(1, Some(false)), (2, Some(false))] }, 9, "P1"), Ok(()));
}

#[test]
fn node_in_only_the_second_context_refuses_the_page() {
    let e = node_check(&NodeApp { contexts: vec![(1, Some(false)), (2, Some(true))] }, 9, "P1").unwrap_err();
    assert!(e.contains("picture only"));
}

#[test]
fn a_context_that_vanished_is_skipped_but_a_page_with_no_contexts_is_refused() {
    assert_eq!(node_check(&NodeApp { contexts: vec![(1, None), (2, Some(false))] }, 9, "P1"), Ok(()));
    assert!(node_check(&NodeApp { contexts: vec![] }, 9, "P1").is_err());
}

// ---- what may never be restarted ----

fn electron_probe(pid: u32, exe: &str) -> FakeProbe {
    let mut p = FakeProbe::default();
    p.exe.insert(pid, exe.into());
    p.files.insert(format!("{}\\resources\\app.asar", exe.rsplit_once('\\').unwrap().0));
    p
}

#[test]
fn explorer_a_shell_and_system_programs_are_never_offered_even_with_a_webview2_below() {
    for exe in [r"C:\Windows\explorer.exe", r"C:\Windows\System32\cmd.exe", r"C:\Tools\WindowsTerminal.exe", r"C:\Windows\System32\svchost.exe", r"C:\Program Files\PowerShell\7\pwsh.exe", r"D:\x\msedgewebview2.exe"] {
        let mut p = electron_probe(1, exe);
        p.kids.insert(1, vec![2]);
        p.names.insert(2, "msedgewebview2.exe".into());
        assert_eq!(kind(&p, 1), None, "{exe}");
        assert_eq!(detect(&p, 1), None, "{exe}");
    }
    assert!(never_touch(r"c:\windows\anything.exe"));
    assert!(!never_touch(r"C:\Apps\Chatty\chatty.exe"));
}

#[test]
fn a_webview2_only_counts_when_it_is_a_direct_child() {
    let mut p = FakeProbe::default();
    p.exe.insert(1, r"C:\Apps\Host\host.exe".into());
    // process 2 is a child, and the webview2 is below that: it is the child's, not this one's
    p.kids.insert(1, vec![2]);
    p.names.insert(2, "other.exe".into());
    p.names.insert(3, "msedgewebview2.exe".into());
    p.kids.insert(2, vec![3]);
    assert_eq!(kind(&p, 1), None);
    p.names.insert(2, "msedgewebview2.exe".into());
    assert_eq!(kind(&p, 1), Some(Kind::WebView2));
}

#[test]
fn this_app_and_its_ancestors_are_never_offered() {
    let mut p = electron_probe(7, r"C:\Apps\Host\host.exe");
    p.own = vec![50, 40, 7];
    assert_eq!(kind(&p, 7), None, "an ancestor of this app");
    let mut q = electron_probe(8, r"C:\Apps\Host\host.exe");
    q.own = vec![50, 40, 7];
    assert_eq!(kind(&q, 8), Some(Kind::Electron), "a program this app started is fine");
}

#[test]
fn quit_refuses_a_tree_that_holds_this_app_and_a_process_whose_age_it_cannot_read() {
    let os = FakeOs::new(OsState { alive: HashSet::from([10, 11, 99]), kids: vec![11, 99], own: vec![99, 5], ..Default::default() });
    assert!(quit(&os, 10).is_err());
    {
        let s = os.s.lock();
        assert!(s.closed.is_empty() && s.killed.is_empty(), "nothing was closed or ended");
    }
    let blind = FakeOs::new(OsState { alive: HashSet::from([10]), stamps: HashMap::from([(10, 0)]), ..Default::default() });
    assert!(quit(&blind, 10).is_err());
    assert!(blind.s.lock().closed.is_empty());
}

#[test]
fn a_process_number_taken_by_another_program_is_not_ended() {
    // 11 is part of the tree; before the end of the app's processes its number goes to a new program
    let os = FakeOs::new(OsState { ignores_close: true, alive: HashSet::from([10, 11]), kids: vec![11], reuse_on_close: vec![11], ..Default::default() });
    assert!(quit(&os, 10).is_ok());
    let s = os.s.lock();
    assert!(s.killed.contains(&10));
    assert!(!s.killed.contains(&11), "the new owner of 11 was left alone: {:?}", s.killed);
    assert!(s.alive.contains(&11));
}

#[test]
fn the_node_probe_is_real_node_and_not_a_polyfill() {
    // Run the probe in a real JavaScript engine when this PC has one; skipped otherwise.
    let run = |script: String| -> Option<String> {
        let out = crate::proc_util::hidden_command("node").args(["-e", &script]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let probe = serde_json::to_string(NODE_PROBE).unwrap();
    let Some(real) = run(format!("console.log(String(eval({probe})))")) else { return };
    assert_eq!(real, "true", "plain node");
    // A page with only the usual polyfills: global, setImmediate, Buffer, a process shim with no versions, RequireJS's require.
    let page = run(format!(
        "const page = (function (global, setImmediate, Buffer, process, require, module) {{ return eval({probe}); }})(1, function () {{}}, function () {{}}, {{ env: {{}}, version: '', versions: {{}} }}, function (x) {{ throw new Error(x); }}, {{}}); console.log(String(page));"
    ));
    assert_eq!(page.as_deref(), Some("false"));
}

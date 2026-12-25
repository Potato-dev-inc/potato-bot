//! The restart flow of a web lend. A running Electron or WebView2 app cannot be given a debug door; it must be started again with
//! one. Everything here is generic: it recognises a KIND of app (Electron: `resources\app.asar` beside the exe; WebView2:
//! `msedgewebview2.exe` children; Squirrel: `Update.exe` one folder up), never a name.
//!
//! The steps (`restart_with_port`): quit the app's own process tree (WM_CLOSE to its windows, 5 s, then end exactly those processes),
//! start it again with the door on 127.0.0.1 and the anti-throttle switches (SW_SHOWNOACTIVATE: it never takes focus), wait up to 15 s
//! for the door, put the window back at its old rectangle without activating it (Electron ignores the requested position) and check
//! it. Anything that does not work ends as `Failure`, and a failure that still has a window lets the person lend it as a picture.
//! `node_check` refuses a page that can reach Node (`require`, `process`, `module`) in ANY execution context, because such a page could
//! run programs on the PC. `restart_normally` is what "Restart <app> normally?" does when lending stops.
//!
//! The OS is a trait (`LaunchOs`), so the flow is tested on a fake; `launch_win.rs` is the real one.

use std::time::Duration;

use serde_json::{json, Value};

use super::filter::Page;
use super::proxy::{AppLink, AppSocket, Recv};
use crate::potato::lend::{Hwnd, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Electron,
    WebView2,
}

/// An app that can be lent as a web app, as found from one of its processes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    pub kind: Kind,
    pub pid: u32,
    /// Full path of the exe, and what followed it on its command line (a debug switch already there is taken out).
    pub exe: String,
    pub args: String,
    /// `Update.exe` of a Squirrel install: the app must be started through it.
    pub squirrel: Option<String>,
}

impl Detected {
    pub fn exe_name(&self) -> &str {
        file_name(&self.exe)
    }
}

/// What detection may ask about a process.
pub trait Probe {
    fn exe_path(&self, pid: u32) -> Option<String>;
    fn cmdline(&self, pid: u32) -> Option<String>;
    /// The DIRECT children of the process.
    fn children(&self, pid: u32) -> Vec<u32>;
    /// This app's own process and every ancestor of it (the shell that started it, the Explorer above that).
    fn own_pids(&self) -> Vec<u32>;
    fn exe_name_of(&self, pid: u32) -> Option<String>;
    fn file_exists(&self, path: &str) -> bool;
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or("")
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once(['\\', '/']).map_or("", |(d, _)| d)
}

fn join(dir: &str, name: &str) -> String {
    format!("{dir}\\{name}")
}

/// `"C:\x y\app.exe" --a --b` -> (`C:\x y\app.exe`, `--a --b`).
pub fn split_cmdline(cmd: &str) -> (String, String) {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        return match rest.split_once('"') {
            Some((exe, tail)) => (exe.to_string(), tail.trim().to_string()),
            None => (rest.to_string(), String::new()),
        };
    }
    match cmd.split_once(char::is_whitespace) {
        Some((exe, tail)) => (exe.to_string(), tail.trim().to_string()),
        None => (cmd.to_string(), String::new()),
    }
}

/// Switches that would fight the door we add (or open another one).
fn is_debug_switch(word: &str) -> bool {
    [
        "--remote-debugging-port",
        "--remote-debugging-pipe",
        "--remote-debugging-address",
        "--remote-allow-origins",
        "--inspect",
        "--inspect-brk",
        "--inspect-port",
        "--inspect-publish-uid",
    ].iter().any(|s| word == *s || word.starts_with(&format!("{s}=")))
}

fn without_debug_switches(args: &str) -> String {
    args.split_whitespace().filter(|w| !is_debug_switch(w)).collect::<Vec<_>>().join(" ")
}

/// Programs that are never lent as a web app and never restarted: the shell and its helpers, terminals, and the programs Windows runs on
/// its own. Closing one of them takes down everything started from it (this app too).
const NEVER: &[&str] = &[
    "explorer.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "conhost.exe", "windowsterminal.exe", "wt.exe", "openconsole.exe",
    "svchost.exe", "services.exe", "winlogon.exe", "wininit.exe", "csrss.exe", "lsass.exe", "smss.exe", "dwm.exe", "fontdrvhost.exe",
    "sihost.exe", "taskhostw.exe", "ctfmon.exe", "runtimebroker.exe", "applicationframehost.exe", "shellexperiencehost.exe",
    "startmenuexperiencehost.exe", "searchhost.exe", "searchapp.exe", "textinputhost.exe", "systemsettings.exe", "taskmgr.exe",
    "msedgewebview2.exe", "wsl.exe", "wslhost.exe", "bash.exe", "sh.exe",
];

/// Whether this exe may never be touched: on the list above, or anywhere under the Windows folder.
pub fn never_touch(exe: &str) -> bool {
    let lower = exe.replace('/', "\\").to_ascii_lowercase();
    NEVER.contains(&file_name(&lower)) || lower.contains("\\windows\\system32\\") || lower.contains("\\windows\\syswow64\\") || lower.starts_with("c:\\windows\\")
}

/// Whether this process is this app or one of its ancestors (the shell that started it, the Explorer above that): quitting it takes this
/// app down with it. A program this app started itself is not: restarting one of those is the point.
pub fn is_ours(p: &dyn Probe, pid: u32) -> bool {
    p.own_pids().contains(&pid)
}

/// The kind of app this process is the main process of, from files and child processes only (cheap: the picker asks for every window).
pub fn kind(p: &dyn Probe, pid: u32) -> Option<Kind> {
    let exe = p.exe_path(pid)?;
    if never_touch(&exe) || is_ours(p, pid) {
        return None;
    }
    let resources = join(dir_of(&exe), "resources");
    if p.file_exists(&join(&resources, "app.asar")) || p.file_exists(&join(&resources, "app")) {
        return Some(Kind::Electron);
    }
    // DIRECT children only: a shell is the ancestor of every app started from it.
    p.children(pid).into_iter().any(|d| p.exe_name_of(d).is_some_and(|n| n.eq_ignore_ascii_case("msedgewebview2.exe"))).then_some(Kind::WebView2)
}

/// Is this process the main process of an app that can be lent as a web app? `None`: no (a plain Windows app, a browser).
pub fn detect(p: &dyn Probe, pid: u32) -> Option<Detected> {
    let kind = kind(p, pid)?;
    let exe = p.exe_path(pid)?;
    let dir = dir_of(&exe);
    let squirrel = (kind == Kind::Electron && file_name(dir).starts_with("app-")).then(|| join(dir_of(dir), "Update.exe")).filter(|u| p.file_exists(u));
    let args = p.cmdline(pid).map(|c| without_debug_switches(&split_cmdline(&c).1)).unwrap_or_default();
    Some(Detected { kind, pid, exe, args, squirrel })
}

// ---- starting it again ---------------------------------------------------------------------------------------------

/// Keeps a covered or see-through window drawing (the person can cover it, or lend it Hidden).
pub const ANTI_THROTTLE: [&str; 3] = ["--disable-features=CalculateNativeWinOcclusion", "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub exe: String,
    pub args: String,
    pub env: Vec<(String, String)>,
    pub cwd: String,
}

fn joined(parts: &[String]) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" ")
}

/// Start the app with the door on `127.0.0.1:port`. Electron takes it as switches; a WebView2 app gets it through the environment
/// of its own process (the WebView2 browser it starts reads it).
pub fn debug_plan(d: &Detected, port: u16) -> Plan {
    let mut flags: Vec<String> = vec![format!("--remote-debugging-port={port}")];
    flags.extend(ANTI_THROTTLE.iter().map(|s| s.to_string()));
    let cwd = dir_of(&d.exe).to_string();
    match (d.kind, &d.squirrel) {
        (Kind::Electron, Some(update)) => Plan { exe: update.clone(), args: format!("--processStart \"{}\" --process-start-args \"{}\"", d.exe_name(), flags.join(" ")), env: vec![], cwd },
        (Kind::Electron, None) => Plan { exe: d.exe.clone(), args: joined(&[d.args.clone(), flags.join(" ")]), env: vec![], cwd },
        (Kind::WebView2, _) => Plan { exe: d.exe.clone(), args: d.args.clone(), env: vec![("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS".into(), flags.join(" "))], cwd },
    }
}

/// Start the app as it was before it was lent.
pub fn plain_plan(d: &Detected) -> Plan {
    let cwd = dir_of(&d.exe).to_string();
    match &d.squirrel {
        Some(update) => Plan { exe: update.clone(), args: format!("--processStart \"{}\"", d.exe_name()), env: vec![], cwd },
        None => Plan { exe: d.exe.clone(), args: d.args.clone(), env: vec![], cwd },
    }
}

/// What the flow asks of Windows (a fake in tests).
pub trait LaunchOs {
    /// The process and all its descendants (a child never older than its parent: a reused parent id does not make one).
    fn tree(&self, pid: u32) -> Vec<u32>;
    fn alive(&self, pid: u32) -> bool;
    /// When the process was created, as a number that never repeats for one process id (0: cannot tell). A reused id has another one.
    fn stamp(&self, pid: u32) -> u64;
    /// This app's own process and every ancestor of it.
    fn own_pids(&self) -> Vec<u32>;
    /// WM_CLOSE to every top-level window of these processes. Never activates anything.
    fn close_windows(&self, pids: &[u32]);
    /// Ends exactly these processes, each only if it still has the creation stamp it was recorded with (the app's own tree, nothing else).
    fn kill(&self, procs: &[(u32, u64)]);
    fn free_port(&self) -> Option<u16>;
    /// Starts the program with SW_SHOWNOACTIVATE. The pid may be a launcher's that ends at once.
    fn launch(&self, plan: &Plan) -> Result<u32, String>;
    /// The biggest visible top-level window of a process running this exe, and its pid.
    fn find_window(&self, exe: &str) -> Option<(Hwnd, u32)>;
    fn rect(&self, hwnd: Hwnd) -> Option<Rect>;
    /// SetWindowPos without activating, and without changing the order.
    fn place(&self, hwnd: Hwnd, rect: Rect) -> bool;
    fn foreground(&self) -> Hwnd;
    fn sleep(&self, ms: u64);
}

/// Why a restart did not end in a web lend. `hwnd`: a window of the app that is still there, so it can be lent as a picture.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
    pub hwnd: Option<Hwnd>,
}

impl Failure {
    fn new(code: &'static str, message: impl Into<String>, hwnd: Option<Hwnd>) -> Failure {
        Failure { code, message: message.into(), hwnd }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restarted {
    pub port: u16,
    pub hwnd: Hwnd,
    pub pid: u32,
    pub pages: Vec<Page>,
    /// The window is back at its old rectangle (or there was no usable one).
    pub placed: bool,
    pub foreground_changed: bool,
}

const POLL_MS: u64 = 200;
/// 5 s for a polite close, 5 s for the end of the processes, 15 s for the door.
const CLOSE_POLLS: u32 = 25;
const DOOR_POLLS: u32 = 75;

/// A rectangle the window can be put back to: not a minimized window's parking spot, not empty.
pub fn usable_rect(r: Rect) -> bool {
    r.w > 0 && r.h > 0 && r.x > -30_000 && r.y > -30_000
}

fn close_enough(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2 && (a.w - b.w).abs() <= 2 && (a.h - b.h).abs() <= 2
}

/// A process that was in the tree is gone when its id is dead, or taken by another process.
fn gone(os: &dyn LaunchOs, (pid, stamp): (u32, u64)) -> bool {
    !os.alive(pid) || os.stamp(pid) != stamp
}

fn all_gone(os: &dyn LaunchOs, procs: &[(u32, u64)]) -> bool {
    procs.iter().all(|p| gone(os, *p))
}

fn stamped(os: &dyn LaunchOs, pids: Vec<u32>) -> Vec<(u32, u64)> {
    pids.into_iter().map(|p| (p, os.stamp(p))).collect()
}

/// Quits an app: a polite close, then the end of its own processes. `Err`: refused, or something of it is still running.
/// Never touches this app, anything above it, or a process whose creation time is not known.
pub fn quit(os: &dyn LaunchOs, pid: u32) -> Result<(), String> {
    let root_stamp = os.stamp(pid);
    let tree = stamped(os, os.tree(pid));
    let own = os.own_pids();
    if root_stamp == 0 || tree.iter().any(|(p, _)| own.contains(p)) {
        return Err("This app cannot be restarted from here.".to_string());
    }
    os.close_windows(&tree.iter().map(|(p, _)| *p).collect::<Vec<_>>());
    for _ in 0..CLOSE_POLLS {
        if all_gone(os, &tree) {
            return Ok(());
        }
        os.sleep(POLL_MS);
    }
    // A tray app only hides on WM_CLOSE; what is left is ended: what was recorded, and what started under the same main process since
    // (only while that process is still the one recorded, never a new owner of its number).
    let mut left: Vec<(u32, u64)> = tree.iter().copied().filter(|p| !gone(os, *p)).collect();
    if os.alive(pid) && os.stamp(pid) == root_stamp {
        for p in stamped(os, os.tree(pid)) {
            if p.1 != 0 && !left.contains(&p) && !own.contains(&p.0) {
                left.push(p);
            }
        }
    }
    os.kill(&left);
    for _ in 0..CLOSE_POLLS {
        if all_gone(os, &left) {
            return Ok(());
        }
        os.sleep(POLL_MS);
    }
    Err("The app did not close.".to_string())
}

fn wait_window(os: &dyn LaunchOs, exe: &str) -> Option<(Hwnd, u32)> {
    for _ in 0..DOOR_POLLS {
        if let Some(found) = os.find_window(exe) {
            return Some(found);
        }
        os.sleep(POLL_MS);
    }
    None
}

fn put_back(os: &dyn LaunchOs, hwnd: Hwnd, want: Rect) -> bool {
    if !usable_rect(want) {
        return true;
    }
    for _ in 0..8 {
        os.place(hwnd, want);
        os.sleep(100);
        if os.rect(hwnd).is_some_and(|got| close_enough(got, want)) {
            return true;
        }
    }
    false
}

/// Quit, start again with the door, wait for it, put the window back. `orig`: where the window was.
pub fn restart_with_port(os: &dyn LaunchOs, link: &dyn AppLink, d: &Detected, orig: Rect, old_hwnd: Hwnd) -> Result<Restarted, Failure> {
    let before = os.foreground();
    if quit(os, d.pid).is_err() {
        // Closing failed: the window is probably still there, so it can still be lent as a picture.
        return Err(Failure::new("CLOSE_FAILED", "The app would not close, so it cannot be lent as a web app.", os.rect(old_hwnd).map(|_| old_hwnd)));
    }
    let port = os.free_port().ok_or_else(|| Failure::new("NO_PORT", "No free port for the app's door.", None))?;
    // The app is closed from here on: whatever goes wrong, it is started once more without the door so it is not left shut.
    if let Err(why) = os.launch(&debug_plan(d, port)) {
        let _ = os.launch(&plain_plan(d));
        return Err(Failure::new("LAUNCH_FAILED", format!("The app did not start again: {why}"), None));
    }
    let window = wait_window(os, &d.exe);
    let mut pages = Vec::new();
    for _ in 0..DOOR_POLLS {
        if let Ok(found) = link.pages(port) {
            if !found.is_empty() {
                pages = found;
                break;
            }
        }
        os.sleep(POLL_MS);
    }
    let Some((hwnd, pid)) = window else {
        return Err(Failure::new("NO_WINDOW", "The app started but showed no window.", None));
    };
    if pages.is_empty() {
        return Err(Failure::new("NO_DEBUG_PORT", "This app did not open its door, so it can only be lent as a picture.", Some(hwnd)));
    }
    let placed = put_back(os, hwnd, orig);
    Ok(Restarted { port, hwnd, pid, pages, placed, foreground_changed: os.foreground() != before })
}

/// "Restart <app> normally": the same quit, then the plain start, then the window back where it is now. False: the app was not running.
pub fn restart_normally(os: &dyn LaunchOs, d: &Detected, running_pid: u32, now: Option<Rect>) -> Result<bool, String> {
    if !os.alive(running_pid) {
        return Ok(false);
    }
    quit(os, running_pid)?;
    os.launch(&plain_plan(d))?;
    if let (Some(want), Some((hwnd, _))) = (now, wait_window(os, &d.exe)) {
        put_back(os, hwnd, want);
    }
    Ok(true)
}

// ---- the Node check ------------------------------------------------------------------------------------------------

/// True in a script context that is really Node: `process.versions.node` is a string, or `require('module')` works. A polyfill (a `global`, a
/// `setImmediate`, a `process` with no versions, RequireJS) is not. Also asked of every context that appears later.
pub const NODE_PROBE: &str = "(typeof process==='object'&&process!==null&&typeof process.versions==='object'&&process.versions!==null&&typeof process.versions.node==='string')||(typeof require==='function'&&(()=>{try{return typeof require('module')==='function'}catch(e){return false}})())";
const NODE_WAIT: Duration = Duration::from_millis(500);

fn read_until(socket: &mut dyn AppSocket, want_id: i64, events: &mut Vec<Value>) -> Option<Value> {
    for _ in 0..200 {
        match socket.recv(Duration::from_millis(50)) {
            Recv::Msg(text) => {
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                if v.get("id").and_then(Value::as_i64) == Some(want_id) {
                    return Some(v);
                }
                if v.get("method").is_some() {
                    events.push(v);
                }
            }
            Recv::Idle => {}
            Recv::Closed => return None,
        }
    }
    None
}

/// `Ok(())`: no execution context of the page reaches Node. With context isolation on, `require` shows only in the isolated world,
/// so every context is asked. `Err`: the page can reach Node (or could not be checked), so it is refused.
pub fn node_check(link: &dyn AppLink, port: u16, page_id: &str) -> Result<(), String> {
    let mut socket = link.connect(port).map_err(|e| format!("The page could not be checked: {e}"))?;
    let mut events = Vec::new();
    let mut id = 0i64;
    let mut call = |socket: &mut Box<dyn AppSocket>, events: &mut Vec<Value>, method: &str, session: Option<&str>, params: Value| -> Option<Value> {
        id += 1;
        let mut m = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            m["sessionId"] = json!(s);
        }
        socket.send(&m.to_string()).ok()?;
        read_until(&mut **socket, id, events)
    };
    let attached = call(&mut socket, &mut events, "Target.attachToTarget", None, json!({ "targetId": page_id, "flatten": true })).ok_or("The page could not be checked.")?;
    let session = attached.pointer("/result/sessionId").and_then(Value::as_str).ok_or("The page could not be checked.")?.to_string();
    call(&mut socket, &mut events, "Runtime.enable", Some(&session), json!({})).ok_or("The page could not be checked.")?;
    // The contexts arrive as events after enable; give them a moment.
    let mut waited = Duration::ZERO;
    while waited < NODE_WAIT {
        match socket.recv(Duration::from_millis(50)) {
            Recv::Msg(t) => {
                if let Ok(v) = serde_json::from_str::<Value>(&t) {
                    if v.get("method").is_some() {
                        events.push(v);
                    }
                }
            }
            Recv::Idle => waited += Duration::from_millis(50),
            Recv::Closed => break,
        }
    }
    let contexts: Vec<i64> = events
        .iter()
        .filter(|e| e.get("method").and_then(Value::as_str) == Some("Runtime.executionContextCreated") && e.get("sessionId").and_then(Value::as_str) == Some(session.as_str()))
        .filter_map(|e| e.pointer("/params/context/id").and_then(Value::as_i64))
        .collect();
    if contexts.is_empty() {
        return Err("The page showed no scripts to check.".to_string());
    }
    for context in contexts {
        let answer = call(&mut socket, &mut events, "Runtime.evaluate", Some(&session), json!({ "contextId": context, "expression": NODE_PROBE, "returnByValue": true }));
        match answer.as_ref().and_then(|a| a.pointer("/result/result/value")).and_then(Value::as_bool) {
            Some(false) => {}
            Some(true) => return Err("This app lets its page run programs on your PC, so it is lent as a picture only.".to_string()),
            // only a context that went away between the event and the question is not a Node page
            None if answer.as_ref().is_some_and(|a| a.pointer("/error/message").and_then(Value::as_str).is_some_and(|m| m.contains("Cannot find context"))) => {}
            None => return Err("The page could not be checked.".to_string()),
        }
    }
    Ok(())
}

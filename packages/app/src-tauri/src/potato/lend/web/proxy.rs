//! The host side of a web lend: the pipe to `pm-sbx-cdp-relay` in the computer, the tokens, and the filter in front of the app's
//! debug door. Nothing in the computer can reach the app: the relay in the computer hands each message to this file over a pipe
//! (stdin and stdout of `wsl.exe`), and only what `filter::State` lets through is sent to the app on 127.0.0.1.
//!
//! Frames, one CDP message per line (see `guest/control/pm-sbx-cdp-relay`):
//!   guest to host  `{"t":"open","conn","token"}`, `{"t":"msg","conn","data"}`, `{"t":"close","conn"}`
//!   host to guest  `{"t":"msg","conn","data"}`, `{"t":"close","conn","why"}`
//!
//! Rules that hold here, and that the tests prove:
//! - a token is 32 random bytes, bound to one lend and one bot; it is checked (constant time) when a connection opens, it can open
//!   one only for 60 s after it was made, and it dies when the call ends (`revoke`) or the lend is stopped. A wrong token closes the
//!   connection and no message of it is read. A connection already open lives until its token is revoked;
//! - Stop lending (`stop_lend`) revokes the lend's tokens, closes its connections both ways at once, and an answer the app gives after
//!   that is not passed on;
//! - the app's own port is never told to the computer, and nothing from the app passes unless `filter::State` allows it;
//! - the journal keeps one line per action (a click, key presses, typing) and each refusal, 200 lines per lend at most. It never holds
//!   what was typed, and reads are not listed;
//! - this file logs nothing (a test reads the source), and a token is never written into a journal line.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{json, Value};
use subtle::ConstantTimeEq;

use super::filter::{block_reply, clean_event, pin_request, Decision, Page, State, probe_id, WAIT_LIMIT};
use super::launch::NODE_PROBE;
use crate::potato::sandbox::wsl::{Pipe, WslError};

/// A token opens a connection for this long after it was made.
pub const TOKEN_LIFE_MS: i64 = 60_000;
pub const MAX_GRANTS: usize = 8;
pub const MAX_JOURNAL: usize = 200;
const MAX_CONNS: usize = 8;
/// One CDP message from the bot's page tool (the relay cuts at 1 MB too) and, more loosely, one from the app.
const MAX_FROM_GUEST: usize = 1 << 20;
const MAX_FROM_APP: usize = 8 << 20;
const POLL: Duration = Duration::from_millis(50);
const APP_POLL: Duration = Duration::from_millis(10);

// ---- the app's side ------------------------------------------------------------------------------------------------

pub enum Recv {
    Msg(String),
    Idle,
    Closed,
}

/// One websocket to the app's browser endpoint.
pub trait AppSocket: Send {
    fn send(&mut self, text: &str) -> Result<(), String>;
    /// The next message, `Idle` when none came within `wait`.
    fn recv(&mut self, wait: Duration) -> Recv;
}

/// How the app is reached (a fake in tests). Always 127.0.0.1.
pub trait AppLink: Send + Sync {
    fn connect(&self, port: u16) -> Result<Box<dyn AppSocket>, String>;
    /// The pages (`type == "page"` only) the app lists on `/json/list`.
    fn pages(&self, port: u16) -> Result<Vec<Page>, String>;
}

// ---- the hub -------------------------------------------------------------------------------------------------------

/// What a web lend is: where the app's door is, the pages the person ticked, and whether the person holds the lease.
#[derive(Clone)]
pub struct LendWeb {
    pub app_port: u16,
    pub pages: Vec<Page>,
    pub person_holds: Arc<dyn Fn() -> bool + Send + Sync>,
}

struct Lend {
    web: LendWeb,
    stopped: bool,
    journal: VecDeque<String>,
}

struct Grant {
    token: String,
    lend: String,
    bot: String,
    expires_ms: i64,
}

struct Conn {
    lend: String,
    /// The bot whose call minted the token this connection was opened with.
    #[cfg_attr(not(test), allow(dead_code))]
    bot: String,
    token: String,
    state: Mutex<State>,
    to_app: Mutex<mpsc::Sender<String>>,
    person_holds: Arc<dyn Fn() -> bool + Send + Sync>,
    closed: AtomicBool,
}

struct Inner {
    link: Arc<dyn AppLink>,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
    lends: Mutex<HashMap<String, Lend>>,
    grants: Mutex<Vec<Grant>>,
    conns: Mutex<HashMap<u64, Arc<Conn>>>,
    out: Mutex<Option<mpsc::SyncSender<String>>>,
    alive: AtomicBool,
    /// Lends whose door port was found shut from inside the computer.
    shut: Mutex<std::collections::HashSet<String>>,
}

pub struct Hub {
    inner: Arc<Inner>,
    ready: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Hub {
    pub fn new(link: Arc<dyn AppLink>, now: Box<dyn Fn() -> i64 + Send + Sync>) -> Hub {
        let inner = Inner {
            link,
            now,
            lends: Mutex::new(HashMap::new()),
            grants: Mutex::new(Vec::new()),
            conns: Mutex::new(HashMap::new()),
            out: Mutex::new(None),
            alive: AtomicBool::new(false),
            shut: Mutex::new(std::collections::HashSet::new()),
        };
        Hub { inner: Arc::new(inner), ready: Arc::new(AtomicBool::new(false)), stop: Arc::new(AtomicBool::new(false)), thread: Mutex::new(None) }
    }

    // ---- the pipe ----

    /// Starts serving on the pipe to `pm-sbx-cdp-relay`. Stops the pipe it had before.
    pub fn start(&self, pipe: Box<dyn Pipe>) {
        self.shutdown();
        self.stop.store(false, Ordering::SeqCst);
        self.ready.store(false, Ordering::SeqCst);
        let (tx, rx) = mpsc::sync_channel::<String>(256);
        *self.inner.out.lock() = Some(tx);
        self.inner.alive.store(true, Ordering::SeqCst);
        let (inner, stop, ready) = (self.inner.clone(), self.stop.clone(), self.ready.clone());
        *self.thread.lock() = Some(std::thread::spawn(move || run(pipe, rx, inner, stop, ready)));
    }

    /// The program says `{"t":"ready"}` once it listens.
    pub fn wait_ready(&self, wait: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < wait && self.alive() {
            if self.ready.load(Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.ready.load(Ordering::SeqCst)
    }

    pub fn alive(&self) -> bool {
        self.inner.alive.load(Ordering::SeqCst)
    }

    /// Stops the pipe (the program in the computer exits) and closes every connection.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.lock().take() {
            let _ = thread.join();
        }
        *self.inner.out.lock() = None;
    }

    // ---- lends and tokens ----

    pub fn add_lend(&self, id: &str, web: LendWeb) {
        self.inner.lends.lock().insert(id.to_string(), Lend { web, stopped: false, journal: VecDeque::new() });
    }

    /// Stop lending: no new token, no open connection, no more passing of anything. The journal stays readable.
    pub fn stop_lend(&self, id: &str) {
        if let Some(lend) = self.inner.lends.lock().get_mut(id) {
            lend.stopped = true;
        }
        self.inner.grants.lock().retain(|g| g.lend != id);
        let ids: Vec<u64> = self.inner.conns.lock().iter().filter(|(_, c)| c.lend == id).map(|(n, _)| *n).collect();
        for n in ids {
            self.inner.close_conn(n, "stopped");
        }
    }

    /// The Node check on one page of the app, once more (the app may have changed since the person was asked).
    pub fn check_node(&self, port: u16, page_id: &str) -> Result<(), String> {
        super::launch::node_check(&*self.inner.link, port, page_id)
    }

    /// The door port of this lend, until it has been tested from inside the computer (once per lend).
    pub fn untested_port(&self, id: &str) -> Option<u16> {
        if self.inner.shut.lock().contains(id) {
            return None;
        }
        self.inner.lends.lock().get(id).map(|l| l.web.app_port)
    }

    pub fn door_is_shut(&self, id: &str) {
        self.inner.shut.lock().insert(id.to_string());
    }

    /// Whether this lend is a web lend that has not been stopped.
    pub fn has_lend(&self, id: &str) -> bool {
        self.inner.lends.lock().get(id).is_some_and(|l| !l.stopped)
    }

    /// A new token for one call of one bot on one live lend.
    pub fn mint(&self, lend: &str, bot: &str) -> Option<String> {
        if !self.inner.lends.lock().get(lend).is_some_and(|l| !l.stopped) {
            return None;
        }
        let now = (self.inner.now)();
        let mut grants = self.inner.grants.lock();
        grants.retain(|g| g.expires_ms > now);
        if grants.len() >= MAX_GRANTS {
            grants.remove(0);
        }
        let bytes: [u8; 32] = rand::random();
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        grants.push(Grant { token: token.clone(), lend: lend.to_string(), bot: bot.to_string(), expires_ms: now + TOKEN_LIFE_MS });
        Some(token)
    }

    /// The call ended: the token dies and so does any connection it opened.
    pub fn revoke(&self, token: &str) {
        self.inner.grants.lock().retain(|g| g.token != token);
        let ids: Vec<u64> = self.inner.conns.lock().iter().filter(|(_, c)| c.token == token).map(|(n, _)| *n).collect();
        for n in ids {
            self.inner.close_conn(n, "revoked");
        }
    }

    /// The lines "What the bot did" shows, oldest first.
    pub fn journal(&self, lend: &str) -> Vec<String> {
        self.inner.lends.lock().get(lend).map(|l| l.journal.iter().cloned().collect()).unwrap_or_default()
    }

    #[cfg(test)]
    pub fn open_connections(&self) -> usize {
        self.inner.conns.lock().len()
    }

    #[cfg(test)]
    pub fn connection_bots(&self) -> Vec<String> {
        self.inner.conns.lock().values().map(|c| c.bot.clone()).collect()
    }

    #[cfg(test)]
    pub fn live_tokens(&self) -> usize {
        let now = (self.inner.now)();
        self.inner.grants.lock().iter().filter(|g| g.expires_ms > now).count()
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Inner {
    /// The lend and bot a token is bound to, and the token is used up: one token opens one connection. Every stored token is compared,
    /// in constant time.
    fn take_grant(&self, candidate: &str) -> Option<(String, String)> {
        let now = (self.now)();
        let mut grants = self.grants.lock();
        grants.retain(|g| g.expires_ms > now);
        let mut found = None;
        for (i, g) in grants.iter().enumerate() {
            if bool::from(g.token.as_bytes().ct_eq(candidate.as_bytes())) {
                found = Some(i);
            }
        }
        found.map(|i| grants.remove(i)).map(|g| (g.lend, g.bot))
    }

    /// Writes one line toward the computer. Gives up when the pipe is gone.
    fn send_line(&self, line: String) {
        let Some(tx) = self.out.lock().clone() else { return };
        let mut line = line;
        loop {
            match tx.try_send(line) {
                Ok(()) | Err(mpsc::TrySendError::Disconnected(_)) => return,
                Err(mpsc::TrySendError::Full(back)) => {
                    if !self.alive.load(Ordering::SeqCst) {
                        return;
                    }
                    line = back;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    fn to_guest(&self, conn: u64, data: &str) {
        self.send_line(json!({ "t": "msg", "conn": conn, "data": data }).to_string());
    }

    fn close_conn(&self, conn: u64, why: &str) {
        let removed = self.conns.lock().remove(&conn);
        if let Some(c) = removed {
            c.closed.store(true, Ordering::SeqCst);
        }
        self.send_line(json!({ "t": "close", "conn": conn, "why": why }).to_string());
    }

    fn note(&self, lend: &str, line: String) {
        if let Some(l) = self.lends.lock().get_mut(lend) {
            if l.journal.len() >= MAX_JOURNAL {
                l.journal.pop_front();
            }
            // Never longer than a line of the card: a method name the bot made up cannot fill it.
            l.journal.push_back(line.chars().take(80).collect());
        }
    }

    fn on_open(self: &Arc<Self>, conn: u64, token: &str) {
        let Some((lend, bot)) = self.take_grant(token) else { return self.close_conn(conn, "token") };
        let web = {
            let lends = self.lends.lock();
            match lends.get(&lend) {
                Some(l) if !l.stopped => l.web.clone(),
                _ => return self.close_conn(conn, "stopped"),
            }
        };
        if self.conns.lock().len() >= MAX_CONNS {
            return self.close_conn(conn, "busy");
        }
        let (tx, rx) = mpsc::channel::<String>();
        let entry = Arc::new(Conn {
            lend,
            bot,
            token: token.to_string(),
            state: Mutex::new(State::new(web.pages.clone())),
            to_app: Mutex::new(tx),
            person_holds: web.person_holds.clone(),
            closed: AtomicBool::new(false),
        });
        {
            // Stop sets `stopped` before it looks at the connections: checked again under this lock, a connection cannot slip in after it.
            let mut conns = self.conns.lock();
            if !self.lends.lock().get(&entry.lend).is_some_and(|l| !l.stopped) {
                drop(conns);
                return self.close_conn(conn, "stopped");
            }
            conns.insert(conn, entry.clone());
        }
        let inner = self.clone();
        std::thread::spawn(move || app_loop(inner, conn, entry, web.app_port, rx));
    }

    fn on_guest(&self, conn: u64, data: &str) {
        let Some(entry) = self.conns.lock().get(&conn).cloned() else { return };
        let Ok(msg) = serde_json::from_str::<Value>(data) else { return self.close_conn(conn, "malformed") };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let decision = {
            let mut state = entry.state.lock();
            state.lease_held_by_person = (entry.person_holds)();
            state.from_guest(&msg)
        };
        match decision {
            Decision::Answer(result) => self.to_guest(conn, &json!({ "id": msg.get("id"), "result": result }).to_string()),
            Decision::Block(why) => {
                self.note(&entry.lend, format!("blocked: {method} ({why})"));
                self.to_guest(conn, &block_reply(&msg, why).to_string());
            }
            // Kept by the state until the page's Node probe has answered; `pump` lets it go.
            Decision::Wait => {}
            Decision::Forward => {
                if let Some(line) = action_line(&method, msg.get("params")) {
                    self.note(&entry.lend, line);
                }
                let mut msg = msg;
                pin_request(&mut msg);
                if entry.to_app.lock().send(msg.to_string()).is_err() {
                    self.close_conn(conn, "app closed");
                }
            }
        }
    }
}

/// The journal line for an allowed call that does something, or `None` for a read. Never holds what was typed.
fn action_line(method: &str, params: Option<&Value>) -> Option<String> {
    let kind = params.and_then(|p| p.get("type")).and_then(Value::as_str).unwrap_or("");
    match (method, kind) {
        ("Input.dispatchMouseEvent", "mousePressed") => {
            let at = |k: &str| params.and_then(|p| p.get(k)).and_then(Value::as_f64).map(|v| v.round() as i64);
            Some(match (at("x"), at("y")) {
                (Some(x), Some(y)) => format!("clicked at {x}, {y}"),
                _ => "clicked".to_string(),
            })
        }
        ("Input.dispatchKeyEvent", "keyDown") => Some("pressed a key".to_string()),
        ("Input.insertText", _) => {
            let n = params.and_then(|p| p.get("text")).and_then(Value::as_str).map_or(0, |t| t.chars().count());
            Some(format!("typed {n} characters"))
        }
        _ => None,
    }
}

/// One connection to the app, for one connection of the computer.
fn app_loop(inner: Arc<Inner>, conn: u64, entry: Arc<Conn>, port: u16, to_app: mpsc::Receiver<String>) {
    let mut socket = match inner.link.connect(port) {
        Ok(s) => s,
        Err(_) => return inner.close_conn(conn, "app"),
    };
    // Every new script context is asked about Node before the bot hears of it: probe id -> (session, the held event).
    let mut held: HashMap<i64, (String, i64, Value, Instant)> = HashMap::new();
    loop {
        if entry.closed.load(Ordering::SeqCst) {
            return;
        }
        while let Ok(message) = to_app.try_recv() {
            if entry.closed.load(Ordering::SeqCst) {
                return;
            }
            if socket.send(&message).is_err() {
                return inner.close_conn(conn, "app closed");
            }
        }
        // A probe the page never answers ends the connection; a call kept for one is refused after a while.
        if held.values().any(|(_, _, _, since)| since.elapsed() >= WAIT_LIMIT) {
            inner.note(&entry.lend, "refused: the page did not answer the check".to_string());
            return inner.close_conn(conn, "probe timeout");
        }
        match socket.recv(APP_POLL) {
            Recv::Idle => {
                if entry.state.lock().has_waiting() && !pump(&inner, conn, &entry, &mut *socket) {
                    return inner.close_conn(conn, "app closed");
                }
            }
            Recv::Closed => return inner.close_conn(conn, "app closed"),
            Recv::Msg(text) => {
                if text.len() > MAX_FROM_APP {
                    return inner.close_conn(conn, "too big");
                }
                let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
                // An answer counts only with the probe's own id AND the session it was asked in.
                let answered = value.get("id").and_then(Value::as_i64).filter(|id| held.get(id).is_some_and(|(s, _, _, _)| value.get("sessionId").and_then(Value::as_str) == Some(s.as_str())));
                if let Some((session, context, event, _)) = answered.and_then(|id| held.remove(&id)) {
                    match probe_verdict(&value) {
                        Verdict::Plain => {
                            entry.state.lock().checked(&session, context);
                            if !entry.closed.load(Ordering::SeqCst) {
                                inner.to_guest(conn, &clean_event(&event).to_string());
                            }
                        }
                        Verdict::Gone => entry.state.lock().context_gone(&session, context),
                        Verdict::Node => {
                            inner.note(&entry.lend, "refused: a page of the app reaches Node".to_string());
                            return inner.close_conn(conn, "node");
                        }
                    }
                    // The calls that waited for this answer go now.
                    if !pump(&inner, conn, &entry, &mut *socket) {
                        return inner.close_conn(conn, "app closed");
                    }
                    continue;
                }
                let context = entry.state.lock().new_context(&value);
                if let Some((session, id)) = context {
                    // Random, so nothing can answer in advance; never an id that is waiting.
                    let probe_id = loop {
                        let n = probe_id();
                        if !held.contains_key(&n) {
                            break n;
                        }
                    };
                    let probe = json!({ "id": probe_id, "sessionId": session, "method": "Runtime.evaluate", "params": { "contextId": id, "expression": NODE_PROBE, "returnByValue": true } });
                    if socket.send(&probe.to_string()).is_err() {
                        return inner.close_conn(conn, "app closed");
                    }
                    held.insert(probe_id, (session, id, value, Instant::now()));
                    continue;
                }
                let pass = entry.state.lock().from_app(&value);
                if pass && !entry.closed.load(Ordering::SeqCst) {
                    inner.to_guest(conn, &clean_event(&value).to_string());
                }
                // A session just learned gets its own `Runtime.enable`.
                if !pump(&inner, conn, &entry, &mut *socket) {
                    return inner.close_conn(conn, "app closed");
                }
            }
        }
    }
}

/// Sends what the proxy has to say to the app on its own (a `Runtime.enable` on a new session) and lets go of the calls whose probe has
/// passed: forwarded, or refused. False: the app's socket is gone.
fn pump(inner: &Inner, conn: u64, entry: &Conn, socket: &mut dyn AppSocket) -> bool {
    let (outbox, released) = {
        let mut state = entry.state.lock();
        (state.take_outbox(), state.release_waiting())
    };
    for message in outbox {
        if socket.send(&message.to_string()).is_err() {
            return false;
        }
    }
    for (msg, decision) in released {
        match decision {
            Decision::Forward => {
                let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
                if let Some(line) = action_line(method, msg.get("params")) {
                    inner.note(&entry.lend, line);
                }
                let mut msg = msg;
                pin_request(&mut msg);
                if socket.send(&msg.to_string()).is_err() {
                    return false;
                }
            }
            Decision::Block(why) => {
                inner.note(&entry.lend, format!("blocked: {} ({why})", msg.get("method").and_then(Value::as_str).unwrap_or("")));
                inner.to_guest(conn, &block_reply(&msg, why).to_string());
            }
            Decision::Answer(result) => inner.to_guest(conn, &json!({ "id": msg.get("id"), "result": result }).to_string()),
            Decision::Wait => {}
        }
    }
    true
}

enum Verdict {
    Plain,
    Gone,
    Node,
}

/// What the answer to a Node probe says. Anything but a clear "no" refuses, except a context that has already gone away.
fn probe_verdict(answer: &Value) -> Verdict {
    match answer.pointer("/result/result/value").and_then(Value::as_bool) {
        Some(false) => Verdict::Plain,
        Some(true) => Verdict::Node,
        None if answer.pointer("/error/message").and_then(Value::as_str).is_some_and(|m| m.contains("Cannot find context")) => Verdict::Gone,
        None => Verdict::Node,
    }
}

/// The thread that owns the pipe.
fn run(mut pipe: Box<dyn Pipe>, outgoing: mpsc::Receiver<String>, inner: Arc<Inner>, stop: Arc<AtomicBool>, ready: Arc<AtomicBool>) {
    'life: loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        while let Ok(line) = outgoing.try_recv() {
            if pipe.send(&line).is_err() {
                break 'life;
            }
        }
        let line = match pipe.recv(POLL) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(WslError::Timeout) => continue,
            Err(_) => break,
        };
        let Ok(frame) = serde_json::from_str::<Value>(&line) else { continue };
        let conn = frame.get("conn").and_then(Value::as_u64);
        match (frame.get("t").and_then(Value::as_str), conn) {
            (Some("ready"), _) => ready.store(true, Ordering::SeqCst),
            (Some("open"), Some(n)) => inner.on_open(n, frame.get("token").and_then(Value::as_str).filter(|t| t.len() <= 256).unwrap_or("")),
            (Some("msg"), Some(n)) => match frame.get("data").and_then(Value::as_str) {
                Some(data) if data.len() <= MAX_FROM_GUEST => inner.on_guest(n, data),
                _ => inner.close_conn(n, "too big"),
            },
            (Some("close"), Some(n)) => {
                if let Some(c) = inner.conns.lock().remove(&n) {
                    c.closed.store(true, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }
    inner.alive.store(false, Ordering::SeqCst);
    for (_, c) in inner.conns.lock().drain() {
        c.closed.store(true, Ordering::SeqCst);
    }
    // what is still queued (a close frame) is written before the program's stdin closes
    while let Ok(line) = outgoing.try_recv() {
        let _ = pipe.send(&line);
    }
    pipe.stop();
}

// ---- the real link: the app's debug door on 127.0.0.1 ----------------------------------------------------------------

pub struct LocalLink;

fn get_json(port: u16, path: &str) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).redirects(0).build();
    let response = agent.get(&format!("http://127.0.0.1:{port}{path}")).call().map_err(|_| "the app did not answer".to_string())?;
    let mut body = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(response.into_reader(), 4 << 20), &mut body).map_err(|e| e.to_string())?;
    serde_json::from_slice(&body).map_err(|_| "the app's answer was not JSON".to_string())
}

struct WsApp(tungstenite::WebSocket<std::net::TcpStream>);

impl AppSocket for WsApp {
    fn send(&mut self, text: &str) -> Result<(), String> {
        self.0.send(tungstenite::Message::text(text)).map_err(|e| e.to_string())
    }
    fn recv(&mut self, wait: Duration) -> Recv {
        let _ = self.0.get_ref().set_read_timeout(Some(wait));
        loop {
            return match self.0.read() {
                Ok(tungstenite::Message::Text(t)) => Recv::Msg(t.to_string()),
                Ok(tungstenite::Message::Close(_)) => Recv::Closed,
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Recv::Idle,
                Err(_) => Recv::Closed,
            };
        }
    }
}

impl AppLink for LocalLink {
    fn connect(&self, port: u16) -> Result<Box<dyn AppSocket>, String> {
        let url = get_json(port, "/json/version")?.get("webSocketDebuggerUrl").and_then(Value::as_str).unwrap_or("").to_string();
        // Only this port on this computer: the answer cannot point the connection anywhere else.
        if !url.starts_with(&format!("ws://127.0.0.1:{port}/")) {
            return Err("the app named another address".to_string());
        }
        let stream = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(5)).map_err(|e| e.to_string())?;
        let _ = stream.set_nodelay(true);
        let config = tungstenite::protocol::WebSocketConfig { max_message_size: Some(MAX_FROM_APP), max_frame_size: Some(MAX_FROM_APP), ..Default::default() };
        let (socket, _) = tungstenite::client::client_with_config(url.as_str(), stream, Some(config)).map_err(|e| e.to_string())?;
        Ok(Box::new(WsApp(socket)))
    }

    fn pages(&self, port: u16) -> Result<Vec<Page>, String> {
        let list = get_json(port, "/json/list")?;
        let text = |t: &Value, k: &str| t.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Ok(list
            .as_array()
            .map(|a| a.iter().filter(|t| t.get("type").and_then(Value::as_str) == Some("page")).map(|t| Page { id: text(t, "id"), title: text(t, "title"), url: text(t, "url") }).collect())
            .unwrap_or_default())
    }
}

// ---- the one hub of this app -------------------------------------------------------------------------------------------

static GLOBAL: std::sync::OnceLock<Arc<Hub>> = std::sync::OnceLock::new();

/// The hub the app uses: the real debug door, the system clock.
pub fn global() -> Arc<Hub> {
    GLOBAL
        .get_or_init(|| {
            let now = Box::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0));
            Arc::new(Hub::new(Arc::new(LocalLink), now))
        })
        .clone()
}

impl Hub {
    /// Makes sure the relay runs in the computer and this hub serves its pipe. Refused when the computer cannot start it.
    pub fn ensure(&self, sandbox: &dyn crate::potato::sandbox::Sandbox) -> Result<(), crate::potato::sandbox::SandboxError> {
        if self.alive() {
            return Ok(());
        }
        self.start(sandbox.cdp_open()?);
        if !self.wait_ready(Duration::from_secs(10)) {
            self.shutdown();
            return Err(crate::potato::sandbox::SandboxError::new("SANDBOX_CDP_FAILED", "The computer's link to the app did not start."));
        }
        Ok(())
    }
}

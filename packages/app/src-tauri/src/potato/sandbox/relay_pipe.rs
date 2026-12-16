//! The host's side of the key relay's pipe. `pm-sbx-key-relay` is a root program in the computer that listens on a loopback address
//! there and hands every request it gets to the host, over its stdin and stdout, one JSON line each way (like the secret hub, and for
//! the same reason: the computer cannot reach the PC, so there is no port on the PC for anything to call).
//!
//! This file is frames only. It never opens a connection and holds no key: a request goes to a `Forward` (`potato/key_relay.rs`, which
//! checks the token, adds the key and calls the provider), and what that gives back is written to the pipe. Everything here is bounded:
//! four requests at once (a fifth is told 429), a body of 16 MB at most, a few half-read requests, lines of 64 KB of data at most.
//!
//! Frames (bodies are base64):
//!   guest to host  `{"t":"req","id","method","path","headers":[[n,v]],"token","len"}`, then `{"t":"body","id","data"}`*, `{"t":"bodyend","id"}`
//!                  `{"t":"cancel","id"}` when the program's client hung up: the host stops reading the provider for it
//!   host to guest  `{"t":"head","id","status","headers"}`, `{"t":"chunk","id","data"}`*, `{"t":"end","id"}` or `{"t":"err","id","status","body"}`

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use parking_lot::Mutex;
use serde_json::{json, Value};

use super::wsl::{Pipe, WslError};

/// The program, installed by the base recipe and by the guest refresh.
pub const RELAY_PATH: &str = "/usr/local/sbin/pm-sbx-key-relay";
pub const MAX_BODY: usize = 16 * 1024 * 1024;
pub const MAX_ACTIVE: usize = 4;
const CHUNK: usize = 64 * 1024;
const MAX_PENDING: usize = 8;
const PENDING_LIFE: Duration = Duration::from_secs(120);
const MAX_HEADERS: usize = 100;
const MAX_HEADER_BYTES: usize = 8 * 1024;
const POLL: Duration = Duration::from_millis(50);

/// What the computer asked for. The token is the one the app gave this turn's program; the key is not here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub token: String,
}

/// What goes back, in order: one `Head`, any number of `Chunk`, then `End`; or just one `Err`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Head { status: u16, headers: Vec<(String, String)> },
    Chunk(Vec<u8>),
    End,
    Err { status: u16, body: String },
}

/// Whoever answers requests. `reply` returns `false` when the computer's side is gone: stop then.
pub trait Forward: Send + Sync {
    fn forward(&self, request: Request, body: Vec<u8>, reply: &mut dyn FnMut(Reply) -> bool);
    /// Asked when a request line arrives, before any of its body is read: `false` is a 401 and nothing is buffered.
    fn allowed(&self, _token: &str) -> bool {
        true
    }
    /// The pipe ended (the computer stopped, the program died, or `Relay::stop`): nothing is listening any more.
    fn closed(&self) {}
}

struct Pending {
    request: Request,
    len: usize,
    body: Vec<u8>,
    started: Instant,
}

/// The thread that owns the pipe. Dropping it, or `stop`, closes the program's stdin: it exits.
pub struct Relay {
    ready: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    pub fn start(pipe: Box<dyn Pipe>, forward: Arc<dyn Forward>) -> Relay {
        let alive = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(false));
        let (a, s, r) = (alive.clone(), stop.clone(), ready.clone());
        let thread = std::thread::spawn(move || run(pipe, forward, s, a, r));
        Relay { ready, alive, stop, thread: Some(thread) }
    }

    /// The program says `{"t":"ready"}` once it listens. `false`: it did not in time (or it ended).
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
        self.alive.load(Ordering::SeqCst)
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop();
    }
}

fn line_of(value: Value) -> String {
    value.to_string()
}

fn err_line(id: u64, status: u16, message: &str) -> String {
    line_of(json!({ "t": "err", "id": id, "status": status, "body": json!({ "error": { "message": message, "type": "relay_error" } }).to_string() }))
}

fn headers_of(value: Option<&Value>) -> Option<Vec<(String, String)>> {
    let rows = value?.as_array()?;
    if rows.len() > MAX_HEADERS {
        return None;
    }
    rows.iter()
        .map(|row| {
            let pair = row.as_array()?;
            let (name, value) = (pair.first()?.as_str()?, pair.get(1)?.as_str()?);
            (name.len() <= 256 && value.len() <= MAX_HEADER_BYTES).then(|| (name.to_string(), value.to_string()))
        })
        .collect()
}

fn run(mut pipe: Box<dyn Pipe>, forward: Arc<dyn Forward>, stop: Arc<AtomicBool>, alive: Arc<AtomicBool>, ready: Arc<AtomicBool>) {
    let (out, outgoing) = mpsc::sync_channel::<String>(64);
    let active = Arc::new(AtomicUsize::new(0));
    // Requests being answered, and whether the program hung up on each.
    let running: Arc<Mutex<HashMap<u64, bool>>> = Arc::new(Mutex::new(HashMap::new()));
    let mut pending: HashMap<u64, Pending> = HashMap::new();
    // Refusals the full queue had no room for: they are written first, so a refusal is never lost.
    let mut backlog: Vec<String> = Vec::new();
    'life: loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        for line in backlog.drain(..) {
            if pipe.send(&line).is_err() {
                break 'life;
            }
        }
        while let Ok(line) = outgoing.try_recv() {
            if pipe.send(&line).is_err() {
                break 'life;
            }
        }
        let line = match pipe.recv(POLL) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(WslError::Timeout) => {
                pending.retain(|_, p| p.started.elapsed() < PENDING_LIFE);
                continue;
            }
            Err(_) => break,
        };
        let Ok(frame) = serde_json::from_str::<Value>(&line) else { continue };
        if frame.get("t").and_then(Value::as_str) == Some("ready") {
            ready.store(true, Ordering::SeqCst);
            continue;
        }
        let Some(id) = frame.get("id").and_then(Value::as_u64) else { continue };
        let mut tell = |status: u16, message: &str| {
            if let Err(mpsc::TrySendError::Full(lost)) = out.try_send(err_line(id, status, message)) {
                if backlog.len() < 256 {
                    backlog.push(lost);
                }
            }
        };
        match frame.get("t").and_then(Value::as_str) {
            Some("req") => {
                let method = frame.get("method").and_then(Value::as_str).unwrap_or("");
                let path = frame.get("path").and_then(Value::as_str).unwrap_or("");
                let token = frame.get("token").and_then(Value::as_str).unwrap_or("");
                let len = frame.get("len").and_then(Value::as_u64).unwrap_or(0) as usize;
                let headers = headers_of(frame.get("headers"));
                if pending.contains_key(&id) || pending.len() >= MAX_PENDING {
                    tell(429, "Too many requests at once.");
                } else if len > MAX_BODY {
                    tell(413, "That request is too big.");
                } else if headers.is_some() && token.len() <= 256 && !forward.allowed(token) {
                    tell(401, "Not allowed.");
                } else if let (Some(headers), true, true) = (headers, method.len() <= 8, path.len() <= 4096 && token.len() <= 256) {
                    pending.insert(id, Pending { request: Request { method: method.to_string(), path: path.to_string(), headers, token: token.to_string() }, len, body: Vec::new(), started: Instant::now() });
                } else {
                    tell(400, "That request is not allowed.");
                }
            }
            Some("body") => {
                let Some(entry) = pending.get_mut(&id) else { continue };
                let data = frame.get("data").and_then(Value::as_str).and_then(|d| B64.decode(d).ok());
                match data {
                    Some(bytes) if entry.body.len() + bytes.len() <= entry.len.min(MAX_BODY) => entry.body.extend_from_slice(&bytes),
                    Some(_) => {
                        pending.remove(&id);
                        tell(413, "That request is too big.");
                    }
                    None => {
                        pending.remove(&id);
                        tell(400, "That request is not allowed.");
                    }
                }
            }
            Some("cancel") => {
                pending.remove(&id);
                if let Some(flag) = running.lock().get_mut(&id) {
                    *flag = true;
                }
            }
            Some("bodyend") => {
                let Some(done) = pending.remove(&id) else { continue };
                if done.body.len() != done.len {
                    tell(400, "That request is not allowed.");
                } else if active.fetch_add(1, Ordering::SeqCst) >= MAX_ACTIVE {
                    active.fetch_sub(1, Ordering::SeqCst);
                    tell(429, "Too many requests at once.");
                } else {
                    let (forward, out, active, running) = (forward.clone(), out.clone(), active.clone(), running.clone());
                    running.lock().insert(id, false);
                    std::thread::spawn(move || {
                        let mut finished = false;
                        forward.forward(done.request, done.body, &mut |reply| {
                            if running.lock().get(&id) == Some(&true) {
                                return false;
                            }
                            let ended = matches!(reply, Reply::End | Reply::Err { .. });
                            let sent = frames(id, reply).into_iter().all(|line| out.send(line).is_ok());
                            finished |= ended;
                            sent
                        });
                        let hung_up = running.lock().remove(&id) == Some(true);
                        if !finished && !hung_up {
                            let _ = out.send(err_line(id, 502, "The provider did not answer."));
                        }
                        active.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            }
            _ => {}
        }
    }
    alive.store(false, Ordering::SeqCst);
    drop(outgoing);
    pipe.stop();
    forward.closed();
}

fn frames(id: u64, reply: Reply) -> Vec<String> {
    match reply {
        Reply::Head { status, headers } => vec![line_of(json!({ "t": "head", "id": id, "status": status, "headers": headers }))],
        Reply::Chunk(data) => data.chunks(CHUNK).map(|piece| line_of(json!({ "t": "chunk", "id": id, "data": B64.encode(piece) }))).collect(),
        Reply::End => vec![line_of(json!({ "t": "end", "id": id }))],
        Reply::Err { status, body } => vec![line_of(json!({ "t": "err", "id": id, "status": status, "body": body }))],
    }
}

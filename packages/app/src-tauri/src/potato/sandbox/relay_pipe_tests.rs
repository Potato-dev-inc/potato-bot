//! The key relay's pipe, against a fake pipe and a fake forwarder: frames in and out, the limits, and that nothing outlives the pipe.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use parking_lot::Mutex;
use serde_json::{json, Value};

use super::relay_pipe::*;
use super::wsl::{Pipe, WslError};

struct FakePipe {
    from_guest: Receiver<String>,
    to_guest: Sender<String>,
    stopped: Arc<AtomicBool>,
}

impl Pipe for FakePipe {
    fn send(&mut self, line: &str) -> Result<(), WslError> {
        self.to_guest.send(line.to_string()).map_err(|_| WslError::Start("closed".into()))
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        match self.from_guest.recv_timeout(timeout) {
            Ok(line) => Ok(Some(line)),
            Err(RecvTimeoutError::Timeout) => Err(WslError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Ok(None),
        }
    }
    fn alive(&mut self) -> bool {
        !self.stopped.load(Ordering::SeqCst)
    }
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// The program's side: lines it writes to the host, and the lines the host wrote back.
struct Guest {
    to_host: Sender<String>,
    answers: Receiver<String>,
    stopped: Arc<AtomicBool>,
}

fn rig(forward: Arc<dyn Forward>) -> (Relay, Guest) {
    let (to_host, from_guest) = channel();
    let (to_guest, answers) = channel();
    let stopped = Arc::new(AtomicBool::new(false));
    let relay = Relay::start(Box::new(FakePipe { from_guest, to_guest, stopped: stopped.clone() }), forward);
    (relay, Guest { to_host, answers, stopped })
}

impl Guest {
    fn say(&self, frame: Value) {
        self.to_host.send(frame.to_string()).unwrap();
    }
    fn request(&self, id: u64, token: &str, body: &[u8]) {
        self.say(json!({ "t": "req", "id": id, "method": "POST", "path": "/chat/completions", "headers": [["content-type", "application/json"]], "token": token, "len": body.len() }));
        for piece in body.chunks(60_000) {
            self.say(json!({ "t": "body", "id": id, "data": B64.encode(piece) }));
        }
        self.say(json!({ "t": "bodyend", "id": id }));
    }
    fn hear(&self) -> Value {
        serde_json::from_str(&self.answers.recv_timeout(Duration::from_secs(10)).expect("a frame from the host")).unwrap()
    }
}

/// Answers every request with a head, a 100 KB chunk and an end; keeps what it was asked.
#[derive(Default)]
struct Echo {
    asked: Mutex<Vec<(Request, Vec<u8>)>>,
    closed: AtomicBool,
}

impl Forward for Echo {
    fn forward(&self, request: Request, body: Vec<u8>, reply: &mut dyn FnMut(Reply) -> bool) {
        self.asked.lock().push((request, body));
        reply(Reply::Head { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())] });
        reply(Reply::Chunk(vec![b'x'; 100_000]));
        reply(Reply::End);
    }
    fn closed(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_request_goes_to_the_forwarder_whole_and_the_answer_comes_back_in_small_frames() {
    let echo = Arc::new(Echo::default());
    let (relay, guest) = rig(echo.clone());
    guest.say(json!({ "t": "ready" }));
    assert!(relay.wait_ready(Duration::from_secs(5)));
    let body = vec![7u8; 130_000];
    guest.request(7, "tok", &body);
    let head = guest.hear();
    assert_eq!((head["t"].as_str(), head["id"].as_u64(), head["status"].as_u64()), (Some("head"), Some(7), Some(200)));
    assert_eq!(head["headers"], json!([["content-type", "text/event-stream"]]));
    let mut got = Vec::new();
    let mut frames = 0;
    loop {
        let frame = guest.hear();
        match frame["t"].as_str() {
            Some("chunk") => {
                let piece = B64.decode(frame["data"].as_str().unwrap()).unwrap();
                assert!(piece.len() <= 64 * 1024, "a frame holds 64 KB at most");
                got.extend(piece);
                frames += 1;
            }
            Some("end") => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((got.len(), frames), (100_000, 2));
    let asked = echo.asked.lock();
    assert_eq!((asked[0].0.method.as_str(), asked[0].0.path.as_str(), asked[0].0.token.as_str()), ("POST", "/chat/completions", "tok"));
    assert_eq!(asked[0].1, body, "the body arrived in order and whole");
}

/// Holds every request until released, so a test can have several at once.
struct Held {
    started: AtomicUsize,
    release: Mutex<Receiver<()>>,
}

impl Forward for Held {
    fn forward(&self, _request: Request, _body: Vec<u8>, reply: &mut dyn FnMut(Reply) -> bool) {
        self.started.fetch_add(1, Ordering::SeqCst);
        let _ = self.release.lock().recv_timeout(Duration::from_secs(10));
        reply(Reply::End);
    }
}

#[test]
fn the_fifth_request_at_once_is_told_429_and_the_others_still_end() {
    let (release, rx) = channel();
    let held = Arc::new(Held { started: AtomicUsize::new(0), release: Mutex::new(rx) });
    let (_relay, guest) = rig(held.clone());
    for id in 1..=4 {
        guest.request(id, "t", b"{}");
    }
    let start = std::time::Instant::now();
    while held.started.load(Ordering::SeqCst) < 4 && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    guest.request(5, "t", b"{}");
    let refused = guest.hear();
    assert_eq!((refused["t"].as_str(), refused["id"].as_u64(), refused["status"].as_u64()), (Some("err"), Some(5), Some(429)));
    assert!(refused["body"].as_str().unwrap().contains("Too many requests"));
    for _ in 0..4 {
        release.send(()).unwrap();
    }
    let mut ended = Vec::new();
    for _ in 0..4 {
        let frame = guest.hear();
        assert_eq!(frame["t"], "end");
        ended.push(frame["id"].as_u64().unwrap());
    }
    ended.sort();
    assert_eq!(ended, vec![1, 2, 3, 4]);
}

#[test]
fn a_body_over_the_cap_or_longer_than_declared_or_not_base64_never_reaches_the_forwarder() {
    let echo = Arc::new(Echo::default());
    let (_relay, guest) = rig(echo.clone());
    guest.say(json!({ "t": "req", "id": 1, "method": "POST", "path": "/x", "headers": [], "token": "t", "len": MAX_BODY + 1 }));
    assert_eq!(guest.hear()["status"], 413);
    guest.say(json!({ "t": "req", "id": 2, "method": "POST", "path": "/x", "headers": [], "token": "t", "len": 3 }));
    guest.say(json!({ "t": "body", "id": 2, "data": B64.encode(b"abcdef") }));
    assert_eq!(guest.hear()["status"], 413, "more than it said it would send");
    guest.say(json!({ "t": "req", "id": 3, "method": "POST", "path": "/x", "headers": [], "token": "t", "len": 3 }));
    guest.say(json!({ "t": "body", "id": 3, "data": "***not base64***" }));
    assert_eq!(guest.hear()["status"], 400);
    guest.say(json!({ "t": "req", "id": 4, "method": "POST", "path": "/x", "headers": [], "token": "t", "len": 3 }));
    guest.say(json!({ "t": "bodyend", "id": 4 }));
    assert_eq!(guest.hear()["status"], 400, "less than it said it would send");
    guest.say(json!({ "t": "req", "id": 5, "method": "POST", "path": "/x", "headers": [["a"]], "token": "t", "len": 0 }));
    assert_eq!(guest.hear()["status"], 400, "a header that is not a pair");
    assert!(echo.asked.lock().is_empty());
}

#[test]
fn a_forwarder_that_ends_without_an_answer_is_a_502_and_garbage_lines_are_ignored() {
    struct Silent;
    impl Forward for Silent {
        fn forward(&self, _r: Request, _b: Vec<u8>, _reply: &mut dyn FnMut(Reply) -> bool) {}
    }
    let (_relay, guest) = rig(Arc::new(Silent));
    guest.to_host.send("not json".into()).unwrap();
    guest.say(json!({ "t": "nonsense", "id": 1 }));
    guest.say(json!({ "t": "body", "id": 99, "data": "AA==" }));
    guest.request(8, "t", b"{}");
    let frame = guest.hear();
    assert_eq!((frame["t"].as_str(), frame["id"].as_u64(), frame["status"].as_u64()), (Some("err"), Some(8), Some(502)));
}

#[test]
fn a_closed_pipe_ends_the_relay_and_tells_the_forwarder() {
    let echo = Arc::new(Echo::default());
    let (relay, guest) = rig(echo.clone());
    assert!(relay.alive());
    let Guest { to_host, answers: _answers, stopped } = guest;
    drop(to_host);
    let start = std::time::Instant::now();
    while relay.alive() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!relay.alive() && echo.closed.load(Ordering::SeqCst) && stopped.load(Ordering::SeqCst), "the program is stopped and the tokens go");
}

#[test]
fn stopping_the_relay_stops_the_program() {
    let echo = Arc::new(Echo::default());
    let (mut relay, guest) = rig(echo.clone());
    relay.stop();
    assert!(guest.stopped.load(Ordering::SeqCst) && echo.closed.load(Ordering::SeqCst) && !relay.alive());
}

#[test]
fn this_file_of_the_sandbox_folder_names_no_secret_and_no_internet_address() {
    let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/potato/sandbox/relay_pipe.rs")).unwrap();
    let code = text.split("#[cfg(test)]\nmod").next().unwrap();
    for needle in ["https://", "expose", "secrets::", "read_secret", "potato_relay_key", "std::process", "Command::"] {
        assert!(!code.contains(needle), "relay_pipe.rs has {needle}");
    }
}

#[test]
fn a_request_with_a_bad_token_is_refused_on_its_first_line_and_its_body_is_never_kept() {
    struct Picky(Echo);
    impl Forward for Picky {
        fn forward(&self, r: Request, b: Vec<u8>, reply: &mut dyn FnMut(Reply) -> bool) {
            self.0.forward(r, b, reply)
        }
        fn allowed(&self, token: &str) -> bool {
            token == "good"
        }
    }
    let picky = Arc::new(Picky(Echo::default()));
    let (_relay, guest) = rig(picky.clone());
    // eight half-sent requests of 16 MB with a wrong token: the old code held them all until the 120 s limit
    for id in 1..=9u64 {
        guest.say(json!({ "t": "req", "id": id, "method": "POST", "path": "/x", "headers": [], "token": "wrong", "len": MAX_BODY }));
        let frame = guest.hear();
        assert_eq!((frame["id"].as_u64(), frame["status"].as_u64()), (Some(id), Some(401)), "{frame}");
        guest.say(json!({ "t": "body", "id": id, "data": B64.encode(vec![1u8; 50_000]) }));
    }
    // a good one still gets in, because none of the others holds a slot
    guest.request(20, "good", b"{}");
    assert_eq!(guest.hear()["t"], "head");
    assert_eq!(picky.0.asked.lock().len(), 1);
}

#[test]
fn a_cancel_frame_makes_the_forwarders_reply_return_false_and_nothing_more_is_written() {
    struct Endless {
        stopped: AtomicBool,
        started: AtomicBool,
    }
    impl Forward for Endless {
        fn forward(&self, _r: Request, _b: Vec<u8>, reply: &mut dyn FnMut(Reply) -> bool) {
            reply(Reply::Head { status: 200, headers: vec![] });
            self.started.store(true, Ordering::SeqCst);
            for _ in 0..500 {
                if !reply(Reply::Chunk(vec![b'x'; 10])) {
                    self.stopped.store(true, Ordering::SeqCst);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    let endless = Arc::new(Endless { stopped: AtomicBool::new(false), started: AtomicBool::new(false) });
    let (_relay, guest) = rig(endless.clone());
    guest.request(5, "t", b"{}");
    assert_eq!(guest.hear()["t"], "head");
    assert_eq!(guest.hear()["t"], "chunk");
    guest.say(json!({ "t": "cancel", "id": 5 }));
    let start = std::time::Instant::now();
    while !endless.stopped.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(endless.stopped.load(Ordering::SeqCst), "the forwarder was told to stop");
    // no err frame is written for a request the program gave up on
    std::thread::sleep(Duration::from_millis(100));
    let mut last = None;
    while let Ok(line) = guest.answers.try_recv() {
        last = Some(serde_json::from_str::<Value>(&line).unwrap());
    }
    assert!(last.as_ref().is_none_or(|f| f["t"] == "chunk"), "{last:?}");
}

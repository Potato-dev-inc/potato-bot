//! The key relay: the token rules, the path and header rules, what goes to the provider and what comes back. Fake upstreams on
//! 127.0.0.1 only, and obviously fake keys built from pieces. The security tests here are never deleted: the key reaches the provider and
//! nobody else, a wrong or old token gets nothing, and the program never chooses where a request goes.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use super::fake_http::{serve, Reply as Http, Server};
use super::key_relay::*;
use super::providers::{self, Input, Kind, Provider};
use super::sandbox::relay_pipe::{Forward, Reply, Request};

fn fake_key_for(id: &str) -> String {
    format!("{}{}-{id}", "sk-fake", "-relay")
}

struct Rig {
    dir: PathBuf,
    relay: KeyRelay,
    now: Arc<AtomicI64>,
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-keyrelay-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A relay whose calls all go to `upstream` (a debug-build test hook), with a key per provider id and a clock a test moves.
fn rig(name: &str, upstream: &str) -> Rig {
    let dir = scratch(name);
    let now = Arc::new(AtomicI64::new(1_000));
    let clock = now.clone();
    let relay = KeyRelay::new(dir.clone(), Box::new(|id: &str| RelayKey::new(fake_key_for(id))), Box::new(move || clock.load(Ordering::SeqCst))).with_test_upstream(upstream);
    Rig { dir, relay, now }
}

fn add(rig: &Rig, kind: Kind) -> Provider {
    providers::add(&rig.dir, &Input { name: "Fake AI".into(), kind, base_url: "https://fake.example.com/v1".into(), model: "fake-1".into() }, 1).unwrap()
}

/// Saves that `agent` of `bot` has `provider` picked (a request checks that) and mints its token.
fn token_for(relay: &KeyRelay, dir: &std::path::Path, bot: &str, agent: &str, provider: &str) -> String {
    bind(dir, bot, agent, Some(provider));
    relay.mint(bot, agent, provider)
}

fn bind(dir: &std::path::Path, bot: &str, agent: &str, provider: Option<&str>) {
    super::bot_settings::update(dir, bot, |s| {
        s.custom_agents.retain(|a| a.id != agent);
        s.custom_agents.push(super::custom_agents::CustomAgent { id: agent.into(), label: "A".into(), toml: String::new(), fingerprint: String::new(), approved_at: 1, provider: provider.map(str::to_string) });
        Ok(())
    })
    .unwrap();
}

fn run(relay: &KeyRelay, token: &str, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<Reply> {
    let request = Request { method: method.into(), path: path.into(), headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(), token: token.into() };
    let mut replies = Vec::new();
    relay.forward(request, body.to_vec(), &mut |r| {
        replies.push(r);
        true
    });
    replies
}

/// The status and the whole body of what the program would see.
fn answer(replies: &[Reply]) -> (u16, String) {
    let mut status = 0;
    let mut body = Vec::new();
    for reply in replies {
        match reply {
            Reply::Head { status: s, .. } => status = *s,
            Reply::Chunk(data) => body.extend_from_slice(data),
            Reply::End => {}
            Reply::Err { status: s, body: b } => {
                status = *s;
                body.extend_from_slice(b.as_bytes());
            }
        }
    }
    (status, String::from_utf8_lossy(&body).to_string())
}

fn ok_server() -> Server {
    serve(|_| Http::json(200, r#"{"data":[]}"#))
}

#[test]
fn a_wrong_token_gets_a_bare_401_and_the_provider_is_never_called() {
    let server = ok_server();
    let rig = rig("wrong", &server.base());
    let provider = add(&rig, Kind::Openai);
    let good = token_for(&rig.relay, &rig.dir, "nimbus", "scribe", &provider.id);
    let bad: Vec<String> = vec![String::new(), "nope".into(), "0".repeat(64), good[..63].to_string(), format!("{good}0")];
    for token in &bad {
        let (status, body) = answer(&run(&rig.relay, token, "GET", "/models", &[], b""));
        assert_eq!(status, 401, "{token}");
        assert!(body.contains("Not allowed.") && !body.contains(&provider.id), "{body}");
    }
    assert!(server.requests().is_empty());
}

#[test]
fn a_token_works_for_its_own_provider_only() {
    let seen = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    let server = serve(move |req| {
        log.lock().push(req.header("authorization").unwrap_or("").to_string());
        Http::json(200, "{}")
    });
    let rig = rig("bound", &server.base());
    let (a, b) = (add(&rig, Kind::Openai), add(&rig, Kind::Openai));
    let token_a = token_for(&rig.relay, &rig.dir, "nimbus", "scribe", &a.id);
    assert_eq!(answer(&run(&rig.relay, &token_a, "GET", "/models", &[], b"")).0, 200);
    assert_eq!(*seen.lock(), vec![format!("Bearer {}", fake_key_for(&a.id))], "the key of A, never the key of B");
    assert!(!seen.lock().iter().any(|h| h.contains(&fake_key_for(&b.id))));
}

#[test]
fn a_token_dies_when_revoked_when_old_or_when_the_pipe_closes_and_wrong_guesses_never_cost_a_live_one() {
    let server = ok_server();
    let rig = rig("dies", &server.base());
    let provider = add(&rig, Kind::Openai);
    let call = |t: &str| answer(&run(&rig.relay, t, "GET", "/models", &[], b"")).0;
    let t = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    assert_eq!(call(&t), 200);
    rig.relay.revoke(&t);
    assert_eq!(call(&t), 401, "revoked");
    let t = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    rig.now.fetch_add(TOKEN_LIFE_MS + 1, Ordering::SeqCst);
    assert_eq!(call(&t), 401, "expired");
    let t = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    rig.relay.closed();
    assert_eq!(call(&t), 401, "the pipe closed");
    assert_eq!(rig.relay.live_tokens(), 0);
    let t = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    for _ in 0..200 {
        assert_eq!(call("guess"), 401);
        assert!(!rig.relay.allowed("guess"));
    }
    assert_eq!(call(&t), 200, "anyone in the computer can send wrong tokens; the turn's own token is not theirs to end");
    assert!(rig.relay.allowed(&t));
}

#[test]
fn only_plain_paths_and_get_or_post_get_through() {
    let server = ok_server();
    let rig = rig("paths", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    for path in [
        "chat/completions", "", "/../etc/passwd", "/v1/../x", "//evil.example.com/x", "/a//b", "/a\\b", "/a@evil.example.com", "http://evil.example.com/x", "/x%2e%2e/y", "/x%2E%2E/y", "/a%2fb",
        "/a%2Fb", "/a b", "/a\r\nHost: evil", "/a#frag", "/ü", &format!("/{}", "a".repeat(2100)),
    ] {
        assert_eq!(answer(&run(&rig.relay, &token, "GET", path, &[], b"")).0, 400, "{path:?}");
    }
    for method in ["DELETE", "PUT", "PATCH", "CONNECT", "get", "POST"] {
        assert_eq!(answer(&run(&rig.relay, &token, method, "/models", &[], b"")).0, 405, "{method}");
    }
    assert_eq!(answer(&run(&rig.relay, &token, "GET", "/chat/completions", &[], b"")).0, 405, "chat takes POST only");
    // Only the model routes: no files, batches, fine-tunes, admin routes, or other routes below a model route.
    for path in [
        "/files", "/v1/files", "/v1/files/file-1/content", "/batches", "/fine_tuning/jobs", "/v1/organization/api_keys", "/models/gpt-4", "/v1/models/gemini:generateContent", "/v1/v1/models",
        "/messages", "/v1/messages/batches", "/assistants", "/images/generations", "/audio/speech", "/chat/completions/x", "/Models",
    ] {
        assert_eq!(answer(&run(&rig.relay, &token, "GET", path, &[], b"")).0, 400, "{path}");
        assert_eq!(answer(&run(&rig.relay, &token, "POST", path, &[], b"{}")).0, 400, "{path}");
    }
    assert!(server.requests().is_empty(), "none of these reached the provider");
    for path in ["/models", "/v1/models", "/models?limit=5"] {
        assert_eq!(answer(&run(&rig.relay, &token, "GET", path, &[], b"")).0, 200, "{path}");
    }
    for path in ["/chat/completions?stream=true&x=a/b", "/v1/chat/completions", "/responses", "/v1/responses", "/embeddings", "/v1/embeddings"] {
        assert_eq!(answer(&run(&rig.relay, &token, "POST", path, &[], b"{}")).0, 200, "{path}");
    }
    let anthropic = add(&rig, Kind::Anthropic);
    let token = token_for(&rig.relay, &rig.dir, "b", "c", &anthropic.id);
    for path in ["/v1/messages", "/v1/messages/count_tokens", "/messages?beta=true"] {
        assert_eq!(answer(&run(&rig.relay, &token, "POST", path, &[], b"{}")).0, 200, "{path}");
    }
    assert_eq!(answer(&run(&rig.relay, &token, "GET", "/v1/models", &[], b"")).0, 200);
    assert_eq!(answer(&run(&rig.relay, &token, "POST", "/chat/completions", &[], b"{}")).0, 400, "an Anthropic provider has no chat route");
}

#[test]
fn headers_the_program_may_not_choose_are_dropped_and_the_providers_auth_is_added() {
    let server = ok_server();
    let rig = rig("headers", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let sent = [
        ("Authorization", "Bearer the-program-token"),
        ("x-api-key", "the-program-token"),
        ("Cookie", "a=b"),
        ("Host", "evil.example.com"),
        ("Proxy-Authorization", "x"),
        ("proxy-foo", "x"),
        ("X-Forwarded-For", "1.2.3.4"),
        ("x-forwarded-host", "evil"),
        ("Forwarded", "for=1.2.3.4"),
        ("Connection", "keep-alive"),
        ("Content-Type", "application/json"),
        ("X-HTTP-Method-Override", "DELETE"),
        ("x-http-method", "DELETE"),
        ("X-Method-Override", "PUT"),
        ("X-Custom", "kept"),
        ("Bad\nName", "x"),
        ("X-Bad-Value", "a\r\nInjected: yes"),
    ];
    assert_eq!(answer(&run(&rig.relay, &token, "POST", "/chat/completions", &sent, br#"{"a":1}"#)).0, 200);
    let got = server.requests().remove(0);
    assert_eq!((got.method.as_str(), got.path.as_str(), got.body.as_str()), ("POST", "/chat/completions", r#"{"a":1}"#));
    assert_eq!(got.header("authorization"), Some(format!("Bearer {}", fake_key_for(&provider.id)).as_str()));
    for name in ["x-http-method-override", "x-http-method", "x-method-override", "x-api-key", "cookie", "proxy-authorization", "proxy-foo", "x-forwarded-for", "x-forwarded-host", "forwarded", "injected"] {
        assert!(got.header(name).is_none(), "{name} was passed on");
    }
    assert_eq!((got.header("content-type"), got.header("x-custom")), (Some("application/json"), Some("kept")));
    assert!(got.header("host").is_some_and(|h| h.starts_with("127.0.0.1")), "the host is the provider's, not the program's");
}

#[test]
fn the_anthropic_kind_sends_x_api_key_only_and_keeps_its_version() {
    let server = ok_server();
    let rig = rig("anthropic", &server.base());
    let provider = add(&rig, Kind::Anthropic);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    run(&rig.relay, &token, "POST", "/v1/messages", &[("anthropic-version", "2023-06-01"), ("anthropic-beta", "x-1"), ("authorization", "Bearer theirs")], b"{}");
    run(&rig.relay, &token, "POST", "/v1/messages", &[], b"{}");
    let seen = server.requests();
    let key = fake_key_for(&provider.id);
    for got in &seen {
        assert_eq!(got.header("x-api-key"), Some(key.as_str()));
        assert!(got.header("authorization").is_none(), "the key is sent once, as the provider's own header");
    }
    assert_eq!((seen[0].header("anthropic-beta"), seen[0].header("anthropic-version")), (Some("x-1"), Some("2023-06-01")));
    assert_eq!(seen[1].header("anthropic-version"), Some("2023-06-01"), "a default version is added when the program sent none");
}

#[test]
fn a_redirect_is_never_followed() {
    let elsewhere = ok_server();
    let target = format!("{}/stolen", elsewhere.base());
    let server = serve(move |_| Http::redirect(302, &target));
    let rig = rig("redirect", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let (status, body) = answer(&run(&rig.relay, &token, "GET", "/models", &[], b""));
    assert_eq!(status, 502, "{body}");
    assert!(elsewhere.requests().is_empty(), "the key would have gone there");
    assert!(!body.contains("/stolen"));
}

#[test]
fn the_providers_error_text_is_cut_and_the_key_is_taken_out_of_it() {
    let server = serve(|req| {
        let echoed = req.header("authorization").unwrap_or("").to_string();
        Http::json(401, &format!(r#"{{"error":"bad key {echoed}"}}"#)).with("X-Echo", &echoed).with("Set-Cookie", "s=1")
    });
    let rig = rig("scrub", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let replies = run(&rig.relay, &token, "POST", "/chat/completions", &[], b"{}");
    let (status, body) = answer(&replies);
    assert_eq!(status, 401);
    assert!(body.contains("[hidden]") && !body.contains(&fake_key_for(&provider.id)), "{body}");
    let Reply::Head { headers, .. } = &replies[0] else { panic!("{replies:?}") };
    assert!(headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("x-echo") && v.contains("[hidden]")));
    assert!(!headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("set-cookie") || v.contains(&fake_key_for(&provider.id))));
}

#[test]
fn a_streamed_answer_comes_back_piece_by_piece_in_order() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let mut buf = [0u8; 1024];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            seen.extend_from_slice(&buf[..n]);
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
        for piece in ["data: one\n\n", "data: two\n\n", "data: three\n\n"] {
            stream.write_all(piece.as_bytes()).unwrap();
            stream.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    });
    let rig = rig("stream", &format!("http://127.0.0.1:{port}"));
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let replies = run(&rig.relay, &token, "GET", "/models", &[], b"");
    assert!(matches!(&replies[0], Reply::Head { status: 200, headers } if headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("content-type") && v == "text/event-stream")), "{replies:?}");
    assert!(matches!(replies.last(), Some(Reply::End)));
    let (_, body) = answer(&replies);
    assert!(body.find("one").unwrap() < body.find("two").unwrap() && body.find("two").unwrap() < body.find("three").unwrap(), "{body}");
}

#[test]
fn a_removed_provider_or_a_missing_key_is_a_plain_502() {
    let server = ok_server();
    let rig = rig("gone", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    providers::remove(&rig.dir, &provider.id, &|_| {}).unwrap();
    let (status, body) = answer(&run(&rig.relay, &token, "GET", "/models", &[], b""));
    assert_eq!((status, body.contains("removed")), (502, true), "{body}");
    assert!(server.requests().is_empty());
    // a relay with no key for anything
    let keyless = KeyRelay::new(rig.dir.clone(), Box::new(|_: &str| None), Box::new(|| 5)).with_test_upstream(&server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&keyless, &rig.dir, "b", "a", &provider.id);
    let (status, body) = answer(&run(&keyless, &token, "GET", "/models", &[], b""));
    assert_eq!((status, body.contains("No key")), (502, true), "{body}");
}

#[test]
fn a_saved_address_that_is_not_public_is_refused_before_any_connection() {
    // A relay with NO test upstream, and a providers file written by hand with addresses the save check would have refused.
    let dir = scratch("private");
    for (n, base) in ["https://127.0.0.1/v1", "https://169.254.169.254/latest", "http://example.com/v1", "https://10.1.2.3:8443/v1"].iter().enumerate() {
        let id = format!("pv_0000000{n}");
        let file = serde_json::json!({ "v": 1, "providers": [{ "id": id, "name": "x", "kind": "openai", "baseUrl": base, "model": "m", "addedAt": 1 }] });
        std::fs::write(dir.join("providers.json"), file.to_string()).unwrap();
        let relay = KeyRelay::new(dir.clone(), Box::new(|id: &str| RelayKey::new(fake_key_for(id))), Box::new(|| 5));
        let token = token_for(&relay, &dir, "b", "a", &id);
        let (status, body) = answer(&run(&relay, &token, "GET", "/models", &[], b""));
        assert_eq!(status, 502, "{base}");
        assert!(body.contains("not allowed"), "{base}: {body}");
    }
}

#[test]
fn the_test_button_gives_a_few_fixed_words_never_the_providers_text() {
    for (status, ok, words) in [(200u16, true, "Works"), (401, false, "Key refused"), (403, false, "Key refused"), (404, false, "Reachable, key not checked"), (500, false, "Could not reach it")] {
        let server = serve(move |_| Http::json(status, r#"{"secret":"the provider's own words"}"#));
        let rig = rig("probe", &server.base());
        for kind in [Kind::Openai, Kind::Anthropic] {
            let provider = add(&rig, kind);
            let probe = rig.relay.probe(&provider.id);
            assert_eq!((probe.ok, probe.status, probe.message.as_str()), (ok, status, words));
            assert!(!serde_json::to_string(&probe).unwrap().contains("own words"));
        }
        let paths: Vec<String> = server.requests().iter().map(|r| r.path.clone()).collect();
        assert_eq!(paths, vec!["/models", "/v1/models"], "openai asks /models, anthropic /v1/models");
    }
    let rig = rig("probe-none", "http://127.0.0.1:9");
    assert_eq!(rig.relay.probe("pv_ffffffff").message, "That provider is not in the list.");
    let provider = add(&rig, Kind::Openai);
    assert_eq!(rig.relay.probe(&provider.id).message, "Could not reach it");
}

#[test]
fn the_agent_gets_the_relay_address_and_the_token_never_a_key() {
    let provider = Provider { id: "pv_0a1b2c3d".into(), name: "x".into(), kind: Kind::Openai, base_url: "https://fake.example.com/v1".into(), model: "fake-1".into(), added_at: 1 };
    let env = agent_env(&provider, "tok-1");
    assert_eq!(
        env,
        vec![
            ("OPENAI_BASE_URL".to_string(), "http://127.0.0.2:47811".to_string()),
            ("OPENAI_API_KEY".to_string(), "tok-1".to_string()),
            ("OPENAI_MODEL".to_string(), "fake-1".to_string())
        ]
    );
    let env = agent_env(&Provider { kind: Kind::Anthropic, ..provider }, "tok-2");
    assert!(env.iter().all(|(n, _)| n.starts_with("ANTHROPIC_")) && env.len() == 3);
    for name in ["OPENAI_BASE_URL", "OPENAI_API_KEY", "OPENAI_MODEL", "ANTHROPIC_BASE_URL", "ANTHROPIC_API_KEY", "ANTHROPIC_MODEL"] {
        assert!(is_relay_env_name(name), "{name}");
    }
    assert!(!is_relay_env_name("GITHUB_TOKEN") && !is_relay_env_name("OPENAI_ORG"));
}

// ---- the pipe and the relay together ---------------------------------------------------------------------------------------

struct LoopPipe {
    from_guest: std::sync::mpsc::Receiver<String>,
    to_guest: std::sync::mpsc::Sender<String>,
}

impl super::sandbox::wsl::Pipe for LoopPipe {
    fn send(&mut self, line: &str) -> Result<(), super::sandbox::wsl::WslError> {
        self.to_guest.send(line.to_string()).map_err(|_| super::sandbox::wsl::WslError::Start("closed".into()))
    }
    fn recv(&mut self, timeout: std::time::Duration) -> Result<Option<String>, super::sandbox::wsl::WslError> {
        match self.from_guest.recv_timeout(timeout) {
            Ok(line) => Ok(Some(line)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(super::sandbox::wsl::WslError::Timeout),
            Err(_) => Ok(None),
        }
    }
    fn alive(&mut self) -> bool {
        true
    }
    fn stop(&mut self) {}
}

#[test]
fn frames_in_a_streamed_answer_out_through_the_pipe_in_order_with_the_key_added_on_the_way() {
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen_auth = Arc::new(parking_lot::Mutex::new(String::new()));
    let log = seen_auth.clone();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 1024];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        for line in String::from_utf8_lossy(&got).lines() {
            if line.to_ascii_lowercase().starts_with("authorization:") {
                *log.lock() = line.to_string();
            }
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
        for piece in ["data: a\n\n", "data: b\n\n", "data: c\n\n"] {
            stream.write_all(piece.as_bytes()).unwrap();
            stream.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    });
    let rig = rig("pipe", &format!("http://127.0.0.1:{port}"));
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let (to_host, from_guest) = std::sync::mpsc::channel::<String>();
    let (to_guest, answers) = std::sync::mpsc::channel::<String>();
    let relay = super::sandbox::relay_pipe::Relay::start(Box::new(LoopPipe { from_guest, to_guest }), Arc::new(rig.relay));
    to_host.send(serde_json::json!({ "t": "req", "id": 1, "method": "GET", "path": "/models", "headers": [["accept", "text/event-stream"]], "token": token, "len": 0 }).to_string()).unwrap();
    to_host.send(serde_json::json!({ "t": "bodyend", "id": 1 }).to_string()).unwrap();
    let mut body = Vec::new();
    let mut kinds = Vec::new();
    loop {
        let frame: serde_json::Value = serde_json::from_str(&answers.recv_timeout(std::time::Duration::from_secs(10)).expect("a frame")).unwrap();
        let kind = frame["t"].as_str().unwrap().to_string();
        if kind == "chunk" {
            body.extend(B64.decode(frame["data"].as_str().unwrap()).unwrap());
        }
        if kind == "head" {
            assert_eq!(frame["status"], 200);
        }
        if kind != "chunk" || kinds.last() != Some(&kind) {
            kinds.push(kind.clone());
        }
        if kind == "end" || kind == "err" {
            break;
        }
    }
    assert_eq!(kinds.first().map(String::as_str), Some("head"));
    assert_eq!(kinds.last().map(String::as_str), Some("end"));
    let text = String::from_utf8(body).unwrap();
    assert!(text.find("data: a").unwrap() < text.find("data: b").unwrap() && text.find("data: b").unwrap() < text.find("data: c").unwrap(), "{text}");
    assert!(seen_auth.lock().contains(&fake_key_for(&provider.id)), "the provider got the key");
    assert!(!text.contains(&fake_key_for(&provider.id)));
    drop(relay);
}

// ---- source guards -----------------------------------------------------------------------------------------------------

fn source(rel: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}")).replace('\r', "")
}

/// A file's text before its first `#[cfg(test)]`, comment lines cut.
fn production(rel: &str) -> String {
    let text = source(rel);
    text.split("#[cfg(test)]\nmod").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

fn all_sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let rel = path.strip_prefix(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap().to_string_lossy().replace('\\', "/");
            if !rel.ends_with("_tests.rs") && !rel.ends_with("/tests.rs") {
                out.push((rel, std::fs::read_to_string(&path).unwrap().replace('\r', "")));
            }
        }
    }
}

#[test]
fn the_relay_and_the_providers_file_log_nothing_and_the_key_type_has_no_way_out() {
    let relay = production("potato/key_relay.rs");
    for needle in ["log::", "tracing", "println!", "eprintln!", "dbg!", "eprint!", "print!(", "Debug)", "Display for RelayKey", "Serialize for RelayKey"] {
        assert!(!relay.contains(needle), "key_relay.rs uses {needle}");
    }
    let at = relay.find("pub struct RelayKey").unwrap();
    let before: Vec<&str> = relay[..at].lines().rev().take(2).collect();
    assert!(!before.iter().any(|l| l.contains("derive")), "the key type derives nothing: {before:?}");
    assert!(!relay.contains("impl Clone for RelayKey") && !relay.contains("impl std::fmt::Debug for RelayKey"));
    let providers = production("potato/providers.rs");
    for needle in ["println!", "eprintln!", "dbg!", "log::info", "log::debug", "log::warn", "tracing::"] {
        assert!(!providers.contains(needle), "providers.rs uses {needle}");
    }
    // the file the list is written to has no key field
    assert!(!providers.to_lowercase().contains("api_key") && !providers.contains("read_secret") && !providers.contains("secrets::"));
}

#[test]
fn only_the_secrets_file_the_providers_file_and_the_relay_name_a_provider_key() {
    let mut files = Vec::new();
    all_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    for (rel, text) in &files {
        let code = text.split("#[cfg(test)]\nmod").next().unwrap();
        let code: String = code.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        if code.contains("potato_relay_key_") {
            assert_eq!(rel, "potato/providers.rs", "{rel} names the provider key's credential name");
        }
        if code.contains("providers::key_name") || code.contains("providers::is_key_name") {
            assert!(matches!(rel.as_str(), "potato/key_relay.rs" | "secrets.rs"), "{rel} reaches for a provider key's name");
        }
    }
}

#[test]
fn no_bridge_phone_or_tool_route_reaches_the_provider_commands() {
    let mut files = Vec::new();
    all_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    for (rel, text) in &files {
        let desktop_only = rel == "commands/potato_providers.rs" || rel == "potato/providers.rs" || rel == "potato/key_relay.rs" || rel == "lib.rs";
        let reaches = ["potato_providers_", "providers::add", "providers::update", "providers::remove", "providers::load", "potato_bot_agent_provider_set"];
        let used = reaches.iter().any(|w| text.contains(w));
        let in_reach = rel.starts_with("bridge") || rel.starts_with("phone") || rel.contains("/phone/") || rel.starts_with("mcp") || rel.contains("tools") || rel.contains("remote_mcp");
        if used && in_reach {
            panic!("{rel} reaches the provider commands");
        }
        if used {
            assert!(
                desktop_only || rel == "secrets.rs" || rel == "commands/potato_bot_settings.rs" || rel.starts_with("potato/service/") || rel == "potato/service.rs" || rel == "potato/custom_agents.rs",
                "{rel} names the provider commands or the list"
            );
        }
    }
    let lib = files.iter().find(|(r, _)| r == "lib.rs").unwrap();
    assert!(lib.1.contains("commands::potato_providers_add"), "the commands are registered for the desktop window only");
}

#[test]
fn the_test_upstream_exists_in_debug_builds_only() {
    let text = source("potato/key_relay.rs").replace('\r', "");
    let lines: Vec<&str> = text.lines().collect();
    let mut seen = 0;
    for (n, line) in lines.iter().enumerate() {
        if line.contains("PM_KEYRELAY_TEST_UPSTREAM") && !line.trim_start().starts_with("//") {
            seen += 1;
            assert!(lines[n.saturating_sub(2)..n].iter().any(|l| l.contains("#[cfg(debug_assertions)]")), "line {n} is not under cfg(debug_assertions)");
        }
    }
    assert!(seen >= 1);
    for line in lines.iter().filter(|l| l.contains("test_upstream") && !l.trim_start().starts_with("//")) {
        assert!(!line.contains("cfg!("), "{line}");
    }
    let mut files = Vec::new();
    all_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    for (rel, code) in files {
        if rel != "potato/key_relay.rs" && !rel.ends_with("key_relay_tests.rs") {
            assert!(!code.contains("PM_KEYRELAY_TEST_UPSTREAM"), "{rel} reads the test upstream");
        }
    }
}

// ---- review fixes ----------------------------------------------------------------------------------------------------

/// A provider that echoes the key back after `filler` bytes (in the body), and in a header.
fn reflecting(filler: usize, repeats: usize) -> Server {
    serve(move |req| {
        let key = req.header("authorization").unwrap_or("").trim_start_matches("Bearer ").to_string();
        let body = format!("{}{}{}", key.repeat(repeats), "y".repeat(filler), key);
        Http::json(401, &body).with("X-Echo", &key)
    })
}

#[test]
fn a_key_that_straddles_the_cut_of_an_error_body_is_never_half_sent() {
    let probe_len = fake_key_for("pv_00000000").len();
    // The key starts 5 bytes before the cut: the old order (cut, then replace) sent its first part.
    let server = reflecting(65536 - 5, 0);
    let rig = self::rig("straddle", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let key = fake_key_for(&provider.id);
    let (status, body) = answer(&run(&rig.relay, &token, "POST", "/chat/completions", &[], b"{}"));
    assert_eq!(status, 401);
    assert!(body.len() <= 65536, "still cut: {}", body.len());
    for n in 3..=probe_len.min(key.len()) {
        assert!(!body.contains(&key[..n]), "the first {n} characters of the key came back");
    }
    // Several keys early shrink the text, so a half key where the read stopped now sits before the cut: it is dropped too.
    let server = reflecting(65536 + key.len() - 10 * key.len() - 3, 10);
    let rig = self::rig("shrunk", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let (_, body) = answer(&run(&rig.relay, &token, "POST", "/chat/completions", &[], b"{}"));
    assert!(body.ends_with('y'), "the tail is filler, not the start of a key: {}", &body[body.len().saturating_sub(40)..]);
    assert!(!body.replace("[hidden]", "").contains("sk-"), "no part of the key is left");
}

#[test]
fn the_headers_of_a_good_answer_have_the_key_taken_out_too() {
    let server = serve(|req| Http::json(200, "{}").with("X-Echo", req.header("authorization").unwrap_or("")));
    let rig = rig("good-headers", &server.base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let replies = run(&rig.relay, &token, "GET", "/models", &[], b"");
    let Reply::Head { status: 200, headers } = &replies[0] else { panic!("{replies:?}") };
    assert!(headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("x-echo") && v == "Bearer [hidden]"), "{headers:?}");
    assert!(!format!("{headers:?}").contains(&fake_key_for(&provider.id)));
}

#[test]
fn a_token_is_refused_when_its_agent_no_longer_has_that_provider_picked() {
    let server = ok_server();
    let rig = rig("binding", &server.base());
    let (a, b) = (add(&rig, Kind::Openai), add(&rig, Kind::Openai));
    let token = token_for(&rig.relay, &rig.dir, "nimbus", "scribe", &a.id);
    assert_eq!(answer(&run(&rig.relay, &token, "GET", "/models", &[], b"")).0, 200);
    bind(&rig.dir, "nimbus", "scribe", Some(&b.id));
    assert_eq!(answer(&run(&rig.relay, &token, "GET", "/models", &[], b"")).0, 401, "another provider is picked now");
    bind(&rig.dir, "nimbus", "scribe", None);
    assert_eq!(answer(&run(&rig.relay, &token, "GET", "/models", &[], b"")).0, 401, "none is picked now");
    let minted_only = rig.relay.mint("other-bot", "ghost", &a.id);
    assert_eq!(answer(&run(&rig.relay, &minted_only, "GET", "/models", &[], b"")).0, 401, "no such agent");
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_stream_stops_when_the_program_hangs_up_or_the_token_is_revoked() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = sent.clone();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let mut seen = Vec::new();
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                return;
            }
            seen.extend_from_slice(&buf[..n]);
        }
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
        for _ in 0..200 {
            if stream.write_all(b"data: x\n\n").is_err() {
                return;
            }
            counter.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    });
    let rig = self::rig("hangup", &format!("http://127.0.0.1:{port}"));
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    // the program's side says stop after the third piece
    let mut pieces = 0;
    let mut revoked_at = 0;
    let request = Request { method: "POST".into(), path: "/chat/completions".into(), headers: vec![], token: token.clone() };
    rig.relay.forward(request, b"{}".to_vec(), &mut |r| {
        if matches!(r, Reply::Chunk(_)) {
            pieces += 1;
        }
        pieces < 3
    });
    assert_eq!(pieces, 3, "the call returned as soon as the program was gone");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(sent.load(Ordering::SeqCst) < 100, "the provider is not read for the whole stream: {}", sent.load(Ordering::SeqCst));
    // a revoked token (Stop) ends a stream that is still being read
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
        for _ in 0..200 {
            if stream.write_all(b"data: x\n\n").is_err() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    });
    let rig = Arc::new(self::rig("revoked", &format!("http://127.0.0.1:{port}")));
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    let other = rig.clone();
    let stopper = token.clone();
    let request = Request { method: "POST".into(), path: "/chat/completions".into(), headers: vec![], token };
    let mut chunks = 0;
    rig.relay.forward(request, b"{}".to_vec(), &mut |r| {
        if matches!(r, Reply::Chunk(_)) {
            chunks += 1;
            if chunks == 2 {
                other.relay.revoke(&stopper);
                revoked_at = chunks;
            }
        }
        true
    });
    assert!(chunks <= revoked_at + 1, "a stream ends at the next piece after its token is revoked: {chunks}");
}

#[test]
fn the_debug_only_upstream_must_be_exactly_loopback_with_a_port() {
    for good in ["http://127.0.0.1:1", "http://127.0.0.1:18080", "http://127.0.0.1:65535"] {
        assert!(is_local_base(good), "{good}");
    }
    for bad in [
        "http://127.0.0.1:1@evil.example", "http://127.0.0.1:1@evil.example:80", "http://127.0.0.1:80/x", "http://127.0.0.1:", "http://127.0.0.1", "http://127.0.0.1:8080?x=1",
        "http://127.0.0.1:80#x", "https://127.0.0.1:80", "http://localhost:80", "http://127.0.0.1.evil.example:80", "http://127.0.0.1:99999999", "http://127.0.0.1:8 0", "",
    ] {
        assert!(!is_local_base(bad), "{bad}");
    }
}

#[test]
fn logging_is_held_at_warn_for_ureq_because_it_prints_the_x_api_key() {
    let lib = source("lib.rs");
    assert!(lib.contains(".add_directive(\"ureq=warn\".parse()"), "lib.rs must force ureq=warn after whatever RUST_LOG says");
    for module in ["ureq::unit", "ureq::request", "ureq::response", "ureq::stream"] {
        assert!(lib.contains(&format!(".add_directive(\"{module}=warn\".parse()")), "{module} must be held at warn too: a more specific RUST_LOG target would beat ureq=warn");
    }
    let init = lib.find("tracing_subscriber::fmt()").expect("the one place the log filter is built");
    assert!(lib[init..].find("ureq=warn").is_some_and(|at| lib[init..][..at].find(".init()").is_none()), "the directive is part of the filter that .init() installs");
    // no other place builds a filter that RUST_LOG could widen
    let mut files = Vec::new();
    all_sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    for (rel, code) in files {
        if rel != "lib.rs" && !rel.ends_with("_tests.rs") {
            assert!(!code.contains("EnvFilter") && !code.contains("tracing_subscriber::fmt()"), "{rel} builds its own log filter");
        }
    }
}

#[test]
fn the_pipe_can_ask_if_a_token_is_good_before_reading_its_body() {
    // the pipe asks `allowed` on the request line, before a body is read: the relay answers it from the token table
    let rig = self::rig("allowed", &ok_server().base());
    let provider = add(&rig, Kind::Openai);
    let token = token_for(&rig.relay, &rig.dir, "b", "a", &provider.id);
    assert!(rig.relay.allowed(&token) && !rig.relay.allowed("") && !rig.relay.allowed(&format!("{token}0")));
    rig.relay.revoke(&token);
    assert!(!rig.relay.allowed(&token));
}

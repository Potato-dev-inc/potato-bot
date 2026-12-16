use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex as StdMutex};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pm-discord-setup-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn fingerprints_match_the_workers() {
    // Produced by worker.js `fingerprint`.
    assert_eq!(fingerprint("client_id", "111"), "b40322f295b8");
    assert_eq!(fingerprint("ticket_key", "k1"), "76c076e855f7");
}

#[test]
fn the_worker_url_is_the_workers_dev_name() {
    assert_eq!(worker_url("maya").as_deref(), Some("https://potato-book.maya.workers.dev"));
    assert_eq!(worker_url("Maya-Dev.workers.dev").as_deref(), Some("https://potato-book.maya-dev.workers.dev"));
    assert_eq!(worker_url(""), None);
    assert_eq!(worker_url("evil.com/x"), None);
    assert_eq!(worker_url("-a"), None);
}

#[test]
fn the_upload_keeps_secrets_and_migrates_once() {
    let meta = metadata(migrations_for(None).unwrap());
    assert_eq!(meta["main_module"], "worker.js");
    assert_eq!(meta["keep_bindings"], json!(["secret_text"]));
    assert_eq!(meta["bindings"][0]["class_name"], "Book");
    assert_eq!(meta["migrations"]["new_tag"], "v1");
    assert_eq!(migrations_for(Some("v1")).unwrap(), None);
    assert!(migrations_for(Some("v9")).unwrap_err().contains("didn't make"));
    let body = String::from_utf8(multipart("B", &meta, "export default {}")).unwrap();
    assert!(body.starts_with("--B\r\nContent-Disposition: form-data; name=\"metadata\""));
    assert!(body.contains("name=\"worker.js\"; filename=\"worker.js\"\r\nContent-Type: application/javascript+module\r\n\r\nexport default {}\r\n--B--\r\n"));
}

#[test]
fn the_bundled_worker_is_the_one_that_is_tested() {
    assert!(WORKER_JS.contains("export class Book"));
    assert!(WORKER_JS.contains("export default"));
}

#[test]
fn only_changed_secrets_are_written_and_an_old_value_is_deleted_first() {
    let wants = vec![
        Want { name: "TICKET_KEY", label: "ticket_key", value: "k1".into() },
        Want { name: "DISCORD_CLIENT_ID", label: "client_id", value: "111".into() },
        Want { name: "DISCORD_CLIENT_SECRET", label: "client_secret", value: "new".into() },
    ];
    let shown = json!({ "config": { "ticket_key": fingerprint("ticket_key", "k1"), "client_id": null, "client_secret": fingerprint("client_secret", "old") } });
    let todo = plan(&wants, &shown);
    let names: Vec<(&str, bool)> = todo.iter().map(|(w, d)| (w.name, *d)).collect();
    assert_eq!(names, vec![("DISCORD_CLIENT_ID", false), ("DISCORD_CLIENT_SECRET", true)]);
    assert!(plan(&wants, &json!(null)).len() == 3);
}

#[test]
fn cloudflare_errors_read_as_plain_words() {
    let err = |code: i64, msg: &str| json!({ "errors": [{ "code": code, "message": msg }] }).to_string().into_bytes();
    assert_eq!(explain(true, 400, &err(6003, "x")), BAD_TOKEN);
    assert_eq!(explain(true, 403, &err(10000, "x")), BAD_TOKEN);
    assert_eq!(explain(false, 403, &err(10000, "x")), NO_PERMISSION);
    assert_eq!(explain(false, 429, b""), RATE_LIMITED);
    assert_eq!(explain(false, 502, b""), CLOUDFLARE_DOWN);
    assert_eq!(explain(false, 400, &err(10021, "Uncaught SyntaxError")), "Cloudflare refused it: Uncaught SyntaxError");
}

#[test]
fn the_token_is_never_printed() {
    let t = Token::new(" secret-token \n");
    assert_eq!(t.bearer(), "secret-token");
    assert!(!format!("{t:?}").contains("secret"));
}

#[test]
fn register_answers_are_read_and_final_ones_are_marked() {
    assert!(interpret_register(Some(200)).is_ok());
    assert!(interpret_register(Some(403)).unwrap_err().1);
    assert!(interpret_register(Some(400)).unwrap_err().1);
    assert!(!interpret_register(Some(503)).unwrap_err().1);
    assert!(!interpret_register(None).unwrap_err().1);
    assert_eq!(backoff(0), Duration::from_secs(2));
    assert_eq!(backoff(20), Duration::from_secs(60));
}

#[test]
fn a_bad_client_id_or_secret_is_refused_before_anything_is_sent() {
    let dir = tmp("badinput");
    let go = |id: Option<&str>, secret: Option<&str>| {
        setup(&dir, SetupInput { token: "t", account: None, client_id: id.map(String::from), client_secret: secret.map(String::from) }, &Endpoints { api: "http://127.0.0.1:1".into(), worker_override: None }, |_| {})
    };
    assert!(go(Some("abc"), None).unwrap_err().contains("Client ID"));
    assert!(go(None, Some("has space")).unwrap_err().contains("Client Secret"));
    assert!(setup(&dir, SetupInput { token: "  ", account: None, client_id: None, client_secret: None }, &Endpoints::default(), |_| {}).unwrap_err().contains("Paste"));
}

// ---- the whole deploy against a fake Cloudflare and a fake Worker health --------------------------------------------

type Log = Arc<StdMutex<Vec<String>>>;

/// A tiny HTTP server: `handler(method, path, body) -> (status, json)`. One request per connection.
fn serve(handler: impl Fn(&str, &str, &str) -> (u16, Value) + Send + 'static) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Arc::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            let (head_end, len) = loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break (0, 0);
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..p]).to_ascii_lowercase();
                    let len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                    break (p + 4, len);
                }
            };
            while buf.len() < head_end + len {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let text = String::from_utf8_lossy(&buf).to_string();
            let mut first = text.lines().next().unwrap_or("").split(' ');
            let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
            let body = String::from_utf8_lossy(&buf[head_end.min(buf.len())..]).to_string();
            seen.lock().unwrap().push(format!("{method} {path}"));
            let (status, value) = handler(&method, &path, &body);
            let out = value.to_string();
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        }
    });
    (base, log)
}

#[test]
fn setup_deploys_puts_the_secrets_and_checks_each_with_the_workers_fingerprints() {
    let dir = tmp("deploy");
    // The Worker "holds" what was put; its health shows fingerprints, like the real one. A client secret already there is an OLD value.
    let held: Arc<StdMutex<std::collections::HashMap<String, String>>> = Arc::default();
    held.lock().unwrap().insert("DISCORD_CLIENT_SECRET".into(), "old-secret".into());
    let h = held.clone();
    let (worker, _) = serve(move |_m, path, _b| {
        assert_eq!(path, "/_pm/health");
        let held = h.lock().unwrap();
        let fp = |n: &str, l: &str| held.get(n).map(|v| fingerprint(l, v));
        (200, json!({ "ok": true, "protocol": "pm-book/1", "config": { "client_id": fp("DISCORD_CLIENT_ID", "client_id"), "client_secret": fp("DISCORD_CLIENT_SECRET", "client_secret"), "ticket_key": fp("TICKET_KEY", "ticket_key"), "link_secret": fp("LINK_SECRET_SHA256", "link_secret") } }))
    });
    let h = held.clone();
    let (api, log) = serve(move |method, path, body| {
        let secrets = "/accounts/acc1/workers/scripts/potato-book/secrets";
        match (method, path) {
            ("GET", "/accounts?per_page=50") => (200, json!({ "result": [{ "id": "acc1", "name": "Me" }] })),
            ("GET", "/accounts/acc1/workers/services/potato-book") => (404, json!({ "errors": [{ "code": 10007 }] })),
            ("PUT", "/accounts/acc1/workers/scripts/potato-book") => (200, json!({ "result": {} })),
            ("GET", "/accounts/acc1/workers/subdomain") => (200, json!({ "result": { "subdomain": "maya" } })),
            ("POST", "/accounts/acc1/workers/scripts/potato-book/subdomain") => (200, json!({ "result": {} })),
            ("PUT", p) if p == secrets => {
                let v: Value = serde_json::from_str(body).unwrap();
                // The real Cloudflare keeps the first value if the old one is still there: model that.
                let mut held = h.lock().unwrap();
                held.entry(v["name"].as_str().unwrap().to_string()).or_insert_with(|| v["text"].as_str().unwrap().to_string());
                (200, json!({ "result": {} }))
            }
            ("DELETE", p) if p.starts_with(&format!("{secrets}/")) => {
                h.lock().unwrap().remove(p.rsplit('/').next().unwrap());
                (200, json!({ "result": null }))
            }
            _ => (500, json!({})),
        }
    });
    let out = setup(
        &dir,
        SetupInput { token: "cf-token", account: None, client_id: Some("111".into()), client_secret: Some("new-secret".into()) },
        &Endpoints { api: api.clone(), worker_override: Some(worker.clone()) },
        |_| {},
    )
    .unwrap();
    assert_eq!(out, Outcome::Done { url: worker.clone() });
    let held = held.lock().unwrap();
    assert_eq!(held["DISCORD_CLIENT_SECRET"], "new-secret", "the old value was deleted first, so the new one took");
    assert_eq!(held["DISCORD_CLIENT_ID"], "111");
    assert_eq!(held["LINK_SECRET_SHA256"], sha256_hex(&link_secret().unwrap()));
    assert_eq!(held["TICKET_KEY"], ticket_key().unwrap());
    let seen = log.clone();
    let log = log.lock().unwrap();
    assert!(log.iter().any(|l| l == "DELETE /accounts/acc1/workers/scripts/potato-book/secrets/DISCORD_CLIENT_SECRET"));
    assert!(!log.iter().any(|l| l.contains("secrets/DISCORD_CLIENT_ID") && l.starts_with("DELETE")), "nothing to delete when none was there");
    // Saved: the address and the public client id; the secret and the token are in no file.
    let saved = load(&dir);
    assert_eq!(saved.worker_url.as_deref(), Some(worker.as_str()));
    assert_eq!(saved.client_id.as_deref(), Some("111"));
    let files: String = std::fs::read_dir(dir.join("phone")).unwrap().filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok()).collect();
    assert!(!files.contains("new-secret") && !files.contains("cf-token") && !files.contains(&link_secret().unwrap()));
    // A second run changes nothing on the Worker: no delete, no put.
    let before = log.len();
    drop(log);
    drop(held);
    setup(&dir, SetupInput { token: "cf-token", account: None, client_id: Some("111".into()), client_secret: Some("new-secret".into()) }, &Endpoints { api, worker_override: Some(worker) }, |_| {}).unwrap();
    assert!(!seen.lock().unwrap()[before..].iter().any(|l| l.contains("/secrets")));
}

#[test]
fn a_secret_the_worker_keeps_wrong_is_an_error_not_a_quiet_success() {
    let dir = tmp("stuck");
    // This Worker ignores the delete, so the new client secret never shows in its fingerprints.
    let (worker, _) = serve(|_m, _p, _b| (200, json!({ "ok": true, "protocol": "pm-book/1", "config": { "client_secret": fingerprint("client_secret", "stuck") } })));
    let (api, _) = serve(|method, path, _| match (method, path) {
        ("GET", "/accounts?per_page=50") => (200, json!({ "result": [{ "id": "a", "name": "Me" }] })),
        ("GET", p) if p.contains("/services/") => (404, json!({})),
        ("GET", p) if p.ends_with("/subdomain") => (200, json!({ "result": { "subdomain": "maya" } })),
        _ => (200, json!({ "result": {} })),
    });
    let started = Instant::now();
    let err = setup_fast(&dir, &api, &worker).unwrap_err();
    assert!(err.contains("still shows an old value") && err.contains("client_secret"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(60));
}

fn setup_fast(dir: &Path, api: &str, worker: &str) -> Result<Outcome, String> {
    setup(dir, SetupInput { token: "t", account: None, client_id: None, client_secret: Some("new".into()) }, &Endpoints { api: api.to_string(), worker_override: Some(worker.to_string()) }, |_| {})
}

#[test]
fn two_accounts_ask_which_one() {
    let dir = tmp("two");
    let (api, _) = serve(|_, _, _| (200, json!({ "result": [{ "id": "a", "name": "One" }, { "id": "b", "name": "Two" }] })));
    let out = setup(&dir, SetupInput { token: "t", account: None, client_id: None, client_secret: None }, &Endpoints { api, worker_override: None }, |_| {}).unwrap();
    assert!(matches!(out, Outcome::PickAccount { accounts } if accounts.len() == 2));
}

#[test]
fn a_refused_token_is_one_plain_sentence() {
    let dir = tmp("badtoken");
    let (api, _) = serve(|_, _, _| (403, json!({ "errors": [{ "code": 10000, "message": "Authentication error" }] })));
    let err = setup(&dir, SetupInput { token: "nope", account: None, client_id: None, client_secret: None }, &Endpoints { api, worker_override: None }, |_| {}).unwrap_err();
    assert_eq!(err, BAD_TOKEN);
    assert!(!err.contains("nope"));
}

#[test]
fn status_reads_the_worker_health_and_never_a_secret() {
    let dir = tmp("status");
    let (worker, _) = serve(|_, _, _| (200, json!({ "ok": true, "protocol": "pm-book/1", "owner": true, "claim_open": false, "config": { "client_id": "aaaaaaaaaaaa", "client_secret": "bbbbbbbbbbbb", "ticket_key": null, "link_secret": null } })));
    save(&dir, &Saved { worker_url: Some(worker.clone()), client_id: Some("111".into()), ..Saved::default() }).unwrap();
    let s = status(&dir, None);
    assert!(s.worker_up && s.discord_saved && s.owner_claimed && !s.claim_open && !s.keys_match);
    assert_eq!(s.redirect_url.as_deref(), Some(format!("{worker}/_pm/discord/callback").as_str()));
    assert_eq!(status(&tmp("nothing"), None), Status::default());
}

//! The route of another AI: the order of the checks, the limits, and that nothing outward names a bot or another connection's job.
use std::io::{Read, Write};
use std::path::PathBuf;

use serde_json::{json, Value};

use super::serve::{is_target, respond, Asked, MAX_BODY};
use super::store::{self as hs, Status};

const HOST: &str = "127.0.0.1:41234";
const NOW: i64 = 5_000;
const DAY: &str = "2026-12-01";

struct T {
    root: PathBuf,
    key: String,
    conn: hs::Conn,
}

fn t(name: &str) -> T {
    let root = std::env::temp_dir().join(format!("pm-handoff-serve-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (conn, key) = hs::add_conn(&root, "Tool", 1).unwrap();
    T { root, key, conn }
}

fn ask(key: Option<&str>) -> Asked<'_> {
    Asked { labs_on: true, local: true, origin: false, host: Some(HOST), want_host: HOST, key }
}

impl T {
    fn call(&self, action: &str, body: Value) -> (u16, Value, Option<String>) {
        respond(&self.root, &ask(Some(&self.key)), "POST", action, body.to_string().as_bytes(), NOW, DAY)
    }
    fn job(&self, goal: &str) -> String {
        let (status, body, _) = self.call("handoff_job", json!({ "title": "Fix the build", "goal": goal }));
        assert_eq!(status, 200, "{body}");
        body["id"].as_str().unwrap().to_string()
    }
    fn set(&self, id: &str, f: impl FnOnce(&mut hs::Job)) {
        hs::edit(&self.root, NOW, id, |j, _| {
            f(j);
            Ok(())
        })
        .unwrap()
        .unwrap();
    }
    fn stored(&self, id: &str) -> hs::Job {
        hs::get_job(&self.root, NOW, id).unwrap().unwrap()
    }
}

fn code(v: &Value) -> &str {
    v["code"].as_str().unwrap_or("")
}

// ---- who may ask ---------------------------------------------------------------------------------------------------

#[test]
fn a_wrong_missing_removed_or_switched_off_key_all_get_the_same_answer() {
    let t = t("keys");
    let body = b"{}";
    let missing = respond(&t.root, &ask(None), "POST", "job_status", body, NOW, DAY);
    assert_eq!((missing.0, missing.1.clone()), (403, json!({ "error": "Not allowed." })));
    let wrong = respond(&t.root, &ask(Some(&format!("ph_{}", "a".repeat(64)))), "POST", "job_status", body, NOW, DAY);
    let shape = respond(&t.root, &ask(Some("hello")), "POST", "job_status", body, NOW, DAY);
    assert_eq!((wrong.0, &wrong.1), (missing.0, &missing.1));
    assert_eq!((shape.0, &shape.1), (missing.0, &missing.1));
    hs::set_enabled(&t.root, &t.conn.id, false).unwrap();
    let off = respond(&t.root, &ask(Some(&t.key)), "POST", "job_status", body, NOW, DAY);
    assert_eq!((off.0, &off.1), (missing.0, &missing.1), "switched off");
    hs::set_enabled(&t.root, &t.conn.id, true).unwrap();
    assert_eq!(respond(&t.root, &ask(Some(&t.key)), "POST", "job_status", body, NOW, DAY).0, 400, "the key works again");
    hs::remove_conn(&t.root, &t.conn.id, NOW).unwrap();
    let gone = respond(&t.root, &ask(Some(&t.key)), "POST", "job_status", body, NOW, DAY);
    assert_eq!((gone.0, &gone.1), (missing.0, &missing.1), "removed");
}

#[test]
fn a_request_with_any_origin_header_is_refused_even_with_the_right_key() {
    let t = t("origin");
    let mut a = ask(Some(&t.key));
    assert_eq!(respond(&t.root, &a, "POST", "job_status", b"{}", NOW, DAY).0, 400);
    // `origin` is true for http://localhost:1420, tauri://localhost, https://evil.example and an empty `Origin:` alike
    a.origin = true;
    assert_eq!(respond(&t.root, &a, "POST", "job_status", b"{}", NOW, DAY), (403, json!({ "error": "Not allowed." }), None));
}

#[test]
fn the_host_must_be_exactly_the_bridge_address() {
    let t = t("host");
    for host in [Some("localhost:41234"), Some("evil.com"), Some("127.0.0.1"), Some("127.0.0.1:41235"), Some("127.0.0.1:41234.evil.com"), Some(""), None] {
        let a = Asked { host, ..ask(Some(&t.key)) };
        assert_eq!(respond(&t.root, &a, "POST", "job_status", b"{}", NOW, DAY).0, 403, "{host:?}");
    }
    // the bridge is not listening yet: nothing matches
    let a = Asked { host: Some(""), want_host: "", ..ask(Some(&t.key)) };
    assert_eq!(respond(&t.root, &a, "POST", "job_status", b"{}", NOW, DAY).0, 403);
}

#[test]
fn a_caller_that_is_not_local_is_refused() {
    let t = t("remote");
    let a = Asked { local: false, ..ask(Some(&t.key)) };
    assert_eq!(respond(&t.root, &a, "POST", "job_status", b"{}", NOW, DAY).0, 403);
}

#[test]
fn with_the_switch_off_the_route_does_not_exist_for_anyone() {
    let t = t("labs");
    for a in [Asked { labs_on: false, ..ask(Some(&t.key)) }, Asked { labs_on: false, ..ask(None) }, Asked { labs_on: false, origin: true, local: false, ..ask(None) }] {
        assert_eq!(respond(&t.root, &a, "POST", "handoff_job", b"{}", NOW, DAY), (404, json!({ "error": "Not found." }), None));
    }
}

#[test]
fn only_post_and_only_the_five_actions() {
    let t = t("methods");
    for method in ["GET", "PUT", "DELETE", "OPTIONS"] {
        assert_eq!(respond(&t.root, &ask(Some(&t.key)), method, "job_status", b"{}", NOW, DAY).0, 405, "{method}");
    }
    assert_eq!(t.call("make_coffee", json!({})).0, 404);
    assert_eq!(respond(&t.root, &ask(Some(&t.key)), "POST", "", b"{}", NOW, DAY).0, 404, "a path that is not on the route");
}

#[test]
fn the_route_is_recognised_and_an_options_preflight_gets_no_cors_on_a_real_socket() {
    assert!(is_target("/potato/handoff/v1/handoff_job") && is_target("/potato/handoff/v1/x?y=1") && is_target("/potato/handoff"));
    assert!(!is_target("/potato/brain/inbox") && !is_target("/bridge/panes") && !is_target("/potato/handoffs"));
    let addr = crate::bridge::spawn_gate_listener();
    let send = |request: String| {
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        let text = String::from_utf8_lossy(&raw).into_owned();
        (text.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0), text.split_once("\r\n\r\n").map_or(String::new(), |(h, _)| h.to_string()))
    };
    let path = "/potato/handoff/v1/job_status";
    for origin in ["tauri://localhost", "http://localhost:1420", "https://evil.example"] {
        let (status, head) = send(format!("OPTIONS {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: {origin}\r\nAccess-Control-Request-Method: POST\r\nContent-Length: 0\r\n\r\n"));
        assert_eq!(status, 404, "preflight from {origin}");
        assert!(!head.to_ascii_lowercase().contains("access-control") && !head.contains("Vary"), "{head}");
        // a real request with that origin: refused in some way, and never with a CORS line
        let (status, head) = send(format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: {origin}\r\nX-PM-Handoff-Key: ph_{}\r\nContent-Length: 2\r\n\r\n{{}}", "a".repeat(64)));
        assert!([401, 403, 404].contains(&status), "{status}");
        assert!(!head.to_ascii_lowercase().contains("access-control"), "{head}");
    }
    let (status, head) = send(format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{{}}"));
    assert!([403, 404].contains(&status), "{status}");
    assert!(!head.to_ascii_lowercase().contains("access-control"), "{head}");
}

#[test]
fn a_body_that_claims_to_be_huge_is_answered_without_being_read() {
    let addr = crate::bridge::spawn_gate_listener();
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    stream.write_all(b"POST /potato/handoff/v1/job_status HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 4000000000\r\n\r\n").unwrap();
    stream.write_all(&vec![b'x'; MAX_BODY + 1]).unwrap();
    let mut first = [0u8; 12];
    stream.read_exact(&mut first).unwrap();
    assert!(first.starts_with(b"HTTP/1.1 4"), "{first:?}");
}

#[test]
fn the_title_the_owner_typed_does_not_leave() {
    let t = t("own_title");
    let id = t.job("goal");
    t.set(&id, |j| (j.title, j.sent_title) = ("Private words".into(), Some("Fix the build".into())));
    assert_eq!(t.call("job_status", json!({ "id": id })).1["title"], "Fix the build");
}

// ---- what may be asked ---------------------------------------------------------------------------------------------

#[test]
fn a_job_is_stored_waiting_and_answered_without_anything_about_this_pc() {
    let t = t("job");
    let (status, body, run) = t.call("handoff_job", json!({ "title": "Fix\nthe build", "goal": "Make it green", "doneSoFar": "Read the log", "left": "Fix it", "deadline": "Friday", "links": ["https://example.com/a"], "to": "Nimbus" }));
    assert_eq!(status, 200);
    assert_eq!(run, None, "nothing runs before the owner accepts");
    assert_eq!(body["status"], "waiting");
    assert_eq!(body.as_object().unwrap().len(), 3, "{body}");
    let job = t.stored(body["id"].as_str().unwrap());
    assert_eq!((job.title.as_str(), job.status, job.kind.as_str(), job.to.as_deref(), job.conn_id.as_str()), ("Fix the build", Status::Waiting, "job", Some("Nimbus"), t.conn.id.as_str()));
    assert!(job.bot_id.is_none() && job.run_id.is_none(), "no bot, no run");
    assert_eq!(hs::list_conns(&t.root).unwrap()[0].last_used_at, Some(NOW));
}

#[test]
fn text_limits_and_cleaning() {
    let t = t("limits");
    let ok = |v: Value| t.call("handoff_job", v);
    assert_eq!(ok(json!({ "goal": "g" })).0, 400, "no title");
    assert_eq!(ok(json!({ "title": "t" })).0, 400, "no goal");
    assert_eq!(ok(json!({ "title": " \u{200B} ", "goal": "g" })).0, 400, "a title of nothing");
    assert_eq!(ok(json!({ "title": 5, "goal": "g" })).0, 400);
    assert_eq!(code(&ok(json!({ "title": "t".repeat(201), "goal": "g" })).1), "TOO_LONG");
    assert_eq!(ok(json!({ "title": "t".repeat(200), "goal": "g" })).0, 200);
    assert_eq!(ok(json!({ "title": "t", "goal": "g", "deadline": "d".repeat(101) })).0, 413);
    assert_eq!(ok(json!({ "title": "t", "goal": "g", "to": "n".repeat(81) })).0, 413);
    assert_eq!(ok(json!({ "title": "t", "goal": "g", "links": (0..11).map(|i| format!("https://e.com/{i}")).collect::<Vec<_>>() })).0, 400, "11 links");
    assert_eq!(ok(json!({ "title": "t", "goal": "g", "links": (0..10).map(|i| format!("https://e.com/{i}")).collect::<Vec<_>>() })).0, 200);
    assert_eq!(ok(json!({ "title": "t", "goal": "g", "links": [format!("https://e.com/{}", "x".repeat(500))] })).0, 413);
    // 20,000 characters together are taken, 20,001 are not
    assert_eq!(ok(json!({ "title": "t", "goal": "g".repeat(19_999) })).0, 200);
    let (status, body, _) = ok(json!({ "title": "t", "goal": "g".repeat(20_000) }));
    assert_eq!((status, code(&body)), (413, "TOO_LONG"));
    assert_eq!(ok(json!({ "title": "t", "goal": "g".repeat(10_000), "left": "l".repeat(10_000) })).0, 413);
    // multi-byte characters count as one
    assert_eq!(ok(json!({ "title": "t", "goal": "字".repeat(19_999) })).0, 200);
}

#[test]
fn only_http_and_https_links_are_taken() {
    let t = t("links");
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "ftp://example.com", "data:text/html,hi", "//evil.com", "example.com", "http://", "https:///x", "http://a b.com", "mailto:a@b.c", "tauri://localhost", "https:/example.com"] {
        let (status, body, _) = t.call("handoff_job", json!({ "title": "t", "goal": "g", "links": [bad] }));
        assert_eq!((status, code(&body)), (400, "BAD_ARGS"), "{bad}");
    }
    for good in ["http://localhost:3000/x?y#z", "HTTPS://Example.com", "https://example.com/a%20b"] {
        assert_eq!(t.call("handoff_job", json!({ "title": "t", "goal": "g", "links": [good] })).0, 200, "{good}");
    }
    assert_eq!(t.call("handoff_job", json!({ "title": "t", "goal": "g", "links": "https://example.com" })).0, 400, "not a list");
}

#[test]
fn control_direction_and_zero_width_characters_never_reach_the_file() {
    let t = t("strip");
    let id = t.job("do\u{0}it\u{202E}now\u{200B}!\u{FEFF}\u{7}");
    assert_eq!(t.stored(&id).goal, "doitnow!");
}

#[test]
fn ten_requests_a_day_and_a_new_day_starts_again() {
    let t = t("daily");
    for _ in 0..10 {
        t.job("g");
    }
    let (status, body, _) = t.call("handoff_job", json!({ "title": "t", "goal": "g" }));
    assert_eq!((status, code(&body)), (429, "DAILY_LIMIT"));
    assert_eq!(t.call("request_new_group", json!({ "name": "n", "roles": ["r"], "job": "j" })).0, 429, "the same limit");
    assert_eq!(t.call("handoff_job", json!({ "goal": "g" })).0, 400, "a refused request does not count, and a bad one is still bad");
    let next = respond(&t.root, &ask(Some(&t.key)), "POST", "handoff_job", json!({ "title": "t", "goal": "g" }).to_string().as_bytes(), NOW, "2026-12-02");
    assert_eq!(next.0, 200);
}

#[test]
fn a_new_group_request() {
    let t = t("group");
    let (status, body, run) = t.call("request_new_group", json!({ "name": "Release crew", "roles": ["Writer", "Checker"], "job": "Ship 1.2" }));
    assert_eq!((status, body["status"].clone(), run), (200, json!("waiting"), None));
    let job = t.stored(body["id"].as_str().unwrap());
    assert_eq!((job.kind.as_str(), job.group_name.as_deref(), job.roles.len(), job.goal.as_str()), ("group", Some("Release crew"), 2, "Ship 1.2"));
    assert!(job.room_id.is_none(), "no group is made before the owner accepts");
    for (label, v, want) in [
        ("no roles", json!({ "name": "n", "roles": [], "job": "j" }), 400),
        ("no name", json!({ "roles": ["r"], "job": "j" }), 400),
        ("no job", json!({ "name": "n", "roles": ["r"] }), 400),
        ("11 roles", json!({ "name": "n", "roles": (0..11).map(|i| format!("r{i}")).collect::<Vec<_>>(), "job": "j" }), 400),
        ("a long role", json!({ "name": "n", "roles": ["r".repeat(201)], "job": "j" }), 413),
        ("a long name", json!({ "name": "n".repeat(61), "roles": ["r"], "job": "j" }), 413),
        ("an empty role", json!({ "name": "n", "roles": [" "], "job": "j" }), 400),
    ] {
        assert_eq!(t.call("request_new_group", v).0, want, "{label}");
    }
}

#[test]
fn a_body_that_is_too_big_or_not_an_object() {
    let t = t("body");
    let big = vec![b' '; MAX_BODY + 1];
    let (status, body, _) = respond(&t.root, &ask(Some(&t.key)), "POST", "handoff_job", &big, NOW, DAY);
    assert_eq!((status, code(&body)), (413, "TOO_LONG"));
    for body in ["[1]", "null", "not json", "\"text\"", "5"] {
        let (status, v, _) = respond(&t.root, &ask(Some(&t.key)), "POST", "handoff_job", body.as_bytes(), NOW, DAY);
        assert_eq!((status, code(&v)), (400, "BAD_ARGS"), "{body}");
    }
    assert_eq!(respond(&t.root, &ask(Some(&t.key)), "POST", "handoff_job", b"", NOW, DAY).0, 400, "empty is an empty object: a title is missing");
}

// ---- reading a job -------------------------------------------------------------------------------------------------

#[test]
fn another_connections_job_and_a_job_that_does_not_exist_answer_byte_for_byte_the_same() {
    let t = t("other");
    let (other, other_key) = hs::add_conn(&t.root, "Other", 1).unwrap();
    let _ = other;
    let mine = t.job("g");
    let a = |action: &str, id: &str| respond(&t.root, &ask(Some(&other_key)), "POST", action, json!({ "id": id, "text": "x" }).to_string().as_bytes(), NOW, DAY);
    for action in ["job_status", "get_result", "answer_question"] {
        let theirs = a(action, &mine);
        let none = a(action, &"0".repeat(32));
        let junk = a(action, "not an id");
        assert_eq!(theirs.0, 404, "{action}");
        assert_eq!(serde_json::to_string(&theirs.1).unwrap(), serde_json::to_string(&none.1).unwrap(), "{action}");
        assert_eq!(serde_json::to_string(&theirs.1).unwrap(), serde_json::to_string(&junk.1).unwrap(), "{action}");
        assert_eq!(code(&theirs.1), "NOT_FOUND");
    }
    assert_eq!(t.call("job_status", json!({})).0, 400, "an id is needed");
    assert_eq!(t.call("job_status", json!({ "id": mine })).0, 200, "the owner of the job still reads it");
}

#[test]
fn status_and_result_show_only_what_the_other_ai_may_see() {
    let t = t("status");
    let id = t.job("g");
    let (status, body, _) = t.call("job_status", json!({ "id": id }));
    assert_eq!((status, body["status"].clone(), body["title"].clone()), (200, json!("waiting"), json!("Fix the build")));
    assert!(body.get("question").is_none());
    t.set(&id, |j| {
        j.status = Status::Working;
        j.bot_id = Some("nimbus".into());
        j.bot_name = Some("Nimbus the bot".into());
        j.room_id = Some("r0123456789ab".into());
        j.reason = Some("a reason with the bot's name".into());
        j.result = Some("early".into());
    });
    for action in ["job_status", "get_result"] {
        let (_, body, _) = t.call(action, json!({ "id": id }));
        let text = body.to_string();
        assert!(!text.contains("Nimbus") && !text.contains("nimbus") && !text.contains("r0123") && !text.contains("reason"), "{text}");
        assert_eq!(body["status"], "working");
        assert!(body.get("result").is_none(), "no result before done");
    }
    t.set(&id, |j| j.status = Status::Review);
    assert_eq!(t.call("job_status", json!({ "id": id })).1["status"], "needs_owner", "review looks like needs_owner");
    t.set(&id, |j| {
        j.status = Status::Done;
        j.result = Some("All green.".into());
    });
    let (_, body, _) = t.call("get_result", json!({ "id": id }));
    assert_eq!((body["status"].clone(), body["result"].clone()), (json!("done"), json!("All green.")));
    t.set(&id, |j| j.status = Status::Stopped);
    assert!(t.call("get_result", json!({ "id": id })).1.get("result").is_none());
}

#[test]
fn a_question_is_shown_and_answered_once() {
    let t = t("question");
    let id = t.job("g");
    let (status, body, _) = t.call("answer_question", json!({ "id": id, "text": "yes" }));
    assert_eq!((status, code(&body)), (409, "NOT_ASKED"));
    t.set(&id, |j| {
        j.status = Status::Question;
        j.outgoing = Some(hs::Outgoing { kind: "question".into(), text: "Which branch?".into() });
    });
    assert_eq!(t.call("job_status", json!({ "id": id })).1["question"], "Which branch?");
    assert_eq!(t.call("answer_question", json!({ "id": id })).0, 400, "an answer is needed");
    assert_eq!(t.call("answer_question", json!({ "id": id, "text": "a".repeat(4001) })).0, 413);
    let (status, body, run) = t.call("answer_question", json!({ "id": id, "text": "main\u{202E}" }));
    assert_eq!((status, body["status"].clone(), run), (200, json!("working"), Some(id.clone())));
    let job = t.stored(&id);
    assert_eq!((job.status, job.answers, job.talk.last().map(|t| (t.who.as_str(), t.text.as_str()))), (Status::Working, 1, Some(("other", "main"))));
    assert!(job.run_id.unwrap().starts_with("handoff-") && job.outgoing.is_none());
    assert_eq!(t.call("answer_question", json!({ "id": id, "text": "again" })).0, 409, "asked once, answered once");
}

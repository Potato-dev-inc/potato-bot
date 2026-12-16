//! `POST /potato/handoff/v1/<action>`: how another AI hands a job to this PC (answered by `bridge/http.rs`). Loopback only,
//! only while the Labs switch is on, only with a connection's key in `X-PM-Handoff-Key`, never with an `Origin` header (a web
//! page is not a caller), and only with `Host: 127.0.0.1:<bridge port>` (a rebinding name is not either). No CORS line is ever
//! sent on this path. Every refusal before the key is checked is one of two plain answers; a wrong, missing, removed or
//! switched-off key all get the same 403. Nothing here names a bot, a group, a path or another connection's job, and nothing
//! logs the key or the text of a job.

use std::path::Path;

use serde_json::{json, Value};

use super::owner;
use super::store::{self as hs, Job, Status};

pub const HEADER: &str = "X-PM-Handoff-Key";
pub const MAX_BODY: usize = 256 * 1024;

/// Whether a request target is on this route (the bridge sends such an answer without CORS lines).
pub fn is_target(target: &str) -> bool {
    let mut parts = target.split('?').next().unwrap_or("").split('/').filter(|p| !p.is_empty());
    parts.next() == Some("potato") && parts.next() == Some("handoff")
}

/// Who asked, as the bridge saw it.
pub struct Asked<'a> {
    pub labs_on: bool,
    pub local: bool,
    pub origin: bool,
    pub host: Option<&'a str>,
    /// `127.0.0.1:<bridge port>`; empty while the bridge is not listening.
    pub want_host: &'a str,
    pub key: Option<&'a str>,
}

type Answer = (u16, Value);
type Fail = (&'static str, String);

fn answer(status: u16, body: Value) -> Answer {
    (status, body)
}

fn fail(code: &'static str, message: &str) -> Answer {
    let status = match code {
        "BAD_ARGS" => 400,
        "TOO_LONG" => 413,
        "DAILY_LIMIT" => 429,
        "NOT_FOUND" => 404,
        "NOT_ASKED" => 409,
        _ => 500,
    };
    (status, json!({ "error": message, "code": code }))
}

fn refuse() -> Answer {
    (403, json!({ "error": "Not allowed." }))
}

fn not_found_job() -> Answer {
    fail("NOT_FOUND", "That job was not found.")
}

fn bad(message: impl Into<String>) -> Fail {
    ("BAD_ARGS", message.into())
}

fn too_long(what: &str) -> Fail {
    ("TOO_LONG", format!("{what} is too long."))
}

/// One text field, cleaned. `None` when missing or empty and not `required`.
fn field(args: &Value, key: &str, required: bool, max: usize, one_line: bool) -> Result<Option<String>, Fail> {
    let value = match args.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => if one_line { hs::one_line(s) } else { hs::clean(s) },
        Some(_) => return Err(bad(format!("{key} must be text."))),
    };
    if value.is_empty() {
        return if required { Err(bad(format!("{key} is needed."))) } else { Ok(None) };
    }
    if value.chars().count() > max {
        return Err(too_long(key));
    }
    Ok(Some(value))
}

/// A list of one-line texts.
fn list(args: &Value, key: &str, required: bool, max_items: usize, max: usize) -> Result<Vec<String>, Fail> {
    let items = match args.get(key) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(_) => return Err(bad(format!("{key} must be a list of text."))),
    };
    if items.len() > max_items || (required && items.is_empty()) {
        return Err(bad(format!("{key} needs 1 to {max_items} items.")));
    }
    let mut out = Vec::new();
    for item in &items {
        let Some(s) = item.as_str().map(hs::one_line).filter(|s| !s.is_empty()) else { return Err(bad(format!("{key} has an item that is not text."))) };
        if s.chars().count() > max {
            return Err(too_long(key));
        }
        out.push(s);
    }
    Ok(out)
}

/// `http://` or `https://`, a host, and no space.
fn link_ok(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) else { return false };
    !link.contains(char::is_whitespace) && rest.split(['/', '?', '#']).next().is_some_and(|host| !host.is_empty())
}

fn total(job: &Job) -> usize {
    let n = |s: &str| s.chars().count();
    let opt = |o: &Option<String>| o.as_deref().map_or(0, n);
    n(&job.title) + n(&job.goal) + opt(&job.done_so_far) + opt(&job.left) + opt(&job.deadline) + opt(&job.to) + opt(&job.group_name) + job.links.iter().chain(job.roles.iter()).map(|s| n(s)).sum::<usize>()
}

fn new_job(action: &str, args: &Value) -> Result<Job, Fail> {
    let mut job = Job::default();
    if action == "handoff_job" {
        job.kind = "job".into();
        job.title = field(args, "title", true, hs::MAX_TITLE, true)?.unwrap_or_default();
        job.goal = field(args, "goal", true, hs::MAX_TOTAL, false)?.unwrap_or_default();
        job.done_so_far = field(args, "doneSoFar", false, hs::MAX_TOTAL, false)?;
        job.left = field(args, "left", false, hs::MAX_TOTAL, false)?;
        job.deadline = field(args, "deadline", false, hs::MAX_DEADLINE, true)?;
        job.to = field(args, "to", false, hs::MAX_TO, true)?;
        job.links = list(args, "links", false, hs::MAX_LINKS, hs::MAX_LINK)?;
        if job.links.iter().any(|l| !link_ok(l)) {
            return Err(bad("Links must start with http:// or https://."));
        }
    } else {
        let name = field(args, "name", true, hs::MAX_GROUP, true)?.unwrap_or_default();
        job.kind = "group".into();
        job.title = format!("New group: {name}");
        job.goal = field(args, "job", true, hs::MAX_TOTAL, false)?.unwrap_or_default();
        job.roles = list(args, "roles", true, hs::MAX_ROLES, hs::MAX_ROLE)?;
        job.group_name = Some(name);
    }
    if total(&job) > hs::MAX_TOTAL {
        return Err(too_long("The request"));
    }
    Ok(job)
}

fn message(status: Status) -> &'static str {
    match status {
        Status::Waiting => "Waiting for the owner to accept this job.",
        Status::Working => "The bot is working on it.",
        Status::Question => "The bot has a question. Send the answer with answer_question.",
        Status::NeedsOwner | Status::Review => "The owner is looking at this.",
        Status::Done => "Done.",
        Status::Declined => "The owner declined this job.",
        Status::Stopped => "This job stopped before it finished.",
    }
}

/// Answers one request, after the checks. `action` is the last part of the path (empty when the path is not on the route).
/// The third value is a job whose run the caller must now start (an answer to a question).
pub fn respond(root: &Path, ask: &Asked, method: &str, action: &str, body: &[u8], now: i64, day: &str) -> (u16, Value, Option<String>) {
    let plain = |(s, v): Answer| (s, v, None);
    if !ask.labs_on {
        return plain(answer(404, json!({ "error": "Not found." })));
    }
    if !ask.local || ask.origin || ask.want_host.is_empty() || ask.host != Some(ask.want_host) {
        return plain(refuse());
    }
    let conn = match ask.key.map(|k| hs::find_conn(root, k)) {
        Some(Ok(Some(conn))) => conn,
        _ => return plain(refuse()),
    };
    let _ = hs::touch(root, &conn.id, now);
    if method != "POST" {
        return plain(answer(405, json!({ "error": "Use POST." })));
    }
    if !["handoff_job", "request_new_group", "job_status", "get_result", "answer_question"].contains(&action) {
        return plain(answer(404, json!({ "error": "Not found." })));
    }
    if body.len() > MAX_BODY {
        return plain(fail("TOO_LONG", "That request is too big."));
    }
    let args: Value = if body.is_empty() { json!({}) } else { serde_json::from_slice(body).unwrap_or(Value::Null) };
    if !args.is_object() {
        return plain(answer(400, json!({ "error": "The body must be a JSON object.", "code": "BAD_ARGS" })));
    }
    let stored = |e: crate::potato::store::StoreError| {
        tracing::debug!(code = e.code, "handoff store");
        fail("STORE", "The job list could not be used.")
    };
    if matches!(action, "handoff_job" | "request_new_group") {
        let job = match new_job(action, &args) {
            Ok(job) => job,
            Err((code, why)) => return plain(fail(code, &why)),
        };
        return plain(match hs::submit(root, now, day, &conn.id, job) {
            Ok(Some(job)) => answer(200, json!({ "id": job.id, "status": "waiting", "message": message(Status::Waiting) })),
            Ok(None) => fail("DAILY_LIMIT", &format!("You reached today's limit of {} jobs. Try again tomorrow.", hs::DAILY)),
            Err(e) => stored(e),
        });
    }
    let id = match field(&args, "id", true, 64, true) {
        Ok(id) => id.unwrap_or_default(),
        Err((code, why)) => return plain(fail(code, &why)),
    };
    let text = if action == "answer_question" {
        match field(&args, "text", true, hs::MAX_ANSWER, false) {
            Ok(t) => t.unwrap_or_default(),
            Err((code, why)) => return plain(fail(code, &why)),
        }
    } else {
        String::new()
    };
    // A job that does not exist and one of another connection give the same answer.
    if !hs::valid_id(&id) {
        return plain(not_found_job());
    }
    let job = match hs::get_job(root, now, &id) {
        Ok(Some(job)) if job.conn_id == conn.id => job,
        Ok(_) => return plain(not_found_job()),
        Err(e) => return plain(stored(e)),
    };
    plain(match action {
        "job_status" => {
            let mut out = json!({ "id": job.id, "title": job.sent_title.as_ref().unwrap_or(&job.title), "status": job.status.word(), "message": message(job.status) });
            if let (Status::Question, Some(q)) = (job.status, &job.outgoing) {
                out["question"] = json!(q.text);
            }
            answer(200, out)
        }
        "get_result" => {
            let mut out = json!({ "id": job.id, "status": job.status.word(), "message": message(job.status) });
            if let (Status::Done, Some(r)) = (job.status, &job.result) {
                out["result"] = json!(r);
            }
            answer(200, out)
        }
        _ => {
            let not_asked = || fail("NOT_ASKED", "The bot has not asked a question.");
            match owner::other_answer(root, now, &job.id, &text, &hs::new_run_id()) {
                Ok(Ok(done)) => return (200, json!({ "id": done.id, "status": "working", "message": message(Status::Working) }), Some(done.id)),
                Ok(Err(_)) => not_asked(),
                Err(e) => stored(e),
            }
        }
    })
}

/// The route for the bridge: reads the real switch, the real port and the real clock, and starts a run when an answer needs one.
pub fn serve(local: bool, headers: &str, method: &str, raw: &[&str], body: &[u8]) -> (u16, Value) {
    let header = |name: &str| crate::mobile_pairing::header_value(headers, name);
    let want = crate::potato::live::bridge_base().map(|b| b.trim_start_matches("http://").to_string()).unwrap_or_default();
    let ask = Asked { labs_on: crate::potato::labs::handoff_on(), local, origin: header("Origin").is_some(), host: header("Host"), want_host: &want, key: header(HEADER) };
    let action = match raw {
        ["potato", "handoff", "v1", action] => *action,
        _ => "",
    };
    let now = super::now_ms();
    let (status, value, run) = respond(&crate::potato::live::root(), &ask, method, action, body, now, &super::day_of(now));
    if let Some(service) = crate::potato::live::service() {
        match run {
            Some(job) => service.handoff_continue(&job),
            // a new job: the owner's window shows its card
            None if status == 200 && matches!(action, "handoff_job" | "request_new_group") => service.handoff_changed(),
            None => {}
        }
    }
    (status, value)
}

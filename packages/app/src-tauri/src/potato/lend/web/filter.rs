//! The CDP rulebook: pure functions, no I/O. The proxy asks `State::from_guest` about every message the bot's page tool sends and
//! `State::from_app` about every message the lent app sends back.
//!
//! - Default deny: a method runs only if it is in `ALLOW`. `Runtime.evaluate` cannot be filtered (the bot can do what the page's own
//!   script can), so the proxy also refuses pages that reach Node (see `launch`).
//! - `Target.*` is never forwarded. `getTargets` is answered here with the picked pages only, `attachToTarget` is allowed for a picked
//!   page with `flatten: true`, `setAutoAttach` only on a session already known (its child frames are tracked to the page).
//! - Everything else needs a known `sessionId`; browser-level methods are refused.
//! - While the person holds the lease, `Input.*` is refused with `LEASE_HELD_BY_PERSON`; reading still works.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

/// Ids from here up are the proxy's own (its Node probes): a message from the bot with one is refused, so an answer can only be the app's.
pub const PROBE_ID_BASE: i64 = 1_000_000_000;

/// A random id for one of the proxy's own messages. Chromium reads a message id as a 32-bit integer, so it stays below 2^31.
pub fn probe_id() -> i64 {
    PROBE_ID_BASE + i64::from(rand::random::<u32>() % 1_000_000_000)
}

/// Methods the bot's page tool may call on a picked page.
pub const ALLOW: &[&str] = &[
    "Page.enable",
    "Page.getFrameTree",
    "Page.createIsolatedWorld",
    "Page.setLifecycleEventsEnabled",
    "Page.setInterceptFileChooserDialog",
    "Runtime.enable",
    "Runtime.evaluate",
    "Runtime.callFunctionOn",
    "Runtime.releaseObject",
    "DOM.describeNode",
    "DOM.getBoxModel",
    "DOM.resolveNode",
    "DOM.getFrameOwner",
    "DOM.getNodeForLocation",
    "Input.dispatchMouseEvent",
    "Input.dispatchKeyEvent",
    "Input.insertText",
    "Network.enable",
];

/// Events from the app that go on to the bot (default deny): what the page tool reads, and nothing else. The Network ones are cut down
/// to ids and times by `clean_event`, so no header, cookie or request body ever reaches the computer.
const EVENTS: &[&str] = &[
    "Runtime.executionContextCreated",
    "Runtime.executionContextDestroyed",
    "Runtime.executionContextsCleared",
    "Page.lifecycleEvent",
    "Page.frameRequestedNavigation",
    "Page.frameStartedNavigating",
    "Page.frameNavigated",
    "Page.fileChooserOpened",
    "Network.requestWillBeSent",
    "Network.loadingFinished",
    "Network.loadingFailed",
];

/// What an event looks like when it leaves for the bot: the Network ones keep only the fields the page tool waits on.
pub fn clean_event(msg: &Value) -> Value {
    let keep: &[&str] = match msg.get("method").and_then(Value::as_str) {
        Some("Network.requestWillBeSent") => &["requestId", "type", "timestamp"],
        Some("Network.loadingFinished") | Some("Network.loadingFailed") => &["requestId", "timestamp"],
        _ => return msg.clone(),
    };
    let params: serde_json::Map<String, Value> = msg.get("params").and_then(Value::as_object).map(|p| p.iter().filter(|(k, _)| keep.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    let mut out = json!({ "method": msg["method"], "params": params });
    if let Some(s) = msg.get("sessionId") {
        out["sessionId"] = s.clone();
    }
    out
}

/// Rewrites the parameters of an allowed request so the bot cannot widen what the method does. Applied to the parsed message the proxy
/// forwards (never the raw text, so a duplicate key cannot ride along).
pub fn pin_request(msg: &mut Value) {
    let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_string) else { return };
    let set = |msg: &mut Value, params: Value| msg["params"] = params;
    match method.as_str() {
        // A script run as if by a click can open windows and follow links that start programs on Windows.
        "Runtime.evaluate" | "Runtime.callFunctionOn" => {
            if !msg["params"].is_object() {
                msg["params"] = json!({});
            }
            msg["params"]["userGesture"] = json!(false);
        }
        // Bodies and headers are never asked for.
        "Network.enable" => set(msg, json!({ "maxPostDataSize": 0 })),
        "Page.createIsolatedWorld" => {
            if let Some(p) = msg.get_mut("params").and_then(Value::as_object_mut) {
                p.remove("grantUniveralAccess");
                p.remove("grantUniversalAccess");
            }
        }
        // Frames only: no workers, no webview guests, and the app is never paused waiting for us.
        "Target.setAutoAttach" => set(msg, json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": [{ "type": "iframe" }] })),
        _ => {}
    }
}

/// A page the person picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Send to the app unchanged.
    Forward,
    /// Answer the bot from here; nothing goes to the app. The value is the `result`.
    Answer(Value),
    /// Refuse with this reason (the proxy journals "blocked: <method>").
    Block(&'static str),
    /// Not yet: the call names a script context (or a frame) whose Node probe has not answered. The state keeps the message and gives it
    /// back from `release_waiting` once the probe has passed.
    Wait,
}

/// How long a call may wait for a probe before it is refused.
pub const WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// One bot connection's view: the picked pages, the sessions that belong to them and the requests waiting for an answer.
pub struct State {
    picked: Vec<Page>,
    sessions: HashSet<String>,
    /// Frame sessions whose scripts have not been checked for Node access yet: nothing runs in them until the check passes.
    unchecked: HashSet<String>,
    /// Script contexts (session, id) announced by the app whose Node probe has not passed yet: nothing runs in them.
    unprobed: HashSet<(String, i64)>,
    pending: HashMap<i64, String>,
    /// Calls held for a probe, with when they came.
    waiting: Vec<(Value, std::time::Instant)>,
    /// Messages the proxy itself sends to the app (a `Runtime.enable` on every session it learns, so every context is announced and probed).
    outbox: Vec<Value>,
    pub lease_held_by_person: bool,
}

impl State {
    pub fn new(picked: Vec<Page>) -> State {
        State { picked, sessions: HashSet::new(), unchecked: HashSet::new(), unprobed: HashSet::new(), pending: HashMap::new(), waiting: Vec::new(), outbox: Vec::new(), lease_held_by_person: false }
    }

    /// A session is learned: nothing runs in it until a context of it has passed the Node probe, and the proxy turns `Runtime.enable` on
    /// itself so the contexts that already exist are announced (the bot may never enable it, or enable it too late).
    fn learn(&mut self, session: &str) {
        self.sessions.insert(session.to_string());
        self.unchecked.insert(session.to_string());
        self.outbox.push(json!({ "id": probe_id(), "sessionId": session, "method": "Runtime.enable", "params": {} }));
    }

    /// What the proxy has to send to the app on its own now.
    pub fn take_outbox(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.outbox)
    }

    /// After a probe answered: the held calls that can go now (with what to do with them), and the ones that waited too long (refused).
    pub fn release_waiting(&mut self) -> Vec<(Value, Decision)> {
        let mut out = Vec::new();
        for (msg, since) in std::mem::take(&mut self.waiting) {
            match self.decide(&msg) {
                Decision::Wait if since.elapsed() >= WAIT_LIMIT => out.push((msg, Decision::Block("a check of the page did not finish in time"))),
                Decision::Wait => self.waiting.push((msg, since)),
                d => {
                    self.remember(&msg, &d);
                    out.push((msg, d));
                }
            }
        }
        out
    }

    pub fn has_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn is_picked(&self, id: &str) -> bool {
        self.picked.iter().any(|p| p.id == id)
    }

    /// The session and context id of a new script context in a session of ours: the proxy asks the page about Node before the bot hears of
    /// it, and until the answer is good nothing runs in that context.
    pub fn new_context(&mut self, msg: &Value) -> Option<(String, i64)> {
        if msg.get("method").and_then(Value::as_str) != Some("Runtime.executionContextCreated") {
            return None;
        }
        let session = msg.get("sessionId").and_then(Value::as_str).filter(|s| self.sessions.contains(*s))?.to_string();
        let id = msg.pointer("/params/context/id").and_then(Value::as_i64)?;
        self.unprobed.insert((session.clone(), id));
        Some((session, id))
    }

    /// The probe of this context passed: it may be used, and so may its session.
    pub fn checked(&mut self, session: &str, context: i64) {
        self.unprobed.remove(&(session.to_string(), context));
        self.unchecked.remove(session);
    }

    /// The context went away before it was probed.
    pub fn context_gone(&mut self, session: &str, context: i64) {
        self.unprobed.remove(&(session.to_string(), context));
    }

    fn waits_for_probe(&self, session: &str, params: Option<&Value>) -> bool {
        let named = params.and_then(|p| p.get("contextId").or_else(|| p.get("executionContextId"))).and_then(Value::as_i64);
        match named {
            Some(id) => self.unprobed.contains(&(session.to_string(), id)),
            None => self.unprobed.iter().any(|(s, _)| s == session),
        }
    }

    /// The decision for one message from the bot. A `Forward` also remembers the id, so the answer is let back through; a `Wait` keeps the
    /// message for `release_waiting`.
    pub fn from_guest(&mut self, msg: &Value) -> Decision {
        let decision = self.decide(msg);
        if decision == Decision::Wait {
            self.waiting.push((msg.clone(), std::time::Instant::now()));
        }
        self.remember(msg, &decision);
        decision
    }

    fn remember(&mut self, msg: &Value, decision: &Decision) {
        if *decision == Decision::Forward {
            if let (Some(id), Some(method)) = (msg.get("id").and_then(Value::as_i64), msg.get("method").and_then(Value::as_str)) {
                self.pending.insert(id, method.to_string());
            }
        }
    }

    fn decide(&self, msg: &Value) -> Decision {
        let (Some(method), Some(id)) = (msg.get("method").and_then(Value::as_str), msg.get("id").and_then(Value::as_i64)) else {
            return Decision::Block("malformed");
        };
        let session = msg.get("sessionId").and_then(Value::as_str);
        let params = msg.get("params");
        // The ids the proxy uses for its own questions are not the bot's.
        if id >= PROBE_ID_BASE {
            return Decision::Block("reserved id");
        }
        let decision = match method {
            "Target.getTargets" => {
                let infos: Vec<Value> = self
                    .picked
                    .iter()
                    .map(|p| json!({ "targetId": p.id, "type": "page", "title": p.title, "url": p.url, "attached": false, "canAccessOpener": false }))
                    .collect();
                Decision::Answer(json!({ "targetInfos": infos }))
            }
            "Target.attachToTarget" => {
                let target = params.and_then(|p| p.get("targetId")).and_then(Value::as_str).unwrap_or("");
                let flat = params.and_then(|p| p.get("flatten")).and_then(Value::as_bool) == Some(true);
                if session.is_none() && self.is_picked(target) && flat {
                    Decision::Forward
                } else {
                    Decision::Block("target not picked")
                }
            }
            "Target.setAutoAttach" => match session {
                Some(s) if self.sessions.contains(s) => Decision::Forward,
                _ => Decision::Block("setAutoAttach needs a known session"),
            },
            m if m.starts_with("Target.") => Decision::Block("Target.* never forwarded"),
            _ => match session {
                None => Decision::Block("browser-level method"),
                Some(s) if !self.sessions.contains(s) => Decision::Block("unknown session"),
                Some(_) if !ALLOW.contains(&method) => Decision::Block("not on allowlist"),
                Some(_) if self.lease_held_by_person && method.starts_with("Input.") => Decision::Block("LEASE_HELD_BY_PERSON"),
                // A script context that has not been probed yet runs nothing: a call that names it, or names none while one is waiting (the
                // default context may be that one), is refused for now.
                Some(s) if matches!(method, "Runtime.evaluate" | "Runtime.callFunctionOn" | "DOM.resolveNode") && self.waits_for_probe(s, params) => {
                    Decision::Wait
                }
                // A frame that has not been checked for Node access yet runs nothing and is not touched.
                Some(s) if self.unchecked.contains(s) && !matches!(method, "Runtime.enable" | "Page.enable" | "Network.enable" | "Page.getFrameTree" | "Page.setLifecycleEventsEnabled") => {
                    Decision::Wait
                }
                Some(_) => Decision::Forward,
            },
        };
        decision
    }

    /// Whether one message from the app goes on to the bot. Learns the sessions of picked pages and their frames.
    pub fn from_app(&mut self, msg: &Value) -> bool {
        if let Some(id) = msg.get("id").and_then(Value::as_i64) {
            let Some(method) = self.pending.remove(&id) else { return false };
            if method == "Target.attachToTarget" {
                if let Some(s) = msg.pointer("/result/sessionId").and_then(Value::as_str) {
                    self.learn(s);
                }
            }
            return true;
        }
        let Some(method) = msg.get("method").and_then(Value::as_str) else { return false };
        let parent = msg.get("sessionId").and_then(Value::as_str);
        let child = msg.pointer("/params/sessionId").and_then(Value::as_str);
        match method {
            "Target.attachedToTarget" => {
                // A frame attached under a known session, or (browser-level, no session id) the picked page itself.
                let page = msg.pointer("/params/targetInfo/targetId").and_then(Value::as_str).is_some_and(|t| self.is_picked(t));
                // Only frames below a known session: never a worker, a webview guest or a window the page opened.
                let frame = msg.pointer("/params/targetInfo/type").and_then(Value::as_str) == Some("iframe");
                match (parent, child) {
                    (Some(p), Some(c)) if self.sessions.contains(p) && frame => {
                        self.learn(c);
                        true
                    }
                    (None, Some(c)) if page => {
                        self.learn(c);
                        true
                    }
                    _ => false,
                }
            }
            "Target.detachedFromTarget" => {
                if let Some(c) = child {
                    self.sessions.remove(c);
                    self.unchecked.remove(c);
                }
                false
            }
            m if m.starts_with("Target.") => false,
            m => EVENTS.contains(&m) && parent.is_some_and(|p| self.sessions.contains(p)),
        }
    }
}

/// The error the bot's page tool gets for a refused call.
pub fn block_reply(msg: &Value, why: &str) -> Value {
    let mut out = json!({ "id": msg.get("id"), "error": { "code": -32601, "message": format!("blocked by lend proxy: {why}") } });
    if let Some(s) = msg.get("sessionId") {
        out["sessionId"] = s.clone();
    }
    out
}

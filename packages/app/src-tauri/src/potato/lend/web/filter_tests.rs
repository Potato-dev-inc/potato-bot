use super::filter::*;
use serde_json::{json, Value};

fn state() -> State {
    State::new(vec![Page { id: "P1".into(), title: "Main".into(), url: "app://main".into() }])
}

fn call(id: i64, method: &str, session: Option<&str>, params: Value) -> Value {
    let mut m = json!({ "id": id, "method": method, "params": params });
    if let Some(s) = session {
        m["sessionId"] = json!(s);
    }
    m
}

/// A state with page P1 attached as session S1.
fn attached() -> State {
    let mut st = state();
    assert_eq!(st.from_guest(&call(1, "Target.attachToTarget", None, json!({ "targetId": "P1", "flatten": true }))), Decision::Forward);
    assert!(st.from_app(&json!({ "id": 1, "result": { "sessionId": "S1" } })));
    st.checked("S1", 0);
    st
}

#[test]
fn get_targets_lists_only_picked_pages() {
    let mut st = state();
    let Decision::Answer(v) = st.from_guest(&call(1, "Target.getTargets", None, json!({}))) else { panic!("not answered") };
    let infos = v["targetInfos"].as_array().unwrap();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0]["targetId"], "P1");
    assert_eq!(infos[0]["type"], "page");
}

#[test]
fn attach_needs_a_picked_page_and_flatten() {
    let mut st = state();
    assert!(matches!(st.from_guest(&call(1, "Target.attachToTarget", None, json!({ "targetId": "OTHER", "flatten": true }))), Decision::Block(_)));
    assert!(matches!(st.from_guest(&call(2, "Target.attachToTarget", None, json!({ "targetId": "P1", "flatten": false }))), Decision::Block(_)));
    assert!(matches!(st.from_guest(&call(3, "Target.attachToTarget", None, json!({ "targetId": "P1" }))), Decision::Block(_)));
    assert_eq!(st.from_guest(&call(4, "Target.attachToTarget", None, json!({ "targetId": "P1", "flatten": true }))), Decision::Forward);
}

#[test]
fn allowed_methods_pass_on_a_known_session() {
    let mut st = attached();
    for (i, m) in ALLOW.iter().enumerate() {
        assert_eq!(st.from_guest(&call(10 + i as i64, m, Some("S1"), json!({}))), Decision::Forward, "{m}");
    }
}

#[test]
fn every_blocked_method_is_refused() {
    let mut st = attached();
    let blocked = [
        "Browser.close", "Browser.getVersion", "Browser.setDownloadBehavior", "Target.createTarget", "Target.closeTarget", "Target.exposeDevToolsProtocol",
        "Target.createBrowserContext", "Target.getTargetInfo", "Target.setDiscoverTargets", "Page.navigate", "Page.reload", "Page.setDocumentContent",
        "Network.getAllCookies", "Network.getCookies", "Network.deleteCookies", "Network.setCookie", "Storage.getCookies", "Storage.clearDataForOrigin",
        "DOM.setFileInputFiles", "IO.read", "Fetch.enable", "Fetch.fulfillRequest", "Tracing.start", "SystemInfo.getInfo", "Debugger.enable",
        "Emulation.setUserAgentOverride", "Page.captureScreenshot", "Runtime.compileScript",
    ];
    for (i, m) in blocked.iter().enumerate() {
        assert!(matches!(st.from_guest(&call(100 + i as i64, m, Some("S1"), json!({}))), Decision::Block(_)), "{m} must be blocked");
        assert!(matches!(st.from_guest(&call(200 + i as i64, m, None, json!({}))), Decision::Block(_)), "{m} must be blocked without a session");
    }
}

#[test]
fn unknown_session_and_browser_level_are_refused() {
    let mut st = attached();
    assert_eq!(st.from_guest(&call(5, "Runtime.evaluate", Some("NOPE"), json!({}))), Decision::Block("unknown session"));
    assert_eq!(st.from_guest(&call(6, "Runtime.evaluate", None, json!({}))), Decision::Block("browser-level method"));
}

#[test]
fn malformed_messages_are_refused() {
    let mut st = attached();
    assert!(matches!(st.from_guest(&json!({ "method": "Runtime.evaluate" })), Decision::Block("malformed")));
    assert!(matches!(st.from_guest(&json!({ "id": 1 })), Decision::Block("malformed")));
    assert!(matches!(st.from_guest(&json!({ "id": "1", "method": "Runtime.evaluate" })), Decision::Block("malformed")));
}

#[test]
fn input_is_refused_while_the_person_holds_the_lease() {
    let mut st = attached();
    st.lease_held_by_person = true;
    for m in ["Input.dispatchMouseEvent", "Input.dispatchKeyEvent", "Input.insertText"] {
        assert_eq!(st.from_guest(&call(7, m, Some("S1"), json!({}))), Decision::Block("LEASE_HELD_BY_PERSON"));
    }
    assert_eq!(st.from_guest(&call(8, "Runtime.evaluate", Some("S1"), json!({}))), Decision::Forward);
    st.lease_held_by_person = false;
    assert_eq!(st.from_guest(&call(9, "Input.insertText", Some("S1"), json!({}))), Decision::Forward);
}

#[test]
fn auto_attach_needs_a_known_session_and_tracks_frames() {
    let mut st = state();
    assert!(matches!(st.from_guest(&call(1, "Target.setAutoAttach", None, json!({}))), Decision::Block(_)));
    let mut st = attached();
    assert_eq!(st.from_guest(&call(2, "Target.setAutoAttach", Some("S1"), json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }))), Decision::Forward);
    // an iframe session attached under the page's session is learned; the bot may then use it
    assert!(st.from_app(&json!({ "method": "Target.attachedToTarget", "sessionId": "S1", "params": { "sessionId": "F1", "targetInfo": { "targetId": "FR", "type": "iframe" } } })));
    st.checked("F1", 5);
    assert_eq!(st.from_guest(&call(3, "Runtime.evaluate", Some("F1"), json!({}))), Decision::Forward);
    assert!(matches!(st.from_guest(&call(4, "Page.navigate", Some("F1"), json!({}))), Decision::Block(_)));
    // a session attached under an unknown parent is not learned
    assert!(!st.from_app(&json!({ "method": "Target.attachedToTarget", "sessionId": "X", "params": { "sessionId": "F2", "targetInfo": { "targetId": "Z" } } })));
    assert_eq!(st.from_guest(&call(5, "Runtime.evaluate", Some("F2"), json!({}))), Decision::Block("unknown session"));
    // detach forgets it
    assert!(!st.from_app(&json!({ "method": "Target.detachedFromTarget", "params": { "sessionId": "F1" } })));
    assert_eq!(st.from_guest(&call(6, "Runtime.evaluate", Some("F1"), json!({}))), Decision::Block("unknown session"));
}

#[test]
fn browser_level_attach_event_is_accepted_only_for_a_picked_page() {
    let mut st = state();
    assert!(st.from_app(&json!({ "method": "Target.attachedToTarget", "params": { "sessionId": "S9", "targetInfo": { "targetId": "P1", "type": "page" } } })));
    st.checked("S9", 0);
    assert_eq!(st.from_guest(&call(1, "Runtime.evaluate", Some("S9"), json!({}))), Decision::Forward);
    assert!(!st.from_app(&json!({ "method": "Target.attachedToTarget", "params": { "sessionId": "S8", "targetInfo": { "targetId": "OTHER", "type": "page" } } })));
}

#[test]
fn app_messages_are_filtered() {
    let mut st = attached();
    // an answer nobody asked for is dropped, a asked-for one passes once
    assert!(!st.from_app(&json!({ "id": 99, "result": {} })));
    assert_eq!(st.from_guest(&call(50, "Runtime.evaluate", Some("S1"), json!({}))), Decision::Forward);
    assert!(st.from_app(&json!({ "id": 50, "sessionId": "S1", "result": {} })));
    assert!(!st.from_app(&json!({ "id": 50, "sessionId": "S1", "result": {} })));
    // events: known session passes, unknown session, other Target.* and browser-level ones are dropped
    assert!(st.from_app(&json!({ "method": "Runtime.executionContextCreated", "sessionId": "S1", "params": {} })));
    assert!(!st.from_app(&json!({ "method": "Runtime.executionContextCreated", "sessionId": "S2", "params": {} })));
    assert!(!st.from_app(&json!({ "method": "Target.targetCreated", "params": {} })));
    assert!(!st.from_app(&json!({ "method": "Browser.downloadWillBegin", "params": {} })));
}

#[test]
fn block_reply_keeps_id_and_session() {
    let m = call(4, "Page.navigate", Some("S1"), json!({}));
    let r = block_reply(&m, "not on allowlist");
    assert_eq!(r["id"], 4);
    assert_eq!(r["sessionId"], "S1");
    assert_eq!(r["error"]["code"], -32601);
}

#[test]
fn an_event_the_page_tool_does_not_read_is_dropped_even_on_a_known_session() {
    let mut st = state();
    st.from_guest(&json!({ "id": 1, "method": "Target.attachToTarget", "params": { "targetId": "P1", "flatten": true } }));
    st.from_app(&json!({ "id": 1, "result": { "sessionId": "S1" } }));
    for m in [
        "Network.requestWillBeSentExtraInfo",
        "Network.responseReceivedExtraInfo",
        "Network.responseReceived",
        "Network.dataReceived",
        "Runtime.consoleAPICalled",
        "Runtime.exceptionThrown",
        "Page.javascriptDialogOpening",
        "Page.downloadWillBegin",
        "Fetch.requestPaused",
        "DOM.documentUpdated",
        "Security.certificateError",
    ] {
        assert!(!st.from_app(&json!({ "method": m, "sessionId": "S1", "params": { "headers": { "Cookie": "a=b" } } })), "{m}");
    }
    for m in ["Network.requestWillBeSent", "Network.loadingFinished", "Page.lifecycleEvent", "Runtime.executionContextCreated"] {
        assert!(st.from_app(&json!({ "method": m, "sessionId": "S1", "params": {} })), "{m}");
    }
}

#[test]
fn a_network_event_keeps_only_ids_and_times() {
    let sent = clean_event(&json!({
        "method": "Network.requestWillBeSent", "sessionId": "S1",
        "params": { "requestId": "r1", "type": "XHR", "timestamp": 1.5, "request": { "url": "https://x/?token=abc", "headers": { "Authorization": "Bearer abc", "Cookie": "sid=1" }, "postData": "password=hunter2" }, "initiator": {} }
    }));
    assert_eq!(sent, json!({ "method": "Network.requestWillBeSent", "sessionId": "S1", "params": { "requestId": "r1", "type": "XHR", "timestamp": 1.5 } }));
    let text = sent.to_string().to_lowercase();
    for secret in ["cookie", "authorization", "password", "token", "postdata", "headers"] {
        assert!(!text.contains(secret), "{secret}");
    }
    let done = clean_event(&json!({ "method": "Network.loadingFailed", "sessionId": "S1", "params": { "requestId": "r1", "timestamp": 2.0, "errorText": "net::ERR", "blockedReason": "x" } }));
    assert_eq!(done["params"], json!({ "requestId": "r1", "timestamp": 2.0 }));
    // another event is untouched
    let other = json!({ "method": "Page.lifecycleEvent", "sessionId": "S1", "params": { "name": "load" } });
    assert_eq!(clean_event(&other), other);
}

#[test]
fn allowed_requests_are_pinned() {
    let mut eval = json!({ "id": 1, "method": "Runtime.evaluate", "sessionId": "S1", "params": { "expression": "1", "userGesture": true } });
    pin_request(&mut eval);
    assert_eq!(eval["params"]["userGesture"], json!(false));
    let mut bare = json!({ "id": 1, "method": "Runtime.callFunctionOn", "sessionId": "S1", "params": { "functionDeclaration": "()=>1" } });
    pin_request(&mut bare);
    assert_eq!(bare["params"]["userGesture"], json!(false));
    let mut net = json!({ "id": 2, "method": "Network.enable", "sessionId": "S1", "params": { "maxPostDataSize": 65536 } });
    pin_request(&mut net);
    assert_eq!(net["params"], json!({ "maxPostDataSize": 0 }));
    let mut world = json!({ "id": 3, "method": "Page.createIsolatedWorld", "sessionId": "S1", "params": { "frameId": "f", "grantUniveralAccess": true, "grantUniversalAccess": true } });
    pin_request(&mut world);
    assert_eq!(world["params"], json!({ "frameId": "f" }));
    let mut auto = json!({ "id": 4, "method": "Target.setAutoAttach", "sessionId": "S1", "params": { "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": false, "filter": [{ "type": "worker" }] } });
    pin_request(&mut auto);
    assert_eq!(auto["params"], json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true, "filter": [{ "type": "iframe" }] }));
}

#[test]
fn only_frames_are_admitted_below_a_page_and_they_run_nothing_until_checked() {
    let mut st = state();
    st.from_guest(&call(1, "Target.attachToTarget", None, json!({ "targetId": "P1", "flatten": true })));
    assert!(st.from_app(&json!({ "id": 1, "result": { "sessionId": "S1" } })));
    let attached = |sid: &str, kind: &str| json!({ "method": "Target.attachedToTarget", "sessionId": "S1", "params": { "sessionId": sid, "targetInfo": { "targetId": sid, "type": kind } } });
    for kind in ["worker", "service_worker", "webview", "page", "shared_worker"] {
        assert!(!st.from_app(&attached("W", kind)), "{kind}");
        assert_eq!(st.from_guest(&call(2, "Runtime.evaluate", Some("W"), json!({}))), Decision::Block("unknown session"), "{kind}");
    }
    assert!(st.from_app(&attached("F1", "iframe")));
    assert_eq!(st.from_guest(&call(3, "Runtime.evaluate", Some("F1"), json!({}))), Decision::Wait, "kept until the frame is checked");
    assert_eq!(st.from_guest(&call(4, "Runtime.enable", Some("F1"), json!({}))), Decision::Forward);
    // the context event names the session and context to ask about
    let event = json!({ "method": "Runtime.executionContextCreated", "sessionId": "F1", "params": { "context": { "id": 5 } } });
    assert_eq!(st.new_context(&event), Some(("F1".to_string(), 5)));
    assert_eq!(st.new_context(&json!({ "method": "Runtime.executionContextCreated", "sessionId": "NOPE", "params": { "context": { "id": 5 } } })), None);
    st.checked("F1", 5);
    // the call that waited goes now, and later ones go at once
    let released = st.release_waiting();
    assert_eq!(released.len(), 1);
    assert_eq!((released[0].0["id"].as_i64(), &released[0].1), (Some(3), &Decision::Forward));
    assert_eq!(st.from_guest(&call(5, "Runtime.evaluate", Some("F1"), json!({}))), Decision::Forward);
}

#[test]
fn a_session_the_proxy_learns_gets_its_own_runtime_enable_and_nothing_runs_until_a_context_passes() {
    let mut st = state();
    st.from_guest(&call(1, "Target.attachToTarget", None, json!({ "targetId": "P1", "flatten": true })));
    assert!(st.take_outbox().is_empty());
    assert!(st.from_app(&json!({ "id": 1, "result": { "sessionId": "S1" } })));
    let out = st.take_outbox();
    assert_eq!(out.len(), 1);
    assert_eq!((out[0]["method"].as_str(), out[0]["sessionId"].as_str()), (Some("Runtime.enable"), Some("S1")));
    let id = out[0]["id"].as_i64().unwrap();
    assert!((PROBE_ID_BASE..i64::from(i32::MAX)).contains(&id), "a 32-bit id in the proxy's range: {id}");
    assert!(st.take_outbox().is_empty());
    // before any context passed, even the bot's evaluate with no Runtime.enable of its own waits
    assert_eq!(st.from_guest(&call(2, "Runtime.evaluate", Some("S1"), json!({}))), Decision::Wait);
    // the proxy's own enable is answered to nobody
    assert!(!st.from_app(&json!({ "id": id, "sessionId": "S1", "result": {} })));
}

#[test]
fn the_proxy_s_own_ids_are_not_the_bot_s_and_a_context_waiting_for_its_probe_runs_nothing() {
    let mut st = attached();
    assert_eq!(st.from_guest(&call(PROBE_ID_BASE, "Runtime.evaluate", Some("S1"), json!({}))), Decision::Block("reserved id"));
    assert_eq!(st.from_guest(&call(PROBE_ID_BASE + 77, "Runtime.enable", Some("S1"), json!({}))), Decision::Block("reserved id"));
    assert_eq!(st.from_guest(&call(1, "Runtime.evaluate", Some("S1"), json!({}))), Decision::Forward);
    let created = |id: i64| json!({ "method": "Runtime.executionContextCreated", "sessionId": "S1", "params": { "context": { "id": id } } });
    st.new_context(&created(4));
    // no context named: the default one may be the waiting one; the waiting one named; both are kept
    assert_eq!(st.from_guest(&call(2, "Runtime.evaluate", Some("S1"), json!({}))), Decision::Wait);
    assert_eq!(st.from_guest(&call(3, "Runtime.evaluate", Some("S1"), json!({ "contextId": 4 }))), Decision::Wait);
    // an older, checked context can still be named
    assert_eq!(st.from_guest(&call(4, "Runtime.callFunctionOn", Some("S1"), json!({ "executionContextId": 1 }))), Decision::Forward);
    // a second context: the first passing releases only the call that named it
    st.new_context(&created(5));
    st.checked("S1", 4);
    let released = st.release_waiting();
    assert_eq!(released.iter().map(|(m, d)| (m["id"].as_i64().unwrap(), d.clone())).collect::<Vec<_>>(), vec![(3, Decision::Forward)]);
    assert_eq!(st.from_guest(&call(5, "Runtime.evaluate", Some("S1"), json!({ "contextId": 5 }))), Decision::Wait);
    st.context_gone("S1", 5);
    let released = st.release_waiting();
    assert_eq!(released.iter().map(|(m, _)| m["id"].as_i64().unwrap()).collect::<Vec<_>>(), vec![2, 5]);
    assert!(released.iter().all(|(_, d)| *d == Decision::Forward));
    assert_eq!(st.from_guest(&call(6, "Runtime.evaluate", Some("S1"), json!({}))), Decision::Forward);
}

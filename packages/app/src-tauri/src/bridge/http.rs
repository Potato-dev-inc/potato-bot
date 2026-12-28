//! Minimal HTTP plumbing: connection parsing, query-string helpers and JSON responses.

use parking_lot::Mutex;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use tauri::AppHandle;

use super::errors::operation_http_error;
use super::router::route;
use super::sse::handle_sse;
use super::tool_names::bridge_tool_name;
use crate::events::SystemEvent;
use crate::mobile_pairing;
use crate::pty::PaneRegistry;

/// One parsed HTTP request: the head as received, the body, and whether the TCP peer is loopback.
pub(super) struct Request {
    pub method: String,
    pub target: String,
    pub headers_raw: String,
    pub body: Vec<u8>,
    pub peer_loopback: bool,
    /// Both ends of the connection, for the checks that need to know which process is calling.
    pub peer: Option<crate::companion::peer::Peer>,
}

/// Read one request off the socket. `Ok(None)` means the peer closed without sending anything.
pub(super) fn read_request(stream: &mut TcpStream) -> Result<Option<Request>, String> {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let header_end;
    loop {
        let n = stream
            .read(&mut chunk)
            .map_err(|err| format!("read request: {err}"))?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() > 1024 * 1024 {
            return Err("request headers too large".into());
        }
    }

    let headers_raw = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = headers_raw.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| "missing request line".to_string())?;
    let mut request_parts = request_line.split_whitespace();
    let method = request_parts.next().unwrap_or("GET").to_string();
    let target = request_parts.next().unwrap_or("/").to_string();
    let content_length = headers_raw
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    // handoff: never read past this route's limit (one byte more tells the route it is too big)
    let content_length = if crate::potato::handoff::serve::is_target(&target) { content_length.min(crate::potato::handoff::serve::MAX_BODY + 1) } else { content_length };

    // the bot's tools: the same, with room for one file
    let content_length = if target.starts_with(crate::potato::bot_tools_link::ROUTE) { content_length.min(crate::potato::bot_tools_link::MAX_BODY + 1) } else { content_length };

    let body_start = header_end + 4;
    while buf.len().saturating_sub(body_start) < content_length {
        let n = stream
            .read(&mut chunk)
            .map_err(|err| format!("read body: {err}"))?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = buf[body_start..body_start + content_length.min(buf.len().saturating_sub(body_start))]
        .to_vec();

    let peer_loopback = stream
        .peer_addr()
        .map(|addr| addr.ip().is_loopback())
        .unwrap_or(false);

    Ok(Some(Request {
        method,
        target,
        headers_raw,
        body,
        peer_loopback,
        peer: stream
            .peer_addr()
            .and_then(|remote| stream.local_addr().map(|local| crate::companion::peer::Peer { local, remote }))
            .ok(),
    }))
}

/// The authorization every request passes before any route runs: public paths are open, everything
/// else needs a paired-device bearer unless it is the local app (see `requires_pairing_token`).
/// `/events/ws` may carry its bearer in the `pm-bearer.<token>` subprotocol offer.
pub(super) fn gate(req: &Request) -> Result<mobile_pairing::Caller, (u16, serde_json::Value)> {
    gate_with(req, crate::potato::auth::brains())
}

/// [`gate`] over a given set of Potato Bot brains (the tests give it their own).
pub(super) fn gate_with(
    req: &Request,
    brains: &crate::potato::auth::Brains,
) -> Result<mobile_pairing::Caller, (u16, serde_json::Value)> {
    if req.method == "OPTIONS" {
        return Ok(mobile_pairing::Caller::Public);
    }
    let (path, _) = split_target(&req.target);
    let raw_segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let segments = mobile_pairing::normalize_bridge_segments(&raw_segments).to_vec();
    // Potato Bot: a brain is served `/potato/brain/*` and nothing else (404 for anyone who is not one, 403
    // POTATO_SCOPE for its token anywhere else, and for its own process asking without the token).
    match crate::potato::auth::gate(brains, &req.method, &segments, &req.headers_raw, req.peer_loopback, req.peer) {
        crate::potato::auth::Verdict::Pass => {}
        crate::potato::auth::Verdict::Brain(bot_id) => return Ok(mobile_pairing::Caller::Brain { bot_id }),
        crate::potato::auth::Verdict::Refuse(status, body) => return Err((status, body)),
    }
    // The sandbox screen viewer: the app's own webview, or a phone holding a link made for it (an iframe and a
    // websocket cannot carry a bearer). The sealed link itself is checked by the route.
    if let Some(verdict) = super::routes::potato_screen::gate(
        crate::potato::sandbox::screen::hub(),
        &req.headers_raw,
        req.peer_loopback,
        &segments,
    ) {
        return verdict;
    }
    mobile_pairing::authorize_caller(&req.headers_raw, req.peer_loopback, &segments, &req.method)
}

/// `GET /events/poll` for an authorized caller: the event-log payloads after `cursor`, with
/// terminal bytes left out unless the caller may watch (a revoked device gets nothing at all).
pub(super) fn events_poll(caller: &mobile_pairing::Caller, query: &str) -> serde_json::Value {
    let viewer = mobile_pairing::viewer_for(caller);
    let cursor = query_param(query, "cursor").and_then(|v| v.parse::<u64>().ok());
    let wait_ms = query_param(query, "wait_ms")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(20_000)
        .min(super::event_log::MAX_WAIT_MS);
    let poll = super::event_log::poll_for(
        cursor,
        std::time::Duration::from_millis(wait_ms),
        &|payload| viewer.view(payload).flatten(),
    );
    serde_json::to_value(poll).unwrap_or_default()
}

/// CORS response lines for a request. Only the app's own origins get an
/// `Access-Control-Allow-Origin`, echoed back: the webview (`tauri://localhost`,
/// `http(s)://tauri.localhost`) and loopback dev servers. The phone PWA needs none: it calls
/// `/bridge/*` on its own origin and `pwa_server` (or the Vite proxy) forwards it. A web page on
/// any other origin gets no CORS header, so the browser does not let it read an answer (or send a
/// preflighted request), and the bridge refuses it without a paired-device token anyway.
pub(super) fn cors_lines(headers: &str) -> String {
    let Some(origin) = mobile_pairing::header_value(headers, "Origin") else {
        return String::new();
    };
    if !mobile_pairing::is_app_origin(origin) {
        return "Vary: Origin\r\n".to_string();
    }
    format!(
        "Access-Control-Allow-Origin: {origin}\r\n\
         Vary: Origin\r\n\
         Access-Control-Allow-Methods: GET, POST, PATCH, DELETE, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Authorization, X-PM-Proxied, {}, X-Puppet-Master-Session\r\n",
        mobile_pairing::local_secret::HEADER
    )
}

pub(super) fn handle_connection(
    mut stream: TcpStream,
    registry: Arc<Mutex<PaneRegistry>>,
    app: AppHandle,
) -> Result<(), String> {
    let Some(req) = read_request(&mut stream)? else {
        return Ok(());
    };
    let cors = cors_lines(&req.headers_raw);
    let mut stream = CorsStream { stream: &mut stream, cors: &cors };
    // Brain routes send no CORS headers, whatever the answer (a preflight for them is just a 404).
    if req.method == "OPTIONS" && (is_brain_target(&req.target) || crate::potato::handoff::serve::is_target(&req.target)) { // handoff:
        return write_json(stream.stream, 404, &json!({ "error": "not found" }));
    }
    if req.method == "OPTIONS" {
        return write_json_cors(&mut stream, 204, &json!({}));
    }
    // Fail closed before any route, SSE or WebSocket handler runs. Each handler below checks again.
    let caller = match gate(&req) {
        Ok(caller) => caller,
        Err((status, value)) if is_brain_target(&req.target) || crate::potato::handoff::serve::is_target(&req.target) => return write_json(stream.stream, status, &value), // handoff:
        Err((status, value)) => return write_json_cors(&mut stream, status, &value),
    };
    // A Potato Bot brain: its own routes, answered here and never handed to the router. No CORS headers.
    if let mobile_pairing::Caller::Brain { bot_id } = &caller {
        let (path, query) = split_target(&req.target);
        let raw: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let segments = mobile_pairing::normalize_bridge_segments(&raw).to_vec();
        let (status, value) = match crate::potato::live::service() {
            Some(service) => super::routes::potato_brain::respond(&service, bot_id, &req.method, &segments, query, &req.body),
            None => super::routes::potato_brain::not_found(),
        };
        return write_json(stream.stream, status, &value);
    }
    // The sandbox screen viewer and its websocket: answered here, no CORS (the iframe is same-origin with its page).
    {
        let (path, _) = split_target(&req.target);
        let raw: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let segments = mobile_pairing::normalize_bridge_segments(&raw).to_vec();
        if super::routes::potato_screen::is_screen_path(&segments) {
            let hub = crate::potato::sandbox::screen::hub();
            let viewer = crate::potato::sandbox::screen_live::viewer_dir();
            return super::routes::potato_screen::serve(stream.stream, hub, viewer.as_deref(), &req.method, &req.headers_raw, &segments, &caller);
        }
    }
    // An outside agent using the bot's computer (Computer mode only; its own token; local callers only). No CORS headers.
    {
        let (path, _) = split_target(&req.target);
        let raw: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        if raw.starts_with(&["potato", "computer-agent"]) {
            let given = mobile_pairing::header_value(&req.headers_raw, crate::potato::computer_agent::HEADER);
            let local = caller == mobile_pairing::Caller::Local;
            let (status, value) = crate::potato::computer_agent::serve(local, given, &req.method, &raw, &req.body);
            return write_json(stream.stream, status, &value);
        }
    }
    // The bot's tools for an agent on this PC (one run's token; local callers only; a call waits for its answer). No CORS headers.
    {
        let (path, _) = split_target(&req.target);
        let raw: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        if raw.starts_with(&["potato", "bot-tools"]) {
            let given = mobile_pairing::header_value(&req.headers_raw, crate::potato::bot_tools_link::HEADER);
            let local = caller == mobile_pairing::Caller::Local;
            let (status, value) = crate::potato::bot_tools_link::serve(local, given, &req.method, &raw, &req.body);
            return write_json(stream.stream, status, &value);
        }
    }
    // handoff: another AI handing a job over (Labs switch; its own key; loopback only). No CORS headers, whatever the answer.
    if crate::potato::handoff::serve::is_target(&req.target) {
        let (path, _) = split_target(&req.target);
        let raw: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let (status, value) = crate::potato::handoff::serve::serve(caller == mobile_pairing::Caller::Local, &req.headers_raw, &req.method, &raw, &req.body);
        return write_json(stream.stream, status, &value);
    }
    if caller == mobile_pairing::Caller::Local {
        let (path, _) = split_target(&req.target);
        mobile_pairing::local_secret::observe_local_request(&req.headers_raw, &req.method, path);
    }
    let Request {
        method,
        target,
        headers_raw,
        body,
        peer_loopback,
        peer,
    } = req;
    let (method, target, body) = (method.as_str(), target.as_str(), body.as_slice());

    let (path, query) = split_target(target);
    let raw_segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let segments = mobile_pairing::normalize_bridge_segments(&raw_segments).to_vec();

    // Long-poll twin of `/events` for tunnels that buffer server-sent events (Cloudflare quick
    // tunnels): returns the SSE payloads after `cursor` as JSON `{cursor, data, gap}`.
    if segments == ["events", "poll"] && method == "GET" {
        let caller =
            match mobile_pairing::authorize_caller(&headers_raw, peer_loopback, &segments, method) {
                Ok(caller) => caller,
                Err((status, value)) => return write_json_cors(&mut stream, status, &value),
            };
        return write_json_cors(&mut stream, 200, &events_poll(&caller, query));
    }

    if segments == ["events"] && method == "GET" {
        let caller =
            match mobile_pairing::authorize_caller(&headers_raw, peer_loopback, &segments, method) {
                Ok(caller) => caller,
                Err((status, value)) => return write_json_cors(&mut stream, status, &value),
            };
        if let Err(error) = crate::mcp_sessions::authorize(
            request_session(&headers_raw),
            method,
            "/events",
            &json!({}),
        ) {
            let (status, value) = operation_http_error(error);
            return write_json_cors(&mut stream, status, &value);
        }
        handle_sse(stream.stream, registry, &app, mobile_pairing::viewer_for(&caller), &cors);
        return Ok(());
    }

    let bridge_tool = bridge_tool_name(method, &segments);
    if let Some(tool) = &bridge_tool {
        crate::event_log::append_bridge_event(SystemEvent::McpToolCalled { tool: tool.clone() });
    }

    let result = route(
        method,
        &segments,
        query,
        body,
        &registry,
        &app,
        &headers_raw,
        peer_loopback,
        peer,
    );
    if let Some(tool) = bridge_tool {
        let (status, ok) = match &result {
            Ok((status, _)) => (*status, *status < 400),
            Err((status, _)) => (*status, false),
        };
        crate::event_log::append_bridge_event(SystemEvent::McpToolCompleted { tool, ok, status });
    }
    let (Ok((status, mut value)) | Err((status, mut value))) = result;
    // The pane list is open to every paired device, but a title is the first line of a task: a
    // device without `watch` gets a generic one (the same cut `event: panes` gets in the stream).
    if method == "GET" && segments == ["panes"] && !caller.may(mobile_pairing::Cap::Watch) {
        mobile_pairing::hide_pane_titles(&mut value);
    }
    write_json_cors(&mut stream, status, &value)
}

/// Whether a request target is under `/potato/brain/` (the routes of a Potato Bot brain).
fn is_brain_target(target: &str) -> bool {
    let (path, _) = split_target(target);
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    crate::potato::auth::is_brain_path(&segments)
}

pub(super) fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

pub(super) fn split_target(target: &str) -> (&str, &str) {
    target.split_once('?').unwrap_or((target, ""))
}

pub(super) fn query_param(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        if percent_decode(key).as_deref() == Some(name) {
            percent_decode(value)
        } else {
            None
        }
    })
}

pub(super) fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16)? as u8;
                let low = (bytes[index + 2] as char).to_digit(16)? as u8;
                decoded.push((high << 4) | low);
                index += 3;
            }
            b'%' => return None,
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

/// A response socket and the CORS lines for the request it answers.
pub(super) struct CorsStream<'a> {
    pub stream: &'a mut TcpStream,
    pub cors: &'a str,
}

pub(super) fn write_json_cors(
    out: &mut CorsStream<'_>,
    status: u16,
    value: &serde_json::Value,
) -> Result<(), String> {
    write_json_with(out.stream, status, value, out.cors)
}

/// A JSON response with no CORS header (callers outside a browser request).
#[allow(dead_code)]
pub(super) fn write_json(
    stream: &mut TcpStream,
    status: u16,
    value: &serde_json::Value,
) -> Result<(), String> {
    write_json_with(stream, status, value, "")
}

fn write_json_with(
    stream: &mut TcpStream,
    status: u16,
    value: &serde_json::Value,
    cors: &str,
) -> Result<(), String> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        401 => "Unauthorized",
        403 => "Forbidden",
        409 => "Conflict",
        503 => "Service Unavailable",
        500 => "Internal Server Error",
        _ => "OK",
    };
    let body = if status == 204 {
        String::new()
    } else {
        serde_json::to_string(value).map_err(|err| format!("serialize response: {err}"))?
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         {cors}\
         Connection: close\r\n\
         \r\n\
         {}",
        body.len(),
        body
    );
    stream
        .write_all(response.as_bytes())
        .map_err(|err| format!("write response: {err}"))
}

pub(super) fn request_session(headers: &str) -> Option<&str> {
    let session = headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.eq_ignore_ascii_case("x-puppet-master-session") && !value.trim().is_empty())
            .then_some(value.trim())
    })?;
    // The MCP process also names itself so a dead one can be told apart from a live one.
    let pid = headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("x-puppet-master-pid")
            .then(|| value.trim().parse::<u32>().ok())
            .flatten()
    });
    if let Some(pid) = pid {
        crate::mcp_sessions::note_session_pid(session, pid);
    }
    // The host's own name, only ever a label on a consent card.
    let client = headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("x-puppet-master-client").then(|| value.trim())
    });
    if let Some(client) = client {
        crate::mcp_sessions::note_session_client(session, client);
    }
    // The pane the agent runs in, only ever a hint for nesting helper panes in the sidebar.
    let pane = headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case("x-puppet-master-pane").then(|| value.trim())
    });
    if let Some(pane) = pane {
        crate::mcp_sessions::note_session_pane(session, pane);
    }
    Some(session)
}

/// Test double for the bridge listener: the real `read_request` + `gate` (the same authorization
/// `handle_connection` runs before any route), with the `AppHandle`-bound dispatch replaced by a
/// reply that reports what the real routes would have been told: `{"authorized":true,
/// "target", "proxied_markers", "device_caps"}`.
#[cfg(test)]
pub(crate) fn spawn_gate_listener() -> std::net::SocketAddr {
    spawn_test_listener(false, None)
}

/// [`spawn_gate_listener`] with its own Potato Bot brains and service: a brain that passes the gate is
/// answered by the real brain routes over that service, and anything else gets the stub reply.
#[cfg(test)]
pub(crate) fn spawn_potato_listener(
    brains: Arc<crate::potato::auth::Brains>,
    service: Arc<crate::potato::service::Service>,
) -> std::net::SocketAddr {
    spawn_test_listener(false, Some((brains, service)))
}

/// [`spawn_gate_listener`], but `GET /events/poll` runs the real long-poll handler (per-device
/// terminal filtering) instead of the stub reply.
#[cfg(test)]
pub(crate) fn spawn_device_gate_listener() -> std::net::SocketAddr {
    spawn_test_listener(true, None)
}

#[cfg(test)]
type TestPotato = Option<(Arc<crate::potato::auth::Brains>, Arc<crate::potato::service::Service>)>;

#[cfg(test)]
fn spawn_test_listener(real_poll: bool, potato: TestPotato) -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind test bridge");
    let addr = listener.local_addr().expect("test bridge addr");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let potato = potato.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let Ok(Some(req)) = read_request(&mut stream) else {
                    return;
                };
                let cors = cors_lines(&req.headers_raw);
                let mut stream = CorsStream { stream: &mut stream, cors: &cors };
                let (path, query) = split_target(&req.target);
                if req.method == "OPTIONS" && (is_brain_target(&req.target) || crate::potato::handoff::serve::is_target(&req.target)) { // handoff:
                    let _ = write_json(stream.stream, 404, &json!({ "error": "not found" }));
                    return;
                }
                let gated = match &potato {
                    Some((brains, _)) => gate_with(&req, brains),
                    None => gate(&req),
                };
                if gated == Ok(mobile_pairing::Caller::Local) {
                    mobile_pairing::local_secret::observe_local_request(&req.headers_raw, &req.method, path);
                }
                // handoff: the same route and the same no-CORS rule as `handle_connection`.
                if let (true, Ok(caller)) = (crate::potato::handoff::serve::is_target(&req.target), &gated) {
                    let raw: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
                    let (status, value) = crate::potato::handoff::serve::serve(*caller == mobile_pairing::Caller::Local, &req.headers_raw, &req.method, &raw, &req.body);
                    let _ = write_json(stream.stream, status, &value);
                    return;
                }
                let _ = match gated {
                    Err((status, value)) if is_brain_target(&req.target) || crate::potato::handoff::serve::is_target(&req.target) => write_json(stream.stream, status, &value),
                    Err((status, value)) => write_json_cors(&mut stream, status, &value),
                    Ok(mobile_pairing::Caller::Brain { bot_id }) => {
                        let raw: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
                        let segments = mobile_pairing::normalize_bridge_segments(&raw).to_vec();
                        let (status, value) = match &potato {
                            Some((_, service)) => super::routes::potato_brain::respond(service, &bot_id, &req.method, &segments, query, &req.body),
                            None => super::routes::potato_brain::not_found(),
                        };
                        write_json(stream.stream, status, &value)
                    }
                    // The real long-poll handler, so tests see what a device really receives.
                    Ok(caller) if real_poll && path.trim_start_matches("/bridge") == "/events/poll" => {
                        write_json_cors(&mut stream, 200, &events_poll(&caller, query))
                    }

                    Ok(caller) => write_json_cors(
                        &mut stream,
                        200,
                        &json!({
                            "authorized": true,
                            "target": req.target,
                            "proxied_markers": req
                                .headers_raw
                                .lines()
                                .filter_map(|line| line.split_once(':'))
                                .filter(|(key, _)| key.trim().eq_ignore_ascii_case("x-pm-proxied"))
                                .map(|(_, value)| value.trim().to_string())
                                .collect::<Vec<_>>(),

                            "device_caps": match &caller {
                                mobile_pairing::Caller::Device { caps, .. } => {
                                    serde_json::to_value(caps).unwrap_or_default()
                                }
                                _ => serde_json::Value::Null,
                            },
                        }),
                    ),
                };
            });
        }
    });
    addr
}

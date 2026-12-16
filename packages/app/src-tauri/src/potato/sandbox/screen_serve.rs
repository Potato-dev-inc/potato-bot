//! The sealed-link serving that both servers share: the bridge (`bridge/routes/potato_screen.rs`, for the app's
//! webview) and the phone server (`potato/phone/screen_routes.rs`, for a paired phone). One copy of the rules:
//!
//! - `GET <sealed>/embed.html` (and the viewer's own scripts and `novnc/`): the files of the viewer folder. The page
//!   gets its parent-origin allowlist filled in (the caller gives the origins) and is sent with
//!   `Cache-Control: no-store, no-transform`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and a
//!   `frame-ancestors` policy for those same origins.
//! - `GET <sealed>/websockify` with `Upgrade: websocket`: relayed byte for byte to the guest's websockify on
//!   `127.0.0.1:<view port>`. Only the handshake headers the websocket needs are forwarded (no cookie, no bearer, no
//!   local secret, no `Origin`). While the relay is open it is checked every second and closed the moment the link
//!   stops being good.
//!
//! The caller has already decided WHO is asking (`audience`) and gives `still_allowed`, the question "may this caller
//! still do what the link is for" (a phone's pairing can be revoked or cut down while a relay is open). The sealed
//! link decides what is reached (`ScreenHub::open`). The VNC password is never in a path or a query and never on
//! this side of the viewer. Nothing here logs.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::screen::{self, Audience, Mode, ScreenError, ScreenHub};
use crate::mobile_pairing;

const HEAD_LIMIT: usize = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// "May the caller still do what a link of this mode is for?" Asked once a second while a websocket is open.
pub type StillAllowed = Arc<dyn Fn(Mode) -> bool + Send + Sync>;

pub fn not_found() -> (u16, Value) {
    (404, json!({ "error": "not found" }))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        410 => "Gone",
        502 => "Bad Gateway",
        _ => "Service Unavailable",
    }
}

/// The headers of every answer from this file: nothing is kept, nothing is rewritten on the way, nothing is sniffed.
const COMMON: &str = "Cache-Control: no-store, no-transform\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n";

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, extra: &str, body: &[u8], head_only: bool) -> Result<(), String> {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{COMMON}{extra}\r\n",
        reason(status),
        body.len()
    );
    stream.write_all(head.as_bytes()).map_err(|e| format!("write response: {e}"))?;
    if !head_only {
        stream.write_all(body).map_err(|e| format!("write response: {e}"))?;
    }
    Ok(())
}

pub fn respond_json(stream: &mut TcpStream, status: u16, value: &Value) -> Result<(), String> {
    respond(stream, status, "application/json; charset=utf-8", "", value.to_string().as_bytes(), false)
}

fn respond_error(stream: &mut TcpStream, error: &ScreenError) -> Result<(), String> {
    respond_json(stream, error.status(), &error.json())
}

/// One request under a sealed link. `sealed` and `rest` are what follows the route root. `origins` are the parent
/// origins the page may post to and be framed by. `viewer` is the folder with `embed.html` and `novnc/`.
#[allow(clippy::too_many_arguments)]
pub fn serve_sealed(
    stream: &mut TcpStream,
    hub: &Arc<ScreenHub>,
    viewer: Option<&Path>,
    method: &str,
    headers: &str,
    sealed: &str,
    rest: &[&str],
    audience: &Audience,
    origins: &[String],
    still_allowed: StillAllowed,
) -> Result<(), String> {
    let grant = match hub.open(sealed, audience) {
        Ok(grant) => grant,
        Err(error) => return respond_error(stream, &error),
    };
    if rest == [screen::WEBSOCKET_FILE] {
        if method != "GET" || !is_websocket_upgrade(headers) {
            return respond_json(stream, 400, &json!({ "error": "a websocket upgrade is expected here" }));
        }
        let (hub, audience, check_grant) = (hub.clone(), audience.clone(), grant.clone());
        let check = move || hub.revalidate(&check_grant, &audience).is_ok() && still_allowed(check_grant.claims.m);
        let token = grant.token.as_ref().map(|t| t.as_str());
        return relay_websocket(stream, grant.port, token, headers, check, screen::RECHECK_EVERY);
    }
    if method != "GET" && method != "HEAD" {
        return respond_json(stream, 405, &json!({ "error": "method not allowed" }));
    }
    let Some(rel) = screen::viewer_file(rest) else { return respond_json(stream, 404, &not_found().1) };
    let Some(root) = viewer else {
        return respond_json(stream, 503, &json!({ "code": "SCREEN_VIEWER_MISSING", "error": "The screen viewer files are missing from this install." }));
    };
    let Some(bytes) = read_viewer_file(root, &rel) else { return respond_json(stream, 404, &not_found().1) };
    if rel == "embed.html" {
        let page = screen::fill_viewer_page(&String::from_utf8_lossy(&bytes), origins);
        let extra = format!("Content-Security-Policy: {}\r\n", screen::frame_policy(origins));
        return respond(stream, 200, screen::content_type(&rel), &extra, page.as_bytes(), method == "HEAD");
    }
    respond(stream, 200, screen::content_type(&rel), "", &bytes, method == "HEAD")
}

pub fn is_websocket_upgrade(headers: &str) -> bool {
    mobile_pairing::header_value(headers, "Upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

/// Reads `rel` (already checked by `screen::viewer_file`) from under `root`; a link out of the folder is refused.
fn read_viewer_file(root: &Path, rel: &str) -> Option<Vec<u8>> {
    let root = root.canonicalize().ok()?;
    let path: PathBuf = root.join(rel);
    let path = path.canonicalize().ok()?;
    if !path.starts_with(&root) || !path.is_file() {
        return None;
    }
    std::fs::read(path).ok()
}

// ---- the websocket relay -------------------------------------------------------------------------

/// The handshake headers that go to the guest. Everything else (cookie, bearer, local secret, `Origin`, proxy
/// headers) stays on this side.
const FORWARDED: [&str; 5] = ["Upgrade", "Connection", "Sec-WebSocket-Key", "Sec-WebSocket-Version", "Sec-WebSocket-Protocol"];

/// The request line of the guest handshake. A token (Panacea) goes in the query exactly as websockify's token plugin reads it; it
/// is only ever the run's 8-letter-or-digit password, and anything else is dropped (a wrong shape can only fail to connect).
fn request_line(token: Option<&str>) -> String {
    match token.filter(|t| (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric())) {
        Some(token) => format!("GET /{}?token={token} HTTP/1.1\r\n", screen::WEBSOCKET_FILE),
        None => format!("GET /{} HTTP/1.1\r\n", screen::WEBSOCKET_FILE),
    }
}

fn handshake(port: u16, token: Option<&str>, headers: &str) -> String {
    let mut out = format!("{}Host: 127.0.0.1:{port}\r\n", request_line(token));
    for name in FORWARDED {
        if let Some(value) = mobile_pairing::header_value(headers, name) {
            // A header value never holds a line break (the request was split on them), but make sure.
            if !value.contains(['\r', '\n']) {
                out.push_str(&format!("{name}: {value}\r\n"));
            }
        }
    }
    out.push_str("\r\n");
    out
}

/// Connects to the guest, forwards the handshake, then copies bytes both ways until either side closes or `check`
/// (asked every `every`) says the link is no longer good.
pub fn relay_websocket(
    client: &mut TcpStream,
    port: u16,
    token: Option<&str>,
    headers: &str,
    check: impl Fn() -> bool + Send + 'static,
    every: Duration,
) -> Result<(), String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut upstream = match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(_) => return respond_json(client, 502, &json!({ "code": "SCREEN_NOT_REACHABLE", "error": "The sandbox screen did not answer." })),
    };
    let _ = upstream.set_nodelay(true);
    let _ = client.set_nodelay(true);
    upstream.write_all(handshake(port, token, headers).as_bytes()).map_err(|e| format!("write handshake: {e}"))?;

    // The guest's answer head goes back as it is (101, the accepted key, the chosen protocol).
    let mut head = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = upstream.read(&mut chunk).map_err(|e| format!("read handshake: {e}"))?;
        if n == 0 {
            return respond_json(client, 502, &json!({ "code": "SCREEN_NOT_REACHABLE", "error": "The sandbox screen did not answer." }));
        }
        head.extend_from_slice(&chunk[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if head.len() > HEAD_LIMIT {
            return respond_json(client, 502, &json!({ "code": "SCREEN_NOT_REACHABLE", "error": "The sandbox screen did not answer." }));
        }
    }
    client.write_all(&head).map_err(|e| format!("write handshake answer: {e}"))?;
    if !head.starts_with(b"HTTP/1.1 101") {
        return Ok(());
    }
    // An open screen is idle for long stretches: the server's request timeouts must not end it (the watcher does).
    let _ = client.set_read_timeout(None);
    let _ = client.set_write_timeout(None);

    let mut client_reader = client.try_clone().map_err(|e| format!("clone client socket: {e}"))?;
    let mut upstream_writer = upstream.try_clone().map_err(|e| format!("clone guest socket: {e}"))?;
    let (client_kill, upstream_kill) = (client.try_clone().map_err(|e| e.to_string())?, upstream.try_clone().map_err(|e| e.to_string())?);
    let (done_tx, done_rx) = mpsc::channel::<()>();

    // The watcher: ends the relay when the link stops being good; ends itself when the relay ends.
    let (watch_client, watch_upstream) = (client_kill.try_clone().map_err(|e| e.to_string())?, upstream_kill.try_clone().map_err(|e| e.to_string())?);
    let watcher = std::thread::spawn(move || loop {
        match done_rx.recv_timeout(every) {
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !check() {
                    let _ = watch_client.shutdown(Shutdown::Both);
                    let _ = watch_upstream.shutdown(Shutdown::Both);
                    break;
                }
            }
            _ => break,
        }
    });

    let to_guest = std::thread::spawn(move || {
        let _ = std::io::copy(&mut client_reader, &mut upstream_writer);
        let _ = upstream_writer.shutdown(Shutdown::Both);
    });
    let _ = std::io::copy(&mut upstream, client);
    let _ = client_kill.shutdown(Shutdown::Both);
    let _ = upstream_kill.shutdown(Shutdown::Both);
    let _ = done_tx.send(());
    let _ = to_guest.join();
    let _ = watcher.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn the_request_line_carries_a_plain_token_and_nothing_else() {
        assert_eq!(request_line(None), "GET /websockify HTTP/1.1\r\n");
        assert_eq!(request_line(Some("Ab12Cd34")), "GET /websockify?token=Ab12Cd34 HTTP/1.1\r\n");
        // A value that is not a plain password can never put anything else in the request line.
        for bad in ["", "a b", "x\r\nHost: evil", "a&b=c", "tok/en", "ü"] {
            assert_eq!(request_line(Some(bad)), "GET /websockify HTTP/1.1\r\n", "{bad:?}");
        }
        assert!(handshake(6090, Some("Ab12Cd34"), "").starts_with("GET /websockify?token=Ab12Cd34 HTTP/1.1\r\nHost: 127.0.0.1:6090\r\n"));
    }

    /// A stand-in for the guest's websockify: lets one connection through only when its address names `expect` as the token.
    fn fake_websockify(expect: &'static str) -> (u16, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut chunk = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = conn.read(&mut chunk).unwrap();
                if n == 0 {
                    return;
                }
                head.extend_from_slice(&chunk[..n]);
            }
            let wanted = format!("GET /websockify?token={expect} HTTP/1.1\r\n");
            let answer = if head.starts_with(wanted.as_bytes()) { "HTTP/1.1 101 Switching Protocols\r\n\r\n" } else { "HTTP/1.1 403 Forbidden\r\n\r\n" };
            conn.write_all(answer.as_bytes()).unwrap();
        });
        (port, handle)
    }

    fn relay_answer(port: u16, token: Option<&str>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut client, _) = listener.accept().unwrap();
        relay_websocket(&mut client, port, token, "Upgrade: websocket\r\n", || true, Duration::from_secs(60)).unwrap();
        drop(client);
        let mut text = String::new();
        peer.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn the_right_token_gets_through_and_a_wrong_missing_or_swapped_one_is_refused() {
        for (given, expected_ok) in [(Some("CtlTok12"), true), (Some("ViewTok1"), false), (Some("wrong"), false), (None, false)] {
            let (port, guest) = fake_websockify("CtlTok12");
            let answer = relay_answer(port, given);
            guest.join().unwrap();
            assert_eq!(answer.starts_with("HTTP/1.1 101"), expected_ok, "{given:?}: {answer}");
            if !expected_ok {
                assert!(answer.starts_with("HTTP/1.1 403"), "{given:?}: {answer}");
            }
        }
    }
}

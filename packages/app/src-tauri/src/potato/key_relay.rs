//! The key relay: how a program inside the sandbox uses an AI provider without ever holding its key.
//!
//! The program gets a one-turn token and the relay's address (`agent_env`). It calls that address like it would call the provider.
//! `pm-sbx-key-relay` in the computer hands the request to this file over a pipe (`sandbox/relay_pipe.rs`); here the token is checked, the
//! key is read from the credential store and added, and the request goes to the provider the token is bound to. The answer is streamed
//! back. The key exists only in this process and the credential store.
//!
//! Rules that hold here, and that the tests prove:
//! - the token is 32 random bytes, bound to one bot, one agent and one provider (a request is refused when that agent no longer has that
//!   provider picked); it dies when the turn ends, after `TOKEN_LIFE_MS`, and when the pipe closes. A wrong token is a bare 401, and it is
//!   refused when the request line arrives, before any body is read. Wrong tokens never cost a live turn its token: brute force is
//!   hopeless (256 bits), and every caller in the computer shares one address, so there is no caller to shed;
//! - the program asks only for the provider's model routes (chat, responses, embeddings or messages, and models), with the method each
//!   takes; files, batches, fine-tunes and admin routes are refused;
//! - the program never picks a host, only a path (a plain path, no `..`, `//`, `\`, `@`, `%2e`, `%2f` or scheme). The base URL is checked again
//!   on every request, every address it resolves to must be public, and that checked address is the one connected to, so a second answer
//!   from the name server cannot point it inward. No redirect is followed. Only GET and POST;
//! - the program's own `Authorization`, `x-api-key`, `Host`, `Cookie`, `Proxy-*` and `Forwarded` headers are dropped, the provider's auth is
//!   added here, and `Set-Cookie` is dropped on the way back. An error body from the provider has the key taken out of it before it is cut,
//!   and so do the headers of every answer. The streamed body of a good answer is NOT scrubbed (across chunks it costs more); the route
//!   allow-list is what keeps a provider that echoes headers from being asked to do so on a route that returns them;
//! - this file logs nothing (a test reads the source), and the key type has no `Debug`, `Display`, `Clone` or `Serialize`.

use std::io::Read;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use parking_lot::Mutex;
use serde::Serialize;
use subtle::ConstantTimeEq;

use super::bot_settings;
use super::providers::{self, Kind, Provider};
use super::sandbox::browser;
use super::sandbox::relay_pipe::{Forward, Reply, Request};

/// Where the program in the sandbox finds the relay. Not 127.0.0.1: a listener there is forwarded to Windows' localhost.
pub const RELAY_IP: &str = "127.0.0.2";
pub const RELAY_PORT: u16 = 47811;
pub const TOKEN_LIFE_MS: i64 = (super::custom_agents::TURN_SECONDS as i64 + 30) * 1000;
const MAX_GRANTS: usize = 8;
const MAX_PATH: usize = 2048;
const MAX_ERROR_BODY: usize = 64 * 1024;
const READ_SIZE: usize = 16 * 1024;
const PROBE_SECONDS: u64 = 10;

/// A provider's key. It can be read in one place (`expose`) and is never printed, copied or saved.
pub struct RelayKey(String);

impl RelayKey {
    pub fn new(value: String) -> Option<RelayKey> {
        let value = value.trim().to_string();
        (!value.is_empty() && value.chars().count() <= 4096 && !value.chars().any(char::is_control)).then_some(RelayKey(value))
    }

    fn expose(&self) -> &str {
        &self.0
    }
}

/// The variables a program in the sandbox gets for its provider: the relay's address, the token where the key would be, the model.
pub fn agent_env(provider: &Provider, token: &str) -> Vec<(String, String)> {
    let url = format!("http://{RELAY_IP}:{RELAY_PORT}");
    let (prefix, _) = names(provider.kind);
    vec![
        (format!("{prefix}_BASE_URL"), url),
        (format!("{prefix}_API_KEY"), token.to_string()),
        (format!("{prefix}_MODEL"), provider.model.clone()),
    ]
}

fn names(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Openai => ("OPENAI", "/models"),
        Kind::Anthropic => ("ANTHROPIC", "/v1/models"),
    }
}

/// True for the six names `agent_env` makes (a definition may not set them; an old `[env] secret` of that name is not passed on).
pub fn is_relay_env_name(name: &str) -> bool {
    ["OPENAI", "ANTHROPIC"].iter().any(|p| ["_BASE_URL", "_API_KEY", "_MODEL"].iter().any(|s| name == format!("{p}{s}")))
}

struct Grant {
    token: String,
    bot: String,
    agent: String,
    provider: String,
    expires_ms: i64,
}

/// A refusal with the status the program sees and fixed words (never the provider's own text).
struct Fail {
    status: u16,
    message: &'static str,
}

fn fail(status: u16, message: &'static str) -> Fail {
    Fail { status, message }
}

fn error_body(message: &str) -> String {
    serde_json::json!({ "error": { "message": message, "type": "relay_error" } }).to_string()
}

/// What the Test button shows: never the provider's answer.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Probe {
    pub ok: bool,
    pub status: u16,
    pub message: String,
}

pub struct KeyRelay {
    root: PathBuf,
    keys: Box<dyn Fn(&str) -> Option<RelayKey> + Send + Sync>,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
    grants: Mutex<Vec<Grant>>,
    #[cfg(any(test, debug_assertions))]
    test_upstream: Option<String>,
}

/// Connects only to the addresses that were checked (all of them, so an unreachable first one does not fail the call).
struct Pinned(Vec<SocketAddr>);

impl ureq::Resolver for Pinned {
    fn resolve(&self, _netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        Ok(self.0.clone())
    }
}

/// `http://127.0.0.1:<digits>` and nothing else: no userinfo, path or other host.
#[cfg(any(test, debug_assertions))]
pub(super) fn is_local_base(v: &str) -> bool {
    v.strip_prefix("http://127.0.0.1:").is_some_and(|port| !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(debug_assertions)]
fn env_test_upstream() -> Option<String> {
    std::env::var("PM_KEYRELAY_TEST_UPSTREAM").ok().map(|v| v.trim().trim_end_matches('/').to_string()).filter(|v| is_local_base(v))
}

#[cfg(all(test, not(debug_assertions)))]
fn env_test_upstream() -> Option<String> {
    None
}

impl KeyRelay {
    pub fn new(root: PathBuf, keys: Box<dyn Fn(&str) -> Option<RelayKey> + Send + Sync>, now: Box<dyn Fn() -> i64 + Send + Sync>) -> KeyRelay {
        KeyRelay {
            root,
            keys,
            now,
            grants: Mutex::new(Vec::new()),
            #[cfg(any(test, debug_assertions))]
            test_upstream: env_test_upstream(),
        }
    }

    /// Tests only (the app reads `PM_KEYRELAY_TEST_UPSTREAM` in debug builds): every call goes to `base` (`http://127.0.0.1:<port>`) instead of the saved address, and skips the public-host check.
    #[cfg(test)]
    pub fn with_test_upstream(mut self, base: &str) -> KeyRelay {
        self.test_upstream = Some(base.trim_end_matches('/').to_string());
        self
    }

    // ---- tokens ------------------------------------------------------------------------------------------------

    /// A new token for one turn of one agent, bound to one provider.
    pub fn mint(&self, bot: &str, agent: &str, provider: &str) -> String {
        self.mint_for(bot, agent, provider, TOKEN_LIFE_MS)
    }

    /// Like `mint`, for a program that lives longer than one turn (an agent brain): it dies after `life_ms` at the latest.
    pub fn mint_for(&self, bot: &str, agent: &str, provider: &str, life_ms: i64) -> String {
        let now = (self.now)();
        let mut grants = self.grants.lock();
        grants.retain(|g| g.expires_ms > now);
        if grants.len() >= MAX_GRANTS {
            grants.remove(0);
        }
        let bytes: [u8; 32] = rand::random();
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        grants.push(Grant { token: token.clone(), bot: bot.to_string(), agent: agent.to_string(), provider: provider.to_string(), expires_ms: now + life_ms });
        token
    }

    pub fn revoke(&self, token: &str) {
        self.grants.lock().retain(|g| g.token != token);
    }

    pub fn revoke_all(&self) {
        self.grants.lock().clear();
    }

    #[cfg(test)]
    pub fn live_tokens(&self) -> usize {
        let now = (self.now)();
        self.grants.lock().iter().filter(|g| g.expires_ms > now).count()
    }

    /// The bot, agent and provider the token is bound to, or `None`. Every stored token is compared, in constant time.
    fn provider_of(&self, candidate: &str) -> Option<(String, String, String)> {
        let now = (self.now)();
        let mut grants = self.grants.lock();
        grants.retain(|g| g.expires_ms > now);
        let mut found = None;
        for g in grants.iter() {
            if bool::from(g.token.as_bytes().ct_eq(candidate.as_bytes())) {
                found = Some((g.bot.clone(), g.agent.clone(), g.provider.clone()));
            }
        }
        found
    }

    // ---- one request ------------------------------------------------------------------------------------------

    fn serve(&self, request: &Request, body: &[u8], reply: &mut dyn FnMut(Reply) -> bool) -> Result<(), Fail> {
        let (bot, agent, provider_id) = self.provider_of(&request.token).ok_or_else(|| fail(401, "Not allowed."))?;
        // The turn's agent must still have this provider picked (a pick changed, or an agent removed, mid-turn ends its calls).
        let picked = bot_settings::load(&self.root, &bot).ok().is_some_and(|s| s.custom_agents.iter().any(|a| a.id == agent && a.provider.as_deref() == Some(provider_id.as_str())));
        if !picked {
            return Err(fail(401, "Not allowed."));
        }
        if !path_ok(&request.path) {
            return Err(fail(400, "That path is not allowed."));
        }
        let provider = providers::get(&self.root, &provider_id).ok_or_else(|| fail(502, "That provider was removed."))?;
        match route_method(provider.kind, &request.path) {
            None => return Err(fail(400, "That path is not allowed.")),
            Some(method) if method != request.method => return Err(fail(405, "That method is not allowed there.")),
            Some(_) => {}
        }
        let key = (self.keys)(&provider.id).ok_or_else(|| fail(502, "No key is set for that provider."))?;
        let response = self.call(&provider, &key, &request.method, &request.path, &request.headers, body, None)?;
        let status = response.status();
        let hide = |s: &str| s.replace(key.expose(), "[hidden]");
        let mut headers: Vec<(String, String)> = Vec::new();
        for name in response.headers_names() {
            if DROP_RESPONSE.contains(&name.as_str()) {
                continue;
            }
            for value in response.all(&name) {
                headers.push((name.clone(), hide(value)));
            }
        }
        if (300..400).contains(&status) {
            return Err(fail(502, "The provider tried to send the request somewhere else, which is not followed."));
        }
        if (200..300).contains(&status) {
            if !reply(Reply::Head { status, headers }) {
                return Ok(());
            }
            let mut reader = response.into_reader();
            let mut buf = vec![0u8; READ_SIZE];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        // Stop (the turn's token is revoked) ends a stream; so does the program hanging up (`reply` is false).
                        if self.provider_of(&request.token).is_none() || !reply(Reply::Chunk(buf[..n].to_vec())) {
                            return Ok(());
                        }
                    }
                    Err(_) => return Err(fail(502, "The provider's answer was cut off.")),
                }
            }
            reply(Reply::End);
            return Ok(());
        }
        // An error answer is read whole, the key is taken out of it, and only then is it cut, so a key across the cut is not half sent.
        // The read is longer than the cut by a key, so a key that starts before the cut ends inside what was read.
        let secret = key.expose();
        let mut raw = Vec::new();
        let _ = response.into_reader().take((MAX_ERROR_BODY + secret.len()) as u64).read_to_end(&mut raw);
        let mut text = hide(&String::from_utf8_lossy(&raw));
        // What is left at the very end can be the first part of a key that the read stopped in the middle of.
        if let Some(n) = (1..secret.len()).rev().find(|n| secret.is_char_boundary(*n) && text.ends_with(&secret[..*n])) {
            text.truncate(text.len() - n);
        }
        let mut cut = text.len().min(MAX_ERROR_BODY);
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        if reply(Reply::Head { status, headers }) && reply(Reply::Chunk(text.into_bytes())) {
            reply(Reply::End);
        }
        Ok(())
    }

    /// One call to the provider. Any status comes back as a response; only "could not connect" is a refusal.
    #[allow(clippy::too_many_arguments)]
    fn call(&self, provider: &Provider, key: &RelayKey, method: &str, path: &str, client: &[(String, String)], body: &[u8], total: Option<Duration>) -> Result<ureq::Response, Fail> {
        let (url, agent) = self.target(provider, path)?;
        let mut request = agent.request(method, &url);
        for (name, value) in outgoing_headers(client, provider.kind, key) {
            request = request.set(&name, &value);
        }
        if let Some(total) = total {
            request = request.timeout(total);
        }
        let sent = if method == "GET" { request.call() } else { request.send_bytes(body) };
        match sent {
            Ok(response) | Err(ureq::Error::Status(_, response)) => Ok(response),
            Err(ureq::Error::Transport(_)) => Err(fail(502, "The provider could not be reached.")),
        }
    }

    /// The address to call and an agent that connects to the checked address only and follows no redirect.
    fn target(&self, provider: &Provider, path: &str) -> Result<(String, ureq::Agent), Fail> {
        let builder = || ureq::AgentBuilder::new().redirects(0).timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(300));
        #[cfg(any(test, debug_assertions))]
        if let Some(base) = &self.test_upstream {
            return Ok((format!("{base}{path}"), builder().build()));
        }
        providers::check_base_url(&provider.base_url).map_err(|_| fail(502, "That provider's address is not allowed."))?;
        let rest = provider.base_url.strip_prefix("https://").unwrap_or("");
        let authority = rest.split('/').next().unwrap_or("");
        let (host, port) = match authority.strip_prefix('[').and_then(|r| r.split_once(']')) {
            Some((host, after)) => (host.to_string(), after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(443u16)),
            None => match authority.split_once(':') {
                Some((host, port)) => (host.to_string(), port.parse().unwrap_or(443u16)),
                None => (authority.to_string(), 443u16),
            },
        };
        let addrs: Vec<SocketAddr> = (host.as_str(), port).to_socket_addrs().map_err(|_| fail(502, "The provider's address could not be found."))?.collect();
        if addrs.is_empty() || !addrs.iter().all(|a| browser::ip_is_public(a.ip())) {
            return Err(fail(502, "That provider's address is not allowed."));
        }
        let agent = builder().resolver(Pinned(addrs)).build();
        Ok((format!("{}{path}", provider.base_url), agent))
    }

    /// The Test button: one cheap GET with the saved key. The answer is a few fixed words, never the provider's text.
    pub fn probe(&self, provider_id: &str) -> Probe {
        let word = |ok: bool, status: u16, message: &str| Probe { ok, status, message: message.to_string() };
        let Some(provider) = providers::get(&self.root, provider_id) else { return word(false, 0, "That provider is not in the list.") };
        let Some(key) = (self.keys)(&provider.id) else { return word(false, 0, "No key is set yet.") };
        let path = names(provider.kind).1;
        match self.call(&provider, &key, "GET", path, &[], &[], Some(Duration::from_secs(PROBE_SECONDS))) {
            Ok(response) => match response.status() {
                200..=299 => word(true, response.status(), "Works"),
                401 | 403 => word(false, response.status(), "Key refused"),
                404 => word(false, 404, "Reachable, key not checked"),
                status => word(false, status, "Could not reach it"),
            },
            Err(_) => word(false, 0, "Could not reach it"),
        }
    }
}

impl Forward for KeyRelay {
    fn forward(&self, request: Request, body: Vec<u8>, reply: &mut dyn FnMut(Reply) -> bool) {
        if let Err(f) = self.serve(&request, &body, reply) {
            reply(Reply::Err { status: f.status, body: error_body(f.message) });
        }
    }

    fn allowed(&self, token: &str) -> bool {
        self.provider_of(token).is_some()
    }

    fn closed(&self) {
        self.revoke_all();
    }
}

// ---- the rules for what the program may ask ----------------------------------------------------------------------------

/// A plain path of the provider: it starts with one `/`, climbs nowhere, names no host and holds no encoded dot or slash.
fn path_ok(path: &str) -> bool {
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    let lower = route.to_ascii_lowercase();
    path.len() <= MAX_PATH
        && route.starts_with('/')
        && !route.contains("..")
        && !route.contains("//")
        && !route.contains('\\')
        && !route.contains('@')
        && !route.contains("://")
        && !lower.contains("%2e")
        && !lower.contains("%2f")
        && !lower.contains("%5c")
        && !path.contains('#')
        && !path.chars().any(|c| c.is_control() || c.is_whitespace() || !c.is_ascii())
        && !query.contains('\\')
}

/// The one method a route of the provider takes, or `None` when the route is not one the program may use. A leading `/v1` is
/// allowed whether the saved address holds it or not.
fn route_method(kind: Kind, path: &str) -> Option<&'static str> {
    let route = path.split_once('?').map_or(path, |(r, _)| r);
    let route = route.strip_prefix("/v1").filter(|r| r.starts_with('/')).unwrap_or(route);
    match (kind, route) {
        (_, "/models") => Some("GET"),
        (Kind::Openai, "/chat/completions" | "/responses" | "/embeddings") => Some("POST"),
        (Kind::Anthropic, "/messages" | "/messages/count_tokens") => Some("POST"),
        _ => None,
    }
}

/// Request headers the program may never choose (lower case); `proxy-*` and `x-forwarded-*` are dropped by prefix.
const DROP_REQUEST: &[&str] = &[
    "authorization", "x-api-key", "host", "cookie", "content-length", "transfer-encoding", "connection", "keep-alive", "te", "trailer", "upgrade",
    "accept-encoding", "expect", "forwarded", "via", "x-real-ip", "origin", "referer", "x-http-method-override", "x-http-method", "x-method-override",
];
const DROP_RESPONSE: &[&str] = &["content-length", "transfer-encoding", "connection", "keep-alive", "set-cookie", "set-cookie2"];

fn header_ok(name: &str, value: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        && value.len() <= 8192
        && !value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f)
}

/// What goes to the provider: the program's headers minus the dropped ones, plus the provider's own auth.
fn outgoing_headers(client: &[(String, String)], kind: Kind, key: &RelayKey) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in client {
        let lower = name.to_ascii_lowercase();
        if DROP_REQUEST.contains(&lower.as_str()) || lower.starts_with("proxy-") || lower.starts_with("x-forwarded-") || !header_ok(name, value) {
            continue;
        }
        out.push((name.clone(), value.clone()));
    }
    let bearer = format!("Bearer {}", key.expose());
    match kind {
        Kind::Openai => out.push(("Authorization".into(), bearer)),
        Kind::Anthropic => {
            // Only `x-api-key`: one copy of the key, and the provider's own header.
            out.push(("x-api-key".into(), key.expose().to_string()));
            if !out.iter().any(|(n, _)| n.eq_ignore_ascii_case("anthropic-version")) {
                out.push(("anthropic-version".into(), "2023-06-01".into()));
            }
        }
    }
    out
}

// ---- the one relay of this app ----------------------------------------------------------------------------------------

static GLOBAL: OnceLock<Arc<KeyRelay>> = OnceLock::new();

/// The relay the app uses: providers from the app's folder, keys from the credential store.
pub fn global() -> Arc<KeyRelay> {
    GLOBAL
        .get_or_init(|| {
            let keys = Box::new(|id: &str| crate::secrets::read_secret(&providers::key_name(id)).and_then(RelayKey::new));
            let now = Box::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0));
            Arc::new(KeyRelay::new(super::live::root(), keys, now))
        })
        .clone()
}

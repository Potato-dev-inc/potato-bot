//! Sign in with Discord, the PC's side of setup. One click puts the bundled Worker (`packages/potato-book/worker.js`) into
//! the person's own Cloudflare account through the Cloudflare API (pasted API token: accounts, script upload, workers.dev
//! subdomain, health poll), puts its four Worker secrets, registers each new tunnel address, and starts an owner claim.
//!
//! * The Cloudflare token (pasted, or from `cloudflare_connect`) is held for the length of one call, never stored, never logged, never in an error.
//! * The Discord client secret goes to the Worker as a Worker secret and is kept nowhere here, not even in memory after the call.
//! * The link secret (what the PC shows the Worker to register an address) and the ticket key (what signs the sign-in
//!   tickets) live in the OS credential store like every other secret of the app. The Worker keeps only a hash of the first and
//!   the key itself, so it can check a ticket's signature and its login cookie.
//! * A Worker secret keeps the FIRST value it was given on a plain re-put, so a change is delete + put, and the Worker's `/_pm/health`
//!   fingerprints (a salted hash, never the value) prove the new value took. A wrong fingerprint is an error, not a quiet success.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const SCRIPT: &str = "potato-book";
const WORKER_JS: &str = include_str!("../../../../../potato-book/worker.js");
const API: &str = "https://api.cloudflare.com/client/v4";
const MAX_ANSWER_BYTES: u64 = 1024 * 1024;
const HEALTH_DEADLINE: Duration = Duration::from_secs(30);
/// How long a changed secret may take to show in the Worker's fingerprints.
const VERIFY_DEADLINE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 });
const LINK_SECRET: &str = "discord_link_secret";
const TICKET_KEY: &str = "discord_ticket_key";

pub const BAD_TOKEN: &str = "Cloudflare didn't accept that token. Copy it again and paste all of it.";
pub const NO_PERMISSION: &str = "That token can't edit Workers. Make one with the \"Edit Cloudflare Workers\" template.";
pub const RATE_LIMITED: &str = "Cloudflare asks to slow down. Try again in a minute.";
pub const CLOUDFLARE_DOWN: &str = "Cloudflare had a problem. Try again in a minute.";
pub const OFFLINE: &str = "Couldn't reach Cloudflare. Check your internet connection.";
pub const NOT_ANSWERING: &str = "The Worker is deployed but isn't answering yet. New workers.dev addresses can take a few minutes; press Set up again in a bit.";
pub const NO_STORE: &str = "This computer's password store isn't available, so the sign-in secrets can't be kept safely.";

// ---------------------------------------------------------------------------------------------- saved settings

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Saved {
    /// `https://potato-book.<name>.workers.dev`
    pub worker_url: Option<String>,
    /// Public by nature (it is in every Discord login link); the secret is never saved here.
    pub client_id: Option<String>,
    /// The Cloudflare account the Worker lives in (a name, not a secret).
    pub account_name: Option<String>,
}

pub fn path(data: &Path) -> PathBuf {
    data.join("phone").join("discord.json")
}

pub fn load(data: &Path) -> Saved {
    std::fs::read_to_string(path(data)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save(data: &Path, saved: &Saved) -> Result<(), String> {
    crate::secure_file::write_private(&path(data), &serde_json::to_string_pretty(saved).map_err(|e| e.to_string())?)
}

// ---------------------------------------------------------------------------------------------- secrets and fingerprints

pub fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What the Worker's `/_pm/health` shows for a value: 12 hex of a salted hash. Same as `fingerprint` in worker.js.
pub fn fingerprint(label: &str, value: &str) -> String {
    sha256_hex(&format!("pm-fp1|{label}|{value}"))[..12].to_string()
}

fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0_u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn stored_or_new(name: &str) -> Result<String, String> {
    let backend = crate::secrets::backend();
    if let Some(v) = crate::secrets::read_secret(name) {
        return Ok(v);
    }
    let fresh = random_hex(32);
    backend.set(name, &fresh).map_err(|_| NO_STORE.to_string())?;
    // Read it back: a store that accepts and forgets would leave a Worker nobody can reach. (If another call won the race, use its value.)
    crate::secrets::read_secret(name).ok_or_else(|| NO_STORE.to_string())
}

/// The ticket key the phone server checks tickets with (`None` until setup has made one).
pub fn ticket_key() -> Option<String> {
    crate::secrets::read_secret(TICKET_KEY)
}

fn link_secret() -> Option<String> {
    crate::secrets::read_secret(LINK_SECRET)
}

// ---------------------------------------------------------------------------------------------- Cloudflare calls

/// The pasted API token. Wiped on drop, never printed.
pub struct Token(String);

impl Token {
    pub fn new(text: &str) -> Token {
        Token(text.trim().to_string())
    }
    pub fn bearer(&self) -> &str {
        &self.0
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

/// Where the calls go. Only tests change it.
#[derive(Clone)]
pub struct Endpoints {
    pub api: String,
    /// Test only: the Worker's address instead of `https://potato-book.<sub>.workers.dev`.
    pub worker_override: Option<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints { api: API.to_string(), worker_override: None }
    }
}

fn cf_errors(body: &[u8]) -> Vec<(i64, String)> {
    let parsed: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    parsed["errors"]
        .as_array()
        .map(|l| l.iter().map(|e| (e["code"].as_i64().unwrap_or(0), e["message"].as_str().unwrap_or("").to_string())).collect())
        .unwrap_or_default()
}

/// A failed Cloudflare answer in plain words. `first`: the very first call, where any refusal means the token.
pub fn explain(first: bool, status: u16, body: &[u8]) -> String {
    let errors = cf_errors(body);
    let has = |codes: &[i64]| errors.iter().any(|(c, _)| codes.contains(c));
    if status == 429 {
        return RATE_LIMITED.into();
    }
    if status >= 500 {
        return CLOUDFLARE_DOWN.into();
    }
    if status == 401 || has(&[9106, 9109, 6003, 6111, 1000]) || (first && matches!(status, 400 | 403)) {
        return BAD_TOKEN.into();
    }
    if status == 403 || has(&[10000]) {
        return NO_PERMISSION.into();
    }
    match errors.iter().find(|(_, m)| !m.is_empty()) {
        Some((_, m)) => format!("Cloudflare refused it: {}", m.chars().take(160).collect::<String>()),
        None => format!("Cloudflare refused it (error {status})."),
    }
}

struct Api<'a> {
    token: &'a Token,
    base: &'a str,
    agent: ureq::Agent,
}

impl Api<'_> {
    fn send(&self, first: bool, method: &str, path: &str, body: Option<(&str, &[u8])>, missing_ok: bool) -> Result<Option<Value>, String> {
        let req = self.agent.request(method, &format!("{}{path}", self.base)).set("authorization", &format!("Bearer {}", self.token.bearer()));
        let sent = match body {
            Some((ct, bytes)) => req.set("content-type", ct).send_bytes(bytes),
            None => req.call(),
        };
        let read = |resp: ureq::Response| {
            let mut bytes = Vec::new();
            let _ = resp.into_reader().take(MAX_ANSWER_BYTES).read_to_end(&mut bytes);
            bytes
        };
        match sent {
            Ok(resp) => Ok(Some(serde_json::from_slice::<Value>(&read(resp)).map_err(|_| CLOUDFLARE_DOWN.to_string())?["result"].clone())),
            Err(ureq::Error::Status(code, resp)) => {
                let bytes = read(resp);
                if missing_ok && code == 404 {
                    return Ok(None);
                }
                Err(explain(first, code, &bytes))
            }
            // The transport text can name the URL; it is never shown.
            Err(ureq::Error::Transport(_)) => Err(OFFLINE.into()),
        }
    }
    fn call(&self, first: bool, method: &str, path: &str, body: Option<(&str, &[u8])>) -> Result<Value, String> {
        Ok(self.send(first, method, path, body, false)?.unwrap_or(Value::Null))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    PickAccount { accounts: Vec<Account> },
    Done { url: String },
}

/// `https://potato-book.<subdomain>.workers.dev`, or None when the subdomain isn't a plain DNS label.
pub fn worker_url(subdomain: &str) -> Option<String> {
    let sub = subdomain.trim().trim_end_matches(".workers.dev").to_ascii_lowercase();
    let ok = !sub.is_empty() && sub.len() <= 63 && sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !sub.starts_with('-') && !sub.ends_with('-');
    ok.then(|| format!("https://{SCRIPT}.{sub}.workers.dev"))
}

/// The `metadata` part of the upload. `keep_bindings` keeps the Worker secrets across a re-upload.
pub fn metadata(migrations: Option<Value>) -> Value {
    let mut meta = json!({
        "main_module": "worker.js",
        "compatibility_date": "2025-09-01",
        "bindings": [{ "type": "durable_object_namespace", "name": "BOOK", "class_name": "Book" }],
        "keep_bindings": ["secret_text"],
    });
    if let Some(m) = migrations {
        meta["migrations"] = m;
    }
    meta
}

/// Only one migration tag exists ("v1"); a Worker that has another tag is not ours.
pub fn migrations_for(deployed: Option<&str>) -> Result<Option<Value>, String> {
    match deployed {
        None => Ok(Some(json!({ "new_tag": "v1", "steps": [{ "new_sqlite_classes": ["Book"] }] }))),
        Some("v1") => Ok(None),
        Some(_) => Err(format!("Your Cloudflare account already has a Worker named {SCRIPT} that this app didn't make. Rename or delete it in the Cloudflare dashboard, then try again.")),
    }
}

pub fn multipart(boundary: &str, metadata: &Value, js: &str) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"metadata\"\r\nContent-Type: application/json\r\n\r\n{metadata}\r\n").as_bytes());
    b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"worker.js\"; filename=\"worker.js\"\r\nContent-Type: application/javascript+module\r\n\r\n").as_bytes());
    b.extend_from_slice(js.as_bytes());
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    b
}

/// One Worker secret to have: its name, what to fingerprint under, and the value.
pub struct Want {
    pub name: &'static str,
    pub label: &'static str,
    pub value: String,
}

/// Which wanted secrets need writing, given the fingerprints the Worker shows: those that differ. `delete_first`: the Worker has
/// some other value (it would keep the first one on a plain put).
pub fn plan<'a>(wants: &'a [Want], shown: &Value) -> Vec<(&'a Want, bool)> {
    wants
        .iter()
        .filter_map(|w| {
            let have = shown["config"][w.label].as_str();
            (have != Some(fingerprint(w.label, &w.value).as_str())).then_some((w, have.is_some()))
        })
        .collect()
}

fn health_agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).redirects(0).build()
}

fn read_health(url: &str) -> Option<Value> {
    let v: Value = health_agent().get(&format!("{}/_pm/health", url.trim_end_matches('/'))).call().ok()?.into_json().ok()?;
    (v["protocol"] == "pm-book/1").then_some(v)
}

/// What the person typed. The client secret is borrowed for this one call.
pub struct SetupInput<'a> {
    pub token: &'a str,
    pub account: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

/// Deploy (or update) the Worker and make its secrets what they should be. Safe to run again.
pub fn setup(data: &Path, input: SetupInput, ep: &Endpoints, mut progress: impl FnMut(&str)) -> Result<Outcome, String> {
    let token = Token::new(input.token);
    if token.bearer().is_empty() {
        return Err("Paste a Cloudflare token first.".into());
    }
    let client_id = input.client_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if let Some(id) = client_id {
        if id.len() > 25 || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("The Client ID is a number from the Discord Developer Portal (General Information). Copy it again.".into());
        }
    }
    let client_secret = input.client_secret.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if client_secret.is_some_and(|s| s.len() > 200 || s.chars().any(char::is_whitespace)) {
        return Err("That Client Secret doesn't look right. Copy it again from Discord Developer Portal > OAuth2.".into());
    }
    // The secrets the PC holds must exist before anything is sent, so a store that fails stops us early.
    let link = stored_or_new(LINK_SECRET)?;
    let ticket = stored_or_new(TICKET_KEY)?;

    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(60)).redirects(0).user_agent("potato-bot").build();
    let api = Api { token: &token, base: &ep.api, agent };
    progress("token");
    let accounts: Vec<Account> = serde_json::from_value(api.call(true, "GET", "/accounts?per_page=50", None)?).map_err(|_| CLOUDFLARE_DOWN.to_string())?;
    let account = match (input.account, accounts.len()) {
        (_, 0) => return Err("That token can't see any Cloudflare account. Make one with the \"Edit Cloudflare Workers\" template.".into()),
        (Some(id), _) => accounts.iter().find(|a| a.id == id).cloned().ok_or("That token can't see the account you picked.")?,
        (None, 1) => accounts[0].clone(),
        (None, _) => return Ok(Outcome::PickAccount { accounts }),
    };
    let base = format!("/accounts/{}/workers", account.id);

    progress("upload");
    let existing = api.send(false, "GET", &format!("{base}/services/{SCRIPT}"), None, true)?;
    let tag = existing.as_ref().and_then(|v| v["default_environment"]["script"]["migration_tag"].as_str()).filter(|t| !t.is_empty());
    let meta = metadata(migrations_for(tag)?);
    let boundary = (0u32..).map(|n| format!("pm-book-{n}")).find(|b| !WORKER_JS.contains(b.as_str())).unwrap_or_default();
    let body = multipart(&boundary, &meta, WORKER_JS);
    api.call(false, "PUT", &format!("{base}/scripts/{SCRIPT}"), Some((&format!("multipart/form-data; boundary={boundary}"), &body)))?;

    progress("address");
    let sub = api.send(false, "GET", &format!("{base}/subdomain"), None, true)?;
    let sub = sub.as_ref().and_then(|v| v["subdomain"].as_str()).unwrap_or("");
    if sub.is_empty() {
        return Err(format!("Your Cloudflare account has no workers.dev address yet. Open dash.cloudflare.com/{}/workers/onboarding once to pick one, then press Set up again.", account.id));
    }
    let url = ep.worker_override.clone().or_else(|| worker_url(sub)).ok_or(CLOUDFLARE_DOWN)?;
    api.call(false, "POST", &format!("{base}/scripts/{SCRIPT}/subdomain"), Some(("application/json", br#"{"enabled":true}"#)))?;

    progress("health");
    let started = Instant::now();
    let mut wait = 1;
    let mut shown = loop {
        if let Some(h) = read_health(&url) {
            break h;
        }
        if started.elapsed() >= HEALTH_DEADLINE {
            return Err(NOT_ANSWERING.into());
        }
        std::thread::sleep(Duration::from_secs(wait));
        wait = (wait + 1).min(5);
    };

    progress("secrets");
    let mut wants = vec![
        Want { name: "LINK_SECRET_SHA256", label: "link_secret", value: sha256_hex(&link) },
        Want { name: "TICKET_KEY", label: "ticket_key", value: ticket },
    ];
    if let Some(id) = client_id {
        wants.push(Want { name: "DISCORD_CLIENT_ID", label: "client_id", value: id.to_string() });
    }
    if let Some(s) = client_secret {
        wants.push(Want { name: "DISCORD_CLIENT_SECRET", label: "client_secret", value: s.to_string() });
    }
    let todo = plan(&wants, &shown);
    for (want, delete_first) in &todo {
        let secrets = format!("{base}/scripts/{SCRIPT}/secrets");
        if *delete_first {
            api.send(false, "DELETE", &format!("{secrets}/{}", want.name), None, true)?;
        }
        let body = json!({ "name": want.name, "text": want.value, "type": "secret_text" }).to_string();
        api.call(false, "PUT", &secrets, Some(("application/json", body.as_bytes())))?;
    }
    if !todo.is_empty() {
        // The new values reach the Worker within seconds; check each, never take the call's word for it.
        let started = Instant::now();
        loop {
            shown = read_health(&url).unwrap_or(Value::Null);
            if plan(&wants, &shown).is_empty() {
                break;
            }
            if started.elapsed() >= VERIFY_DEADLINE {
                let names: Vec<&str> = plan(&wants, &shown).iter().map(|(w, _)| w.label).collect();
                return Err(format!("The Worker still shows an old value for: {}. Press Set up again.", names.join(", ")));
            }
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 300 } else { 2000 }));
        }
    }
    let mut saved = load(data);
    saved.worker_url = Some(url.clone());
    saved.account_name = Some(account.name.clone());
    if let Some(id) = client_id {
        saved.client_id = Some(id.to_string());
    }
    save(data, &saved)?;
    progress("done");
    Ok(Outcome::Done { url })
}

// ---------------------------------------------------------------------------------------------- registering the tunnel address

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    Waiting,
    Registering,
    Linked,
    Failed(String),
}

static LINK: Mutex<LinkState> = Mutex::new(LinkState::Waiting);
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn link_state() -> LinkState {
    LINK.lock().map(|g| g.clone()).unwrap_or(LinkState::Waiting)
}

fn set_link(state: LinkState) {
    if let Ok(mut g) = LINK.lock() {
        *g = state;
    }
}

/// What a register call meant. `Err(true)`: trying again cannot help.
pub fn interpret_register(status: Option<u16>) -> Result<(), (String, bool)> {
    match status {
        Some(200) => Ok(()),
        Some(401 | 403) => Err(("The Worker has another link secret. Press Set up again.".into(), true)),
        Some(400) => Err(("The Worker refused this tunnel address.".into(), true)),
        Some(404) => Err(("This address is not a Potato Bot Worker. Press Set up again.".into(), true)),
        Some(code) => Err((format!("The Worker answered HTTP {code}."), false)),
        None => Err(("Could not reach the Worker.".into(), false)),
    }
}

fn post_link(worker: &str, secret: &str, name: &str, body: &Value) -> Option<u16> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).redirects(0).build();
    match agent
        .post(&format!("{}/_pm/link/{name}", worker.trim_end_matches('/')))
        .set("Authorization", &format!("Bearer {secret}"))
        .set("Accept-Encoding", "identity")
        .send_string(&body.to_string())
    {
        Ok(r) => Some(r.status()),
        Err(ureq::Error::Status(code, _)) => Some(code),
        Err(_) => None,
    }
}

pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs((2u64 << attempt.min(6)).min(60))
}

/// Tell the Worker the tunnel's new address, in the background with growing waits. A newer address cancels an older try.
/// Nothing happens when sign-in is not set up. The secret and the address are never logged.
pub fn register_in_background(data: PathBuf, origin: String) {
    let Some(worker) = load(&data).worker_url else { return };
    if !origin.starts_with("https://") || !origin.ends_with(".trycloudflare.com") {
        return;
    }
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    set_link(LinkState::Registering);
    let _ = std::thread::Builder::new().name("discord-link".into()).spawn(move || {
        for attempt in 0.. {
            if GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            let Some(secret) = link_secret() else { return set_link(LinkState::Failed("Set up Sign in with Discord again.".into())) };
            match interpret_register(post_link(&worker, &secret, "register", &json!({ "origin": origin }))) {
                Ok(()) => return set_link(LinkState::Linked),
                Err((why, true)) => return set_link(LinkState::Failed(why)),
                Err((why, false)) => set_link(LinkState::Failed(why)),
            }
            std::thread::sleep(backoff(attempt));
        }
    });
}

// ---------------------------------------------------------------------------------------------- owner claim and status

/// Make a one-time claim code, hand its hash to the Worker, and return the address that signs in with it. The caller opens it
/// in the system browser.
pub fn start_claim(data: &Path) -> Result<String, String> {
    let worker = load(data).worker_url.ok_or("Set up Sign in with Discord first.")?;
    let secret = link_secret().ok_or("Set up Sign in with Discord first.")?;
    use rand::RngCore;
    const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut raw = [0_u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut raw);
    let code: String = raw.iter().map(|b| CHARSET[(*b as usize) % CHARSET.len()] as char).collect();
    match post_link(&worker, &secret, "claim-code", &json!({ "code_hash": sha256_hex(&code) })) {
        Some(200) => Ok(format!("{}/_pm/discord/start?claim={code}", worker.trim_end_matches('/'))),
        Some(409) => Err("This Worker already has an owner. Press Change owner first.".into()),
        Some(401 | 403) => Err("The Worker has another link secret. Press Set up again.".into()),
        _ => Err("Couldn't reach the Worker. Try again in a moment.".into()),
    }
}

pub fn owner_reset(data: &Path) -> Result<(), String> {
    let worker = load(data).worker_url.ok_or("Set up Sign in with Discord first.")?;
    let secret = link_secret().ok_or("Set up Sign in with Discord first.")?;
    match post_link(&worker, &secret, "owner-reset", &json!({})) {
        Some(200) => Ok(()),
        Some(401 | 403) => Err("The Worker has another link secret. Press Set up again.".into()),
        _ => Err("Couldn't reach the Worker. Try again in a moment.".into()),
    }
}

#[derive(Debug, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub worker_url: Option<String>,
    pub redirect_url: Option<String>,
    pub client_id: Option<String>,
    pub worker_up: bool,
    /// The Worker holds its Discord id and secret.
    pub discord_saved: bool,
    /// The Worker's link secret and ticket key are the ones this PC holds.
    pub keys_match: bool,
    /// `waiting`, `registering`, `linked` or `failed`.
    pub link: String,
    pub link_problem: Option<String>,
    pub owner_claimed: bool,
    pub claim_open: bool,
    pub account_name: Option<String>,
    /// While "Connect Cloudflare" runs: `tools`, `browser` or `setup`.
    pub connect_stage: Option<String>,
}

pub fn status(data: &Path, tunnel_url: Option<&str>) -> Status {
    let saved = load(data);
    let mut s = Status { client_id: saved.client_id.clone(), account_name: saved.account_name.clone(), connect_stage: super::cloudflare_connect::stage().map(String::from), ..Status::default() };
    let Some(worker) = saved.worker_url else { return s };
    s.redirect_url = Some(format!("{}/_pm/discord/callback", worker.trim_end_matches('/')));
    if let Some(h) = read_health(&worker) {
        s.worker_up = true;
        s.discord_saved = h["config"]["client_id"].is_string() && h["config"]["client_secret"].is_string();
        let same = |label: &str, value: Option<String>| value.is_some_and(|v| h["config"][label].as_str() == Some(fingerprint(label, &v).as_str()));
        s.keys_match = same("link_secret", link_secret().map(|v| sha256_hex(&v))) && same("ticket_key", ticket_key());
        s.owner_claimed = h["owner"] == true;
        s.claim_open = h["claim_open"] == true;
    }
    s.worker_url = Some(worker);
    match link_state() {
        LinkState::Waiting => {
            s.link = "waiting".into();
            if let Some(url) = tunnel_url {
                register_in_background(data.to_path_buf(), url.to_string());
            }
        }
        LinkState::Registering => s.link = "registering".into(),
        LinkState::Linked => s.link = "linked".into(),
        LinkState::Failed(why) => {
            s.link = "failed".into();
            s.link_problem = Some(why);
        }
    }
    s
}

#[cfg(test)]
#[path = "discord_setup_tests.rs"]
mod tests;

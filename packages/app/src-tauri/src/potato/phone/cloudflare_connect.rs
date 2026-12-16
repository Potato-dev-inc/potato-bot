//! "Connect Cloudflare": get a Cloudflare sign-in token with no copy-paste, by running Cloudflare's own CLI (wrangler).
//!
//! * First use fetches wrangler into `<data>/phone/cloudflare-tools` with the app's own Node and npm (`npm ci` from a lock file
//!   that pins every package by hash; scripts off). The npm that ships with a Node install is used when there is one, else a
//!   pinned npm tarball (checked against its sha512 here) is unpacked once. Nothing is fetched at app build time.
//! * `wrangler auth create potato-bot` (a login in its own profile, so the person's own `wrangler login` is left alone) opens the
//!   normal system browser; the person presses Allow. Wrangler listens on localhost:8976 for the answer for the length of the
//!   login (not our app), then keeps that OAuth login in its own config folder (`.wrangler/config/potato-bot.toml`), where it stays.
//! * `wrangler auth token --json` hands us the access token (it refreshes it by itself). It goes straight into `discord_setup::setup`
//!   and is wiped after; it is never logged, never written by us, and never sent to the page.
//! * We do not make our own OAuth client. Only our own child process is ever stopped.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha512};

use super::discord_setup::{self as setup, Endpoints, Outcome, SetupInput, Token};

pub const WRANGLER_VERSION: &str = "4.172.1";
const NPM_URL: &str = "https://registry.npmjs.org/npm/-/npm-11.21.3.tgz";
const NPM_INTEGRITY: &str = "sha512-5Cf+jE+XctbhH/zjOOqXC+ity7eec/Tkk4Ql38tf6w+1htp2wYPHmE4c1R1Es3DY227Ac14+SLrlYJwkBicbTg==";
const LOCK: &str = include_str!("cloudflare_tools.lock.json");
/// Least needed: list accounts, and change Workers (script, workers.dev address, secrets).
const SCOPES: [&str; 2] = ["account:read", "workers_scripts:write"];
/// Our own wrangler login profile, so a developer's own `wrangler login` is neither replaced nor used.
const PROFILE: &str = "potato-bot";
/// Written after a whole `npm ci` finished; a stopped install can leave wrangler's own files without the rest.
const READY_MARK: &str = ".potato-ready";
const LOGIN_LIMIT: Duration = Duration::from_secs(5 * 60);
const INSTALL_LIMIT: Duration = Duration::from_secs(10 * 60);
const TOKEN_LIMIT: Duration = Duration::from_secs(60);
const MAX_NPM_BYTES: u64 = 40 * 1024 * 1024;

pub const NO_NODE: &str = "Potato Bot needs Node 22 or newer for this, and could not find it.";
pub const TOOLS_FAILED: &str = "Could not get the Cloudflare tools. Check your internet connection and try again.";
pub const CANCELLED: &str = "Cancelled.";
pub const LOGIN_TIMED_OUT: &str = "Cloudflare was not allowed in time. Press Connect Cloudflare to try again.";
pub const LOGIN_FAILED: &str = "Cloudflare sign-in did not finish. Press Connect Cloudflare to try again.";
pub const NOT_CONNECTED: &str = "Cloudflare is not connected. Press Connect Cloudflare first.";
pub const BUSY: &str = "Already connecting. Wait for it to finish, or cancel it.";

// ---------------------------------------------------------------------------------------------- state the page can ask about

static STAGE: Mutex<Option<&'static str>> = Mutex::new(None);
static CANCEL: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// `tools`, `browser` or `setup` while a connect runs, else None.
pub fn stage() -> Option<&'static str> {
    STAGE.lock().ok().and_then(|g| *g)
}

fn set_stage(s: Option<&'static str>) {
    if let Ok(mut g) = STAGE.lock() {
        *g = s;
    }
}

/// Ask a running connect to stop; it stops its own child and returns "Cancelled."
pub fn cancel() {
    // Only while one runs: a stale flag would stop the next Set up's token fetch.
    if RUNNING.load(Ordering::SeqCst) {
        CANCEL.store(true, Ordering::SeqCst);
    }
}

struct Running;
impl Running {
    fn start() -> Result<Running, String> {
        RUNNING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).map_err(|_| BUSY.to_string())?;
        CANCEL.store(false, Ordering::SeqCst);
        Ok(Running)
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        set_stage(None);
        CANCEL.store(false, Ordering::SeqCst);
        RUNNING.store(false, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------------------------- pure pieces

pub fn tools_dir(data: &Path) -> PathBuf {
    data.join("phone").join("cloudflare-tools")
}

fn wrangler_js(dir: &Path) -> PathBuf {
    dir.join("node_modules").join("wrangler").join("bin").join("wrangler.js")
}

/// The package.json the lock file was made from.
pub fn package_json() -> String {
    format!("{{\"name\":\"potato-cloudflare-tools\",\"private\":true,\"version\":\"1.0.0\",\"dependencies\":{{\"wrangler\":\"{WRANGLER_VERSION}\"}}}}\n")
}

/// True when the pinned wrangler is already unpacked there.
pub fn tools_ready(dir: &Path) -> bool {
    let version = std::fs::read_to_string(dir.join("node_modules").join("wrangler").join("package.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    dir.join(READY_MARK).is_file() && wrangler_js(dir).is_file() && version.is_some_and(|v| v["version"] == WRANGLER_VERSION)
}

pub fn login_args(js: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec![js.into(), "auth".into(), "create".into(), PROFILE.into(), "--scopes".into()];
    a.extend(SCOPES.iter().map(OsString::from));
    a
}

pub fn token_args(js: &Path) -> Vec<OsString> {
    vec![js.into(), "auth".into(), "token".into(), "--json".into()]
}

pub fn install_args(npm_cli: &Path) -> Vec<OsString> {
    ["--ignore-scripts", "--no-audit", "--no-fund", "--no-update-notifier"].iter().fold(vec![npm_cli.into(), "ci".into()], |mut a, f| {
        a.push((*f).into());
        a
    })
}

/// What `wrangler auth token --json` printed: an OAuth token, or an error that never repeats the output.
pub fn parse_token(stdout: &str) -> Result<Token, String> {
    // Wrangler prints the JSON over several lines (indent 4).
    let json = stdout.find('{').zip(stdout.rfind('}')).and_then(|(a, b)| stdout.get(a..=b));
    let v: Value = json.and_then(|j| serde_json::from_str(j).ok()).ok_or(NOT_CONNECTED)?;
    match (v["type"].as_str(), v["token"].as_str().map(str::trim)) {
        (Some("oauth"), Some(t)) if !t.is_empty() => Ok(Token::new(t)),
        _ => Err(NOT_CONNECTED.into()),
    }
}

/// `sha512-<base64>` (npm's integrity string) of `bytes`.
pub fn integrity(bytes: &[u8]) -> String {
    use base64::Engine;
    format!("sha512-{}", base64::engine::general_purpose::STANDARD.encode(Sha512::digest(bytes)))
}

/// Our own wrangler: no CLOUDFLARE_* / WRANGLER_* / NODE_OPTIONS from the PC's environment (they can override the login, the
/// OAuth endpoints or load code), our own profile, no metrics, no colours.
fn wrangler_command(node: &Path, args: &[OsString], cwd: &Path) -> Command {
    let mut c = crate::proc_util::hidden_command(node);
    c.args(args).current_dir(cwd).stdin(Stdio::null());
    for (k, _) in std::env::vars_os() {
        let up = k.to_string_lossy().to_ascii_uppercase();
        if up.starts_with("CLOUDFLARE_") || up.starts_with("WRANGLER_") || up == "NODE_OPTIONS" {
            c.env_remove(k);
        }
    }
    c.env("CLOUDFLARE_AUTH_PROFILE", PROFILE).env("WRANGLER_SEND_METRICS", "false").env("NO_COLOR", "1").env("NO_UPDATE_NOTIFIER", "1");
    c
}

/// Runs `command` (stdout kept up to 64 KB when `capture`), stopping its process tree on cancel or after `limit`.
pub fn run_limited(mut command: Command, limit: Duration, capture: bool, timed_out: &str) -> Result<(bool, String), String> {
    command.stdout(if capture { Stdio::piped() } else { Stdio::null() }).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|_| TOOLS_FAILED.to_string())?;
    let mut out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.take(64 * 1024).read_to_string(&mut text);
        }
        text
    });
    let started = Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.success()),
            Ok(None) => {}
            Err(_) => break Err(TOOLS_FAILED.to_string()),
        }
        let stop = if CANCEL.load(Ordering::SeqCst) { Some(CANCELLED) } else if started.elapsed() >= limit { Some(timed_out) } else { None };
        if let Some(why) = stop {
            crate::pty::proc_tree::kill_process_tree(child.id());
            let _ = child.kill();
            let _ = child.wait();
            break Err(why.to_string());
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    let text = reader.join().unwrap_or_default();
    ok.map(|ok| (ok, text))
}

// ---------------------------------------------------------------------------------------------- the steps

fn node_path() -> Result<PathBuf, String> {
    match crate::potato::sidecar::probe_node() {
        crate::potato::sidecar::NodeState::Ready { path, major } if major >= 22 => Ok(path),
        _ => Err(NO_NODE.into()),
    }
}

/// An npm to run: the one beside this Node, else a pinned tarball unpacked next to the tools.
fn npm_cli(node: &Path, dir: &Path) -> Result<PathBuf, String> {
    if let Some(p) = node.parent().map(|d| d.join("node_modules").join("npm").join("bin").join("npm-cli.js")).filter(|p| p.is_file()) {
        return Ok(p);
    }
    let own = dir.join("npm").join("package").join("bin").join("npm-cli.js");
    if own.is_file() {
        return Ok(own);
    }
    let mut bytes = Vec::new();
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout(Duration::from_secs(180)).build();
    agent.get(NPM_URL).call().map_err(|_| TOOLS_FAILED.to_string())?.into_reader().take(MAX_NPM_BYTES).read_to_end(&mut bytes).map_err(|_| TOOLS_FAILED.to_string())?;
    if integrity(&bytes) != NPM_INTEGRITY {
        return Err(TOOLS_FAILED.into());
    }
    let into = dir.join("npm");
    let _ = std::fs::remove_dir_all(&into);
    std::fs::create_dir_all(&into).map_err(|_| TOOLS_FAILED.to_string())?;
    let file = into.join("npm.tgz");
    std::fs::write(&file, &bytes).map_err(|_| TOOLS_FAILED.to_string())?;
    // Windows' own bsdtar (a GNU tar earlier on PATH reads "C:" as a host name).
    let tar = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:/Windows".into())).join("System32").join("tar.exe");
    let mut c = crate::proc_util::hidden_command(if tar.is_file() { tar } else { PathBuf::from("tar") });
    c.arg("-xzf").arg(&file).arg("-C").arg(&into).stdin(Stdio::null());
    let (ok, _) = run_limited(c, Duration::from_secs(120), false, TOOLS_FAILED)?;
    let _ = std::fs::remove_file(&file);
    (ok && own.is_file()).then_some(own).ok_or_else(|| TOOLS_FAILED.to_string())
}

fn ensure_tools(node: &Path, dir: &Path) -> Result<PathBuf, String> {
    if tools_ready(dir) {
        return Ok(wrangler_js(dir));
    }
    std::fs::create_dir_all(dir).map_err(|_| TOOLS_FAILED.to_string())?;
    std::fs::write(dir.join("package.json"), package_json()).map_err(|_| TOOLS_FAILED.to_string())?;
    std::fs::write(dir.join("package-lock.json"), LOCK).map_err(|_| TOOLS_FAILED.to_string())?;
    let npm = npm_cli(node, dir)?;
    let _ = std::fs::remove_file(dir.join(READY_MARK));
    let (ok, _) = run_limited(wrangler_command(node, &install_args(&npm), dir), INSTALL_LIMIT, false, TOOLS_FAILED)?;
    if ok {
        std::fs::write(dir.join(READY_MARK), WRANGLER_VERSION).map_err(|_| TOOLS_FAILED.to_string())?;
    }
    (ok && tools_ready(dir)).then(|| wrangler_js(dir)).ok_or_else(|| TOOLS_FAILED.to_string())
}

/// The access token wrangler holds now (it refreshes it itself). Not logged in is an error asking for Connect.
pub fn fetch_token(data: &Path) -> Result<Token, String> {
    let node = node_path()?;
    let dir = tools_dir(data);
    if !tools_ready(&dir) {
        return Err(NOT_CONNECTED.into());
    }
    let (ok, out) = run_limited(wrangler_command(&node, &token_args(&wrangler_js(&dir)), &dir), TOKEN_LIMIT, true, NOT_CONNECTED)?;
    let token = if ok { parse_token(&out) } else { Err(NOT_CONNECTED.into()) };
    let mut bytes = out.into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
    token
}

/// The whole button: tools, browser sign-in, then the usual Worker setup with the token it gives.
pub fn connect(data: &Path, account: Option<String>) -> Result<Outcome, String> {
    let _running = Running::start()?;
    let node = node_path()?;
    let dir = tools_dir(data);
    set_stage(Some("tools"));
    let js = ensure_tools(&node, &dir)?;
    set_stage(Some("browser"));
    let (ok, _) = run_limited(wrangler_command(&node, &login_args(&js), &dir), LOGIN_LIMIT, false, LOGIN_TIMED_OUT)?;
    if !ok {
        return Err(LOGIN_FAILED.into());
    }
    set_stage(Some("setup"));
    let token = fetch_token(data)?;
    setup::setup(data, SetupInput { token: token.bearer(), account, client_id: None, client_secret: None }, &Endpoints::default(), |_| {})
}

#[cfg(test)]
#[path = "cloudflare_connect_tests.rs"]
mod tests;

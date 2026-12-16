//! Sign in with Discord, the PC's door: `GET /_pm/discord-login?t=<ticket>[&v=<verifier>]`.
//!
//! The person's own Cloudflare Worker (`packages/potato-book`) checks who signed in with Discord and sends the phone here
//! with a ticket: `<nonce>.<expiry secs>.<challenge or ->.<hmac>`. The HMAC (key: the ticket key only this PC and the Worker
//! hold) covers the nonce, the expiry, THIS computer's host name and the challenge. This door accepts a ticket only when
//!
//! 1. the HMAC is right (compared in constant time), which also proves it was made for this host;
//! 2. it has not run out (60 seconds, and never more than two minutes ahead);
//! 3. its nonce was never seen (kept on disk until the ticket's own expiry, so a restart does not forget);
//! 4. when it carries a challenge (the Android app), the caller shows the secret `v` whose SHA-256 it is.
//!
//! Then the phone gets the same session a pairing code gives (`MobilePairingStore::sign_in_discord`). The tunnel link alone
//! gets nobody in, and the pairing code stays as the other way in.

use std::collections::HashMap;
use std::path::PathBuf;

use base64::Engine;
use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use super::gate::{client_key, Ctx};
use super::http::{Request, Response};
use crate::mobile_pairing::Caps;

type HmacSha256 = Hmac<Sha256>;

/// A ticket never lives longer than this from now, whatever its expiry says (the Worker makes them 60 s).
const MAX_AHEAD_SECS: u64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketFail {
    /// Not in the `a.b.c.d` shape, or too long.
    Malformed,
    /// Wrong HMAC. A ticket made for another host lands here too: the host is part of what is signed.
    BadSignature,
    Expired,
    /// This nonce was already used.
    Replay,
    /// The ticket carries a challenge and the caller did not show a matching verifier.
    BadProof,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub nonce: String,
    pub exp: u64,
    pub challenge: Option<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The HMAC the Worker makes: `pm-ticket1|nonce|exp|host|challenge-or-dash`, hex.
pub fn sign(key: &str, nonce: &str, exp: u64, host: &str, challenge: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(key.as_bytes()).expect("hmac takes any key length");
    mac.update(format!("pm-ticket1|{nonce}|{exp}|{host}|{challenge}").as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// `host` is the Host header without a port, lowercase.
pub fn verify(key: &str, host: &str, ticket: &str, verifier: Option<&str>, now: u64) -> Result<Ticket, TicketFail> {
    let parts: Vec<&str> = ticket.split('.').collect();
    let [nonce, exp, challenge, sig] = parts[..] else { return Err(TicketFail::Malformed) };
    let hexish = |s: &str, min: usize, max: usize| (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit());
    let urlsafe = |s: &str| s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let Ok(exp) = exp.parse::<u64>() else { return Err(TicketFail::Malformed) };
    if ticket.len() > 400 || !hexish(nonce, 16, 64) || !hexish(sig, 64, 64) || !(challenge == "-" || urlsafe(challenge)) {
        return Err(TicketFail::Malformed);
    }
    let want = sign(key, nonce, exp, host, challenge);
    if !bool::from(want.as_bytes().ct_eq(sig.to_ascii_lowercase().as_bytes())) {
        return Err(TicketFail::BadSignature);
    }
    if now > exp || exp > now + MAX_AHEAD_SECS {
        return Err(TicketFail::Expired);
    }
    if challenge != "-" {
        let proof_ok = verifier.is_some_and(|v| {
            let valid = (43..=128).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            let got = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes()));
            valid && bool::from(got.as_bytes().ct_eq(challenge.as_bytes()))
        });
        if !proof_ok {
            return Err(TicketFail::BadProof);
        }
    }
    Ok(Ticket { nonce: nonce.to_ascii_lowercase(), exp, challenge: (challenge != "-").then(|| challenge.to_string()) })
}

/// The ticket key and the spent nonces. The key comes from a closure so the real app reads the OS keyring and tests bring their own.
pub struct DiscordGate {
    key: Box<dyn Fn() -> Option<String> + Send + Sync>,
    nonces: Mutex<HashMap<String, u64>>,
    file: Option<PathBuf>,
    /// One-time swap codes: the redirect carries only a code, the page trades it for the session by POST (a session token in a
    /// URL could land in browser history). Memory only, 60 seconds, one use.
    exchanges: Mutex<HashMap<String, (serde_json::Value, u64)>>,
}

const EXCHANGE_SECS: u64 = 60;

impl DiscordGate {
    pub fn new(key: impl Fn() -> Option<String> + Send + Sync + 'static, file: Option<PathBuf>) -> DiscordGate {
        let nonces = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<HashMap<String, u64>>(&t).ok())
            .unwrap_or_default();
        DiscordGate { key: Box::new(key), nonces: Mutex::new(nonces), file, exchanges: Mutex::new(HashMap::new()) }
    }

    /// Checks a ticket and spends its nonce. Everything but the signature order is the pure `verify`.
    pub fn check(&self, host: &str, ticket: &str, verifier: Option<&str>, now: u64) -> Result<Ticket, TicketFail> {
        let Some(key) = (self.key)() else { return Err(TicketFail::BadSignature) };
        let t = verify(&key, host, ticket, verifier, now)?;
        let mut seen = self.nonces.lock();
        seen.retain(|_, exp| *exp >= now);
        if seen.contains_key(&t.nonce) {
            return Err(TicketFail::Replay);
        }
        seen.insert(t.nonce.clone(), t.exp);
        if let Some(file) = &self.file {
            // Kept until the ticket would have run out anyway. If it cannot be saved the ticket is still spent in memory.
            if let Ok(text) = serde_json::to_string(&*seen) {
                let _ = crate::secure_file::write_private(file, &text);
            }
        }
        Ok(t)
    }

    /// Keeps a session for one swap and returns the code for it.
    pub fn stash(&self, session: serde_json::Value, now: u64) -> String {
        use rand::RngCore;
        let mut raw = [0_u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut raw);
        let code = hex(&raw);
        let mut all = self.exchanges.lock();
        all.retain(|_, (_, exp)| *exp >= now);
        if all.len() >= 50 {
            all.clear(); // a flood of sign-ins is not a real person; start clean
        }
        all.insert(code.clone(), (session, now + EXCHANGE_SECS));
        code
    }

    /// Trades a code for its session, once.
    pub fn redeem(&self, code: &str, now: u64) -> Option<serde_json::Value> {
        let (session, exp) = self.exchanges.lock().remove(code)?;
        (now <= exp).then_some(session)
    }

    pub fn has_key(&self) -> bool {
        (self.key)().is_some()
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn host_only(req: &Request) -> String {
    let host = req.header("host").unwrap_or("").trim().to_ascii_lowercase();
    super::net::host_only(&host)
}

fn sorry(status: u16, text: &str) -> Response {
    let body = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\"><title>Potato Bot</title>\
         <body style=\"font:16px system-ui;background:#161616;color:#e8e8e8;padding:2rem;text-align:center\"><h1 style=\"font-size:1.1rem\">{text}</h1>"
    );
    Response::bytes(status, "text/html; charset=utf-8", body.into_bytes())
}

/// The route. A good ticket ends in a redirect to the phone page with the new session in the fragment (`#/discord/<b64url json>`):
/// a fragment is never sent to a server or logged, and the page reads it, saves it and clears it, like the pairing fragment.
pub fn login(ctx: &Ctx, req: &Request) -> Response {
    if req.method != "GET" {
        return Response::error(405, "bad_method", "Use GET.");
    }
    let now = ctx.env.now_ms();
    let (limit, window) = if req.forwarded() { (6, 60_000) } else { (20, 60_000) };
    if !ctx.limiter.allow("discord", limit * 2, window, now) || !ctx.limiter.allow(&format!("discord:{}", client_key(req)), limit, window, now) {
        return sorry(429, "Too many tries. Wait a minute, then sign in again.");
    }
    let Some(gate) = ctx.env.discord().filter(|g| g.has_key()) else {
        return sorry(404, "Sign in with Discord is not set up on this PC.");
    };
    let ticket = req.query_param("t").unwrap_or_default();
    let verifier = req.query_param("v");
    match gate.check(&host_only(req), &ticket, verifier.as_deref(), now_secs()) {
        Ok(_) => {}
        Err(TicketFail::Replay) => return sorry(403, "That sign-in link was already used. Sign in again."),
        Err(TicketFail::Expired) => return sorry(403, "That sign-in ran out. Sign in again."),
        Err(_) => return sorry(403, "That sign-in link is not valid. Sign in again."),
    }
    let now_s = now_secs();
    let same_browser = browser_device(req);
    let (grant, removed) = ctx.pairing.lock().sign_in_discord(&device_label(req, now_s), Caps::all(), same_browser.as_deref(), MAX_DISCORD_DEVICES, now_s);
    // A new device carries the yes the pairing gives. A device signing in again keeps whatever the person set for it in Settings.
    if !grant.relinked || ctx.pairing.lock().phone_control_ids().contains(&grant.device_id) {
        ctx.env.screen_hub().allow_phone_control(&grant.device_id);
    }
    // The devices pushed out by the cap are removed the way "Remove" in Settings removes them.
    for id in &removed {
        super::control::clear(&ctx.env.screen_hub(), id);
        if let Some(hub) = ctx.env.push() {
            let _ = hub.store().lock().remove(id);
        }
    }
    crate::audit::record(
        crate::audit::Kind::Pairing,
        crate::audit::Who::Device(Some(grant.device_id.clone())),
        "A phone signed in with Discord",
        serde_json::json!({ "deviceId": grant.device_id, "relinked": grant.relinked, "removed": removed.len() }),
    );
    ctx.changes.bump();
    let session = serde_json::json!({ "token": grant.token, "deviceId": grant.device_id, "candidates": ctx.env.candidates() });
    let code = gate.stash(session, now_secs());
    // The device id (not the token) is remembered by this browser, so the next sign-in here replaces this device.
    let secure = if req.forwarded() { "; Secure" } else { "" };
    Response::bytes(302, "text/plain; charset=utf-8", Vec::new())
        .with("Location", &format!("/#/discord/{code}"))
        .with("Set-Cookie", &format!("{BROWSER_COOKIE}={}; Path=/_pm/discord-login; Max-Age=31536000; HttpOnly; SameSite=Lax{secure}", grant.device_id))
}

/// Discord-made devices kept per PC (the Worker lets one Discord account in, the owner's, so this is per Discord user too).
pub const MAX_DISCORD_DEVICES: usize = 5;
const BROWSER_COOKIE: &str = "pm_dd";

/// The device id this browser was given by an earlier sign-in, if the cookie looks like one.
fn browser_device(req: &Request) -> Option<String> {
    let jar = req.header("cookie")?;
    let id = jar.split(';').find_map(|c| c.trim().strip_prefix(BROWSER_COOKIE)?.strip_prefix('='))?;
    (id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).then(|| id.to_string())
}

/// "Discord: Android, Dec 9". The PC is not told who signed in (only the owner can), so the name says what and when. The
/// kind comes from a fixed list, never from the User-Agent text itself.
fn device_label(req: &Request, now: u64) -> String {
    use chrono::TimeZone;
    let ua = req.header("user-agent").unwrap_or("").to_ascii_lowercase();
    let kind = [("iphone", "iPhone"), ("ipad", "iPad"), ("android", "Android"), ("windows", "Windows"), ("mac os", "Mac"), ("linux", "Linux")]
        .iter()
        .find(|(k, _)| ua.contains(k))
        .map_or("Phone", |(_, name)| name);
    let day = chrono::Local.timestamp_opt(now as i64, 0).single().map(|d| d.format("%b %-d").to_string()).unwrap_or_default();
    format!("Discord: {kind}, {day}")
}

/// `POST /api/discord/exchange {code}`: the phone page trades the one-time code in its address for the session. Open like `pair`
/// (the code is the proof), with the same tight limits.
pub fn exchange(ctx: &Ctx, req: &Request) -> Response {
    let now = ctx.env.now_ms();
    let (limit, window) = if req.forwarded() { (6, 60_000) } else { (20, 60_000) };
    if !ctx.limiter.allow("discord-x", limit * 2, window, now) || !ctx.limiter.allow(&format!("discord-x:{}", client_key(req)), limit, window, now) {
        return Response::error(429, "rate_limited", "Too many tries. Wait a minute.");
    }
    let Some(gate) = ctx.env.discord() else { return Response::error(404, "not_found", "Not set up.") };
    let code = serde_json::from_slice::<serde_json::Value>(&req.body).ok().and_then(|b| b["code"].as_str().map(str::to_string)).unwrap_or_default();
    match gate.redeem(&code, now_secs()) {
        Some(session) => Response::json(200, &session),
        None => Response::error(403, "bad_code", "That sign-in link ran out or was already used. Sign in again."),
    }
}

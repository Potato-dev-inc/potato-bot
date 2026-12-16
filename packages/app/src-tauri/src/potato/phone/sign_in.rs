//! A sign-in card answered from the Android app. The phone link may run through a tunnel that can read and change every
//! request, so the user name and password arrive sealed (HPKE, RFC 9180) to a key only this PC has:
//!
//! 1. `POST /bots/:id/cards/:card/login/start` hands out this PC's public key, the card's site and a one-time value. The
//!    app checks the key against the fingerprint it got from the QR (or that its owner compared with Settings > Phone);
//! 2. `POST /bots/:id/cards/:card/login` brings the sealed pair back. The bot, the card, the site, the one-time value and
//!    the key are bound into the seal. This side takes them from its own records, never from the request, so a message made
//!    for another card or site, an old one, or a changed one does not open;
//! 3. what was opened goes to the same `submit_login` as the desktop's Sign in, with all its checks.
//!
//! Nothing here logs, stores or returns the user name or the password.

use std::collections::HashMap;

use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::api::{body, err, service, store_err};
use super::gate::{too_many, Caller, Ctx};
use super::http::{Request, Response};
use crate::potato::login::wipe;
use crate::secure_core::crypto::{b64, random_bytes, unb64, unb64_32, P256Secret};

/// How long a one-time value works. The app asks for it when Sign in is pressed, so this is only the trip.
pub const GOOD_FOR_MS: u64 = 60_000;
/// Sign-in tries per phone in the window.
pub const TRIES: usize = 5;
const TRIES_WINDOW_MS: u64 = 10 * 60_000;
/// The sealed text is always this long (two length-prefixed values, then zeros), so its size says nothing.
const FRAME: usize = 3072;
const LABEL: &[u8] = b"potato-phone-login/1";

struct Pending {
    bot: String,
    card: String,
    site: String,
    once: String,
    until: u64,
}

/// This PC's sign-in key (in the OS credential store, like the other keys) and the one open one-time value per phone.
#[derive(Default)]
pub struct SignIn {
    key: Mutex<Option<P256Secret>>,
    pending: Mutex<HashMap<String, Pending>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The one-time value was used, replaced, too old, or made for another card.
    Expired,
    /// The seal does not open: another key, card or site, or changed on the way.
    Sealed,
}

/// What the seal is bound to. Both sides build it from what they know themselves (Java: `LoginSeal.info`).
pub fn info(bot: &str, card: &str, site: &str, once: &str, fingerprint: &str) -> Vec<u8> {
    let mut out = LABEL.to_vec();
    for part in [bot, card, site, once, fingerprint] {
        out.extend_from_slice(&(part.len() as u16).to_be_bytes());
        out.extend_from_slice(part.as_bytes());
    }
    out
}

fn fingerprint_of(public: &[u8]) -> String {
    b64(&Sha256::digest(public))
}

/// The first 80 bits of the fingerprint in groups of four. A shorter code could be matched by someone in the middle who
/// tries keys until one fits.
fn code_of(public: &[u8]) -> String {
    let hex = super::proof::hex(&Sha256::digest(public)[..10]);
    hex.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

/// User name and password out of the opened frame.
fn unframe(frame: &[u8]) -> Option<(String, String)> {
    if frame.len() != FRAME {
        return None;
    }
    let take = |at: usize| -> Option<(String, usize)> {
        let len = u16::from_be_bytes([*frame.get(at)?, *frame.get(at + 1)?]) as usize;
        let text = std::str::from_utf8(frame.get(at + 2..at + 2 + len)?).ok()?;
        Some((text.to_string(), at + 2 + len))
    };
    let (user, at) = take(0)?;
    let (password, _) = take(at)?;
    Some((user, password))
}

impl SignIn {
    #[cfg(test)]
    pub fn with_key(key: P256Secret) -> Self {
        SignIn { key: Mutex::new(Some(key)), pending: Mutex::default() }
    }

    /// Runs `work` with the key, made on first use. A credential store that cannot be read is an error, never a new key.
    fn with<T>(&self, work: impl FnOnce(&P256Secret) -> T) -> Result<T, String> {
        let mut key = self.key.lock();
        if key.is_none() {
            let name = format!("phone/{}/sign-in-key", crate::app_paths::profile().unwrap_or_else(|| "default".into()));
            let store = crate::secrets::backend();
            let read = || Ok::<_, String>(store.get(&name)?.and_then(|v| unb64_32(&v)).and_then(|b| P256Secret::from_bytes(&b)));
            if read()?.is_none() {
                store.set(&name, &b64(&P256Secret::generate().to_bytes()))?;
            }
            // Read back: never use a key the store did not keep.
            *key = Some(read()?.ok_or("the credential store did not keep the key")?);
        }
        key.as_ref().map(work).ok_or_else(|| "no key".into())
    }

    pub fn fingerprint(&self) -> Result<String, String> {
        self.with(|k| fingerprint_of(&k.public()))
    }

    /// The code the app and Settings > Phone both show.
    pub fn code(&self) -> Result<String, String> {
        self.with(|k| code_of(&k.public()))
    }

    /// A new one-time value for this phone and card; it replaces the phone's last one. Returns the public key and the value.
    pub fn start(&self, device: &str, bot: &str, card: &str, site: &str, now: u64) -> Result<(String, String), String> {
        let public = self.with(|k| b64(&k.public()))?;
        let once = b64(&random_bytes::<32>());
        let entry = Pending { bot: bot.into(), card: card.into(), site: site.into(), once: once.clone(), until: now + GOOD_FOR_MS };
        self.pending.lock().insert(device.to_string(), entry);
        Ok((public, once))
    }

    /// Uses up the phone's one-time value and opens the sealed pair (user name, password). `site` is the card's site as it is now.
    /// The password goes straight into `submit_login`, which wraps it in a wiped-on-drop `Secret` first thing.
    #[allow(clippy::too_many_arguments)]
    pub fn open(&self, device: &str, bot: &str, card: &str, site: &str, once: &str, enc: &[u8], ct: &[u8], now: u64) -> Result<(String, String), Refused> {
        let p = {
            let mut pending = self.pending.lock();
            if pending.get(device).is_none_or(|p| p.once != once) {
                return Err(Refused::Expired);
            }
            pending.remove(device).ok_or(Refused::Expired)?
        };
        if now >= p.until || p.bot != bot || p.card != card || p.site != site {
            return Err(Refused::Expired);
        }
        let opened = self.with(|k| k.open(enc, &info(&p.bot, &p.card, &p.site, &p.once, &fingerprint_of(&k.public())), ct));
        let Ok(Ok(mut frame)) = opened else { return Err(Refused::Sealed) };
        let pair = unframe(&frame);
        wipe(&mut frame);
        pair.ok_or(Refused::Sealed)
    }
}

/// `POST .../login/start` and `POST .../login`. The gate already checked the phone, its `answer` ability and the write cap.
pub fn route(ctx: &Ctx, req: &Request, seg: &[&str], bot: &str, card_id: &str, who: &Caller) -> Response {
    let s = match service(ctx) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(card) = s.open_cards(bot).unwrap_or_default().into_iter().find(|c| c.id == card_id) else {
        return err(404, "card_not_open", "That card is not waiting any more.");
    };
    let Some(site) = card.login else {
        return err(400, "bad_request", "That is not a sign-in card.");
    };
    let now = ctx.env.now_ms();
    match (req.method.as_str(), &seg[4..]) {
        ("POST", ["login", "start"]) => match ctx.sign_in.start(&who.device_id, bot, card_id, &site, now) {
            Ok((key, once)) => Response::json(200, &json!({ "key": key, "site": site, "once": once })),
            Err(_) => err(503, "no_key", "Your PC could not read its sign-in key. Sign in on your PC."),
        },
        ("POST", ["login"]) => {
            if let Err(ms) = ctx.limiter.hit(&format!("login:{}", who.device_id), TRIES, TRIES_WINDOW_MS, now) {
                return too_many(ms);
            }
            let v = match body(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or("");
            let (Some(enc), Some(ct)) = (unb64(text("enc")), unb64(text("ct"))) else {
                return err(400, "bad_request", "That is not the shape the server expects.");
            };
            let (username, password) = match ctx.sign_in.open(&who.device_id, bot, card_id, &site, text("once"), &enc, &ct, now) {
                Ok(pair) => pair,
                Err(Refused::Expired) => return err(409, "login_expired", "That took too long. Try again."),
                Err(Refused::Sealed) => return err(400, "login_sealed", "Your PC could not open that. Nothing was filled."),
            };
            let outcome = s.submit_login(bot, card_id, username, password);
            ctx.changes.bump();
            match outcome {
                Ok(_) => Response::json(200, &json!({ "ok": true })),
                Err(e) => store_err(e),
            }
        }
        _ => err(404, "not_found", "There is no such route."),
    }
}

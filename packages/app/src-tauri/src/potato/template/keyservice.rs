//! The key server, as the app sees it. `KeyService` is the trait; `Http` is the real client; `Memory` (tests only) follows the
//! same rules in RAM. The server's address and its lease key come from the APP, never from a pack: `configured()` is the built-in
//! list (empty today) or, in debug builds only, two environment variables that must point at this PC (`http://127.0.0.1:<port>`).
//! This client is separate from `fetch.rs`, whose loopback block stays. Nothing here logs a code, a key, a lease or a device id.
use std::io::Read;
use std::time::Duration;

use serde_json::{json, Value};

use super::lock::{self, Lease, Refusal, Why, D_SELLER};
use crate::keys::crypto::{b64, unb64_32};
use crate::keys::SigningKey;
use crate::secure_core::sign as ed;

/// The built-in key servers: `(https address, base64url ed25519 lease key)`. EMPTY on purpose until the founder decides who runs it;
/// then a release build offers "Locked" and not before.
pub(super) const BUILT_IN: Option<(&str, &str)> = None;
const READ_CAP: u64 = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub server_key: [u8; 32],
}

/// `http://127.0.0.1:<port>` and nothing else: no path, no user, no other host name or address.
fn loopback_url(url: &str) -> Option<String> {
    let port = url.strip_prefix("http://127.0.0.1:")?;
    (!port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u32>().ok()? < 65536).then(|| url.to_string())
}

/// The config from a lookup of environment variables (a function, so tests need no real environment). `debug`: a debug build.
pub fn config_from(env: impl Fn(&str) -> Option<String>, debug: bool) -> Option<Config> {
    if let Some((url, key)) = BUILT_IN {
        return Some(Config { url: url.into(), server_key: unb64_32(key)? });
    }
    if !debug {
        return None;
    }
    let url = loopback_url(env("POTATO_KEY_SERVICE_URL")?.trim())?;
    Some(Config { url, server_key: unb64_32(&env("POTATO_KEY_SERVICE_KEY")?)? })
}

pub fn configured() -> Option<Config> {
    #[cfg(test)]
    if let Some(c) = TEST_CONFIG.with(|c| c.borrow().clone()) {
        return c;
    }
    config_from(|k| std::env::var(k).ok(), cfg!(debug_assertions))
}

/// The lease key of the configured server.
pub fn server_key() -> Option<[u8; 32]> {
    configured().map(|c| c.server_key)
}

/// The real client for the configured server, or `None` (release builds today).
pub fn current() -> Option<std::sync::Arc<dyn KeyService>> {
    configured().map(|c| std::sync::Arc::new(Http { cfg: c }) as std::sync::Arc<dyn KeyService>)
}

#[cfg(test)]
thread_local! {
    static TEST_CONFIG: std::cell::RefCell<Option<Option<Config>>> = const { std::cell::RefCell::new(None) };
}
/// Tests: the key the gate checks leases with (`Some`), or "no server" (`None`).
#[cfg(test)]
pub fn set_config_for_test(c: Option<Config>) {
    TEST_CONFIG.with(|t| *t.borrow_mut() = Some(c));
}

// ---- what is said -------------------------------------------------------------------------------------------------

/// Why a call did not work. Only `Refused` (a SIGNED answer that carries this ref, key and nonce) may pause a helper;
/// `Said` is a plain refusal for the person (wrong key, used on another PC); `Offline` is anything else: keep running until `until`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyErr {
    Refused(Why),
    Said { code: String, say: String },
    Offline(String),
}

impl KeyErr {
    pub fn text(&self) -> String {
        match self {
            KeyErr::Refused(Why::Revoked) => "The seller turned off this key.".into(),
            KeyErr::Refused(Why::Moved) => "The seller moved this key to another computer.".into(),
            KeyErr::Said { say, .. } | KeyErr::Offline(say) => say.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewKey {
    pub key_id: String,
    /// Shown to the seller once. The server keeps only a hash; the app never stores it.
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRow {
    pub key_id: String,
    pub label: String,
    /// `unused`, `in use` or `revoked`.
    pub state: String,
    /// A random label of the PC that holds the key ("PC-4F2A"), never its name.
    pub pc: Option<String>,
    pub last_check: Option<i64>,
    pub other_tries: u32,
}

pub struct UnlockReq<'a> {
    pub ref_: &'a str,
    pub version: u32,
    pub code: &'a str,
    pub device_pub: Vec<u8>,
    pub nonce: String,
}

pub struct RenewReq<'a> {
    pub ref_: &'a str,
    pub key_id: &'a str,
    pub version: u32,
    pub device_pub: Vec<u8>,
    pub nonce: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Granted {
    pub key_id: String,
    pub lease_text: String,
    pub lease_sig: String,
    /// The content key wrapped for this PC (base64url of `enc || ciphertext`).
    pub wrapped: Option<String>,
}

pub trait KeyService: Send + Sync {
    /// Gives the server the content key of a template version. Returns the ref.
    fn publish(&self, seller: &SigningKey, id: &str, version: u32, content_key: &[u8; 32]) -> Result<String, KeyErr>;
    fn new_key(&self, seller: &SigningKey, ref_: &str, label: &str) -> Result<NewKey, KeyErr>;
    fn list_keys(&self, seller: &SigningKey, ref_: &str) -> Result<Vec<KeyRow>, KeyErr>;
    fn revoke(&self, seller: &SigningKey, ref_: &str, key_id: &str) -> Result<(), KeyErr>;
    /// Frees a key for a new PC.
    fn reset(&self, seller: &SigningKey, ref_: &str, key_id: &str) -> Result<(), KeyErr>;
    fn unlock(&self, q: &UnlockReq) -> Result<Granted, KeyErr>;
    fn renew(&self, q: &RenewReq) -> Result<Granted, KeyErr>;
}

/// A lease that does not answer this request (another ref, key, device or nonce, or already over) is not trusted.
pub fn check_granted(g: &Granted, ref_: &str, device_pub: &[u8], nonce: &str, server: &[u8; 32]) -> Result<Lease, KeyErr> {
    let bad = |e: String| KeyErr::Offline(e);
    let l = lock::parse_lease(&g.lease_text, &g.lease_sig, server).map_err(bad)?;
    if l.ref_ != ref_ || l.device != lock::device_hash(device_pub) || l.nonce != nonce || l.until <= l.issued || l.until <= lock::now() {
        return Err(KeyErr::Offline("The key server's answer is not valid.".into()));
    }
    Ok(l)
}

/// A signed refusal that answers THIS request (ref, key and the client's nonce): an old one cannot be replayed.
pub fn check_refusal(text: &str, sig: &str, ref_: &str, key_id: &str, nonce: &str, server: &[u8; 32]) -> Result<Refusal, KeyErr> {
    let r = lock::parse_refusal(text, sig, server).map_err(KeyErr::Offline)?;
    if r.ref_ != ref_ || r.key != key_id || r.nonce != nonce {
        return Err(KeyErr::Offline("The key server's answer is not valid.".into()));
    }
    Ok(r)
}

pub fn new_nonce() -> String {
    b64(&crate::secure_core::crypto::random_bytes::<16>())
}

/// A seller request: text lines signed with the seller key (`path` is the first line, so a signature works for one call only).
fn seller_body(path: &str, seller: &SigningKey, fields: &[(&str, &str)]) -> Value {
    let mut text = format!("path: {path}\nseller: {}\ntime: {}\nnonce: {}", b64(&ed::public_of(seller)), lock::now(), new_nonce());
    for (k, v) in fields {
        // One line each: a break or control character in a label could not forge another field.
        let v: String = v.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        text.push_str(&format!("\n{k}: {}", v.trim()));
    }
    let sig = b64(&ed::sign(seller, D_SELLER, text.as_bytes()));
    json!({ "text": text, "sig": sig })
}

// ---- the real client ------------------------------------------------------------------------------------------------

pub struct Http {
    pub cfg: Config,
}

impl Http {
    fn post(&self, path: &str, body: &Value) -> Result<Value, KeyErr> {
        let off = |m: &str| KeyErr::Offline(m.to_string());
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(TIMEOUT).build();
        let (status, resp) = match agent.post(&format!("{}{path}", self.cfg.url)).send_json(body) {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(_) => return Err(off("Could not reach the key server.")),
        };
        let mut bytes = Vec::new();
        resp.into_reader().take(READ_CAP + 1).read_to_end(&mut bytes).map_err(|_| off("Could not read the key server's answer."))?;
        if bytes.len() as u64 > READ_CAP {
            return Err(off("The key server's answer is too big."));
        }
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| off("The key server's answer is not valid."))?;
        match status {
            200 => Ok(v),
            // 4xx with a code: a plain answer for the person. Anything else (5xx, strange) is "offline".
            400..=499 => match (v.get("error").and_then(Value::as_str), v.get("say").and_then(Value::as_str)) {
                (Some(code), Some(say)) => Err(KeyErr::Said { code: code.chars().take(40).collect(), say: say.chars().take(200).collect() }),
                _ => Err(off("The key server's answer is not valid.")),
            },
            _ => Err(off("The key server is not working right now.")),
        }
    }

    fn sget<'a>(v: &'a Value, k: &str) -> Result<&'a str, KeyErr> {
        v.get(k).and_then(Value::as_str).ok_or_else(|| KeyErr::Offline("The key server's answer is not valid.".into()))
    }

    fn granted(&self, v: &Value, key_id: Option<&str>) -> Result<Granted, KeyErr> {
        let lease = v.get("lease").ok_or_else(|| KeyErr::Offline("The key server's answer is not valid.".into()))?;
        Ok(Granted {
            key_id: key_id.map(String::from).or_else(|| v.get("keyId").and_then(Value::as_str).map(String::from)).unwrap_or_default(),
            lease_text: Self::sget(lease, "text")?.to_string(),
            lease_sig: Self::sget(lease, "sig")?.to_string(),
            wrapped: v.get("wrapped").and_then(Value::as_str).map(String::from),
        })
    }
}

impl KeyService for Http {
    fn publish(&self, seller: &SigningKey, id: &str, version: u32, content_key: &[u8; 32]) -> Result<String, KeyErr> {
        let v = self.post("/v1/publish", &seller_body("/v1/publish", seller, &[("id", id), ("version", &version.to_string()), ("contentKey", &b64(content_key))]))?;
        let r = Self::sget(&v, "ref")?.to_string();
        // The server and the app must agree on the name: a different ref means a different seller key was bound.
        if r != lock::template_ref(id, &b64(&ed::public_of(seller))) {
            return Err(KeyErr::Offline("The key server's answer is not valid.".into()));
        }
        Ok(r)
    }

    fn new_key(&self, seller: &SigningKey, ref_: &str, label: &str) -> Result<NewKey, KeyErr> {
        let v = self.post("/v1/keys/new", &seller_body("/v1/keys/new", seller, &[("ref", ref_), ("label", label)]))?;
        Ok(NewKey { key_id: Self::sget(&v, "keyId")?.to_string(), code: Self::sget(&v, "code")?.to_string() })
    }

    fn list_keys(&self, seller: &SigningKey, ref_: &str) -> Result<Vec<KeyRow>, KeyErr> {
        let v = self.post("/v1/keys/list", &seller_body("/v1/keys/list", seller, &[("ref", ref_)]))?;
        let rows = v.get("keys").and_then(Value::as_array).ok_or_else(|| KeyErr::Offline("The key server's answer is not valid.".into()))?;
        Ok(rows
            .iter()
            .take(2000)
            .map(|r| KeyRow {
                key_id: r["keyId"].as_str().unwrap_or_default().chars().take(16).collect(),
                label: r["label"].as_str().unwrap_or_default().chars().take(40).collect(),
                state: r["state"].as_str().filter(|s| ["unused", "in use", "revoked"].contains(s)).unwrap_or("unused").to_string(),
                pc: r["pc"].as_str().map(|s| s.chars().take(12).collect()),
                last_check: r["lastCheck"].as_i64(),
                other_tries: r["otherTries"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32,
            })
            .collect())
    }

    fn revoke(&self, seller: &SigningKey, ref_: &str, key_id: &str) -> Result<(), KeyErr> {
        self.post("/v1/keys/revoke", &seller_body("/v1/keys/revoke", seller, &[("ref", ref_), ("keyId", key_id)])).map(|_| ())
    }

    fn reset(&self, seller: &SigningKey, ref_: &str, key_id: &str) -> Result<(), KeyErr> {
        self.post("/v1/keys/reset", &seller_body("/v1/keys/reset", seller, &[("ref", ref_), ("keyId", key_id)])).map(|_| ())
    }

    fn unlock(&self, q: &UnlockReq) -> Result<Granted, KeyErr> {
        let v = self.post("/v1/unlock", &json!({ "ref": q.ref_, "version": q.version, "code": q.code, "devicePub": b64(&q.device_pub), "nonce": q.nonce }))?;
        let g = self.granted(&v, None)?;
        check_granted(&g, q.ref_, &q.device_pub, &q.nonce, &self.cfg.server_key)?;
        g.wrapped.as_ref().ok_or_else(|| KeyErr::Offline("The key server's answer is not valid.".into()))?;
        Ok(g)
    }

    fn renew(&self, q: &RenewReq) -> Result<Granted, KeyErr> {
        let v = self.post("/v1/renew", &json!({ "ref": q.ref_, "keyId": q.key_id, "version": q.version, "devicePub": b64(&q.device_pub), "nonce": q.nonce }))?;
        if v.get("refused").is_some() {
            let s = v.get("signed").ok_or_else(|| KeyErr::Offline("The key server's answer is not valid.".into()))?;
            let r = check_refusal(Self::sget(s, "text")?, Self::sget(s, "sig")?, q.ref_, q.key_id, &q.nonce, &self.cfg.server_key)?;
            return Err(KeyErr::Refused(r.why));
        }
        let g = self.granted(&v, Some(q.key_id))?;
        let l = check_granted(&g, q.ref_, &q.device_pub, &q.nonce, &self.cfg.server_key)?;
        if l.key != q.key_id {
            return Err(KeyErr::Offline("The key server's answer is not valid.".into()));
        }
        Ok(g)
    }
}

// ---- the same rules in RAM, for tests --------------------------------------------------------------------------------

#[cfg(test)]
pub use memory::Memory;

#[cfg(test)]
mod memory {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use super::*;
    use crate::secure_core::crypto::{p256_seal, random_bytes};

    struct Key {
        id: String,
        label: String,
        code: String,
        revoked: bool,
        device: Option<String>,
        pc: Option<String>,
        last: Option<i64>,
        other: u32,
    }
    #[derive(Default)]
    struct Tpl {
        seller: String,
        versions: BTreeMap<u32, [u8; 32]>,
        keys: Vec<Key>,
    }

    /// The server's rules: keys bound to the first PC, a signed lease, signed refusals, and the seller's own signature on every
    /// seller call. `online(false)` makes every call fail like a dead network.
    pub struct Memory {
        server: SigningKey,
        state: Mutex<BTreeMap<String, Tpl>>,
        online: AtomicBool,
        /// A renewal answers with a key file that is not a key file (a hostile or broken server).
        junk: AtomicBool,
        /// Seconds a lease lasts.
        pub lease: i64,
    }

    impl Memory {
        pub fn new() -> Self {
            Memory { server: SigningKey::from_bytes(&[0x51; 32]), state: Mutex::new(BTreeMap::new()), online: AtomicBool::new(true), junk: AtomicBool::new(false), lease: 7 * 86_400 }
        }
        pub fn public(&self) -> [u8; 32] {
            ed::public_of(&self.server)
        }
        /// The config a test gives `keyservice::set_config_for_test` so the gate trusts this server.
        pub fn config(&self) -> Config {
            Config { url: "http://127.0.0.1:1".into(), server_key: self.public() }
        }
        pub fn online(&self, on: bool) {
            self.online.store(on, Ordering::SeqCst);
        }
        pub fn junk_key_file(&self, on: bool) {
            self.junk.store(on, Ordering::SeqCst);
        }
        fn up(&self) -> Result<(), KeyErr> {
            if self.online.load(Ordering::SeqCst) { Ok(()) } else { Err(KeyErr::Offline("Could not reach the key server.".into())) }
        }
        fn said(code: &str, say: &str) -> KeyErr {
            KeyErr::Said { code: code.into(), say: say.into() }
        }
        fn lease(&self, ref_: &str, key: &str, device: &str, nonce: &str) -> (String, String) {
            let issued = lock::now();
            let text = format!("ref: {ref_}\nkey: {key}\ndevice: {device}\nissued: {issued}\nuntil: {}\nnonce: {nonce}", issued + self.lease);
            let sig = b64(&ed::sign(&self.server, lock::D_LEASE, text.as_bytes()));
            (text, sig)
        }
        fn wrap(ref_: &str, version: u32, key: &[u8; 32], device_pub: &[u8]) -> String {
            let (enc, ct) = p256_seal(device_pub, format!("pm/potato-template-key/v1\n{ref_}\n{version}").as_bytes(), key);
            b64(&[enc, ct].concat())
        }
        /// A seller call: only the key that published the template may touch it.
        fn mine<'a>(&self, st: &'a mut BTreeMap<String, Tpl>, seller: &SigningKey, ref_: &str) -> Result<&'a mut Tpl, KeyErr> {
            let key = b64(&ed::public_of(seller));
            st.get_mut(ref_).filter(|t| t.seller == key).ok_or_else(|| Self::said("unknown_template", "This template was not published from this seller key."))
        }
    }

    impl KeyService for Memory {
        fn publish(&self, seller: &SigningKey, id: &str, version: u32, content_key: &[u8; 32]) -> Result<String, KeyErr> {
            self.up()?;
            let key = b64(&ed::public_of(seller));
            let r = lock::template_ref(id, &key);
            let mut st = self.state.lock().unwrap();
            let t = st.entry(r.clone()).or_insert_with(|| Tpl { seller: key, ..Tpl::default() });
            if t.versions.contains_key(&version) {
                return Err(Self::said("version_exists", "This version is already published. Raise the version number of the template first."));
            }
            t.versions.insert(version, *content_key);
            Ok(r)
        }

        fn new_key(&self, seller: &SigningKey, ref_: &str, label: &str) -> Result<NewKey, KeyErr> {
            self.up()?;
            let mut st = self.state.lock().unwrap();
            let t = self.mine(&mut st, seller, ref_)?;
            let id = lock::hex(&random_bytes::<6>());
            let code = format!("POTATO-{}-{}-{}", lock::hex(&random_bytes::<2>()).to_uppercase(), lock::hex(&random_bytes::<2>()).to_uppercase(), lock::hex(&random_bytes::<2>()).to_uppercase());
            t.keys.push(Key { id: id.clone(), label: label.into(), code: code.clone(), revoked: false, device: None, pc: None, last: None, other: 0 });
            Ok(NewKey { key_id: id, code })
        }

        fn list_keys(&self, seller: &SigningKey, ref_: &str) -> Result<Vec<KeyRow>, KeyErr> {
            self.up()?;
            let mut st = self.state.lock().unwrap();
            let t = self.mine(&mut st, seller, ref_)?;
            Ok(t
                .keys
                .iter()
                .map(|k| KeyRow { key_id: k.id.clone(), label: k.label.clone(), state: if k.revoked { "revoked" } else if k.device.is_some() { "in use" } else { "unused" }.into(), pc: k.pc.clone(), last_check: k.last, other_tries: k.other })
                .collect())
        }

        fn revoke(&self, seller: &SigningKey, ref_: &str, key_id: &str) -> Result<(), KeyErr> {
            self.up()?;
            let mut st = self.state.lock().unwrap();
            let t = self.mine(&mut st, seller, ref_)?;
            t.keys.iter_mut().find(|k| k.id == key_id).ok_or_else(|| Self::said("unknown_key", "There is no such key."))?.revoked = true;
            Ok(())
        }

        fn reset(&self, seller: &SigningKey, ref_: &str, key_id: &str) -> Result<(), KeyErr> {
            self.up()?;
            let mut st = self.state.lock().unwrap();
            let t = self.mine(&mut st, seller, ref_)?;
            let k = t.keys.iter_mut().find(|k| k.id == key_id).ok_or_else(|| Self::said("unknown_key", "There is no such key."))?;
            (k.device, k.pc, k.other) = (None, None, 0);
            Ok(())
        }

        fn unlock(&self, q: &UnlockReq) -> Result<Granted, KeyErr> {
            self.up()?;
            let mut st = self.state.lock().unwrap();
            let t = st.get_mut(q.ref_).ok_or_else(|| Self::said("wrong_code", "That key is not right."))?;
            let content = *t.versions.get(&q.version).ok_or_else(|| Self::said("no_version", "This version of the template was not published."))?;
            let k = t.keys.iter_mut().find(|k| k.code == q.code.to_uppercase()).ok_or_else(|| Self::said("wrong_code", "That key is not right."))?;
            if k.revoked {
                return Err(Self::said("revoked", "The seller turned off this key."));
            }
            let device = lock::device_hash(&q.device_pub);
            if k.device.as_ref().is_some_and(|d| *d != device) {
                k.other += 1;
                return Err(Self::said("used_elsewhere", "This key is already used on another PC."));
            }
            if k.device.is_none() {
                k.device = Some(device.clone());
                k.pc = Some(format!("PC-{}", lock::hex(&random_bytes::<2>()).to_uppercase()));
            }
            k.last = Some(lock::now());
            let (lease_text, lease_sig) = self.lease(q.ref_, &k.id, &device, &q.nonce);
            Ok(Granted { key_id: k.id.clone(), lease_text, lease_sig, wrapped: Some(Self::wrap(q.ref_, q.version, &content, &q.device_pub)) })
        }

        fn renew(&self, q: &RenewReq) -> Result<Granted, KeyErr> {
            self.up()?;
            let mut st = self.state.lock().unwrap();
            let t = st.get_mut(q.ref_).ok_or_else(|| KeyErr::Offline("The key server does not know this key.".into()))?;
            let content = t.versions.get(&q.version).copied();
            let k = t.keys.iter_mut().find(|k| k.id == q.key_id).ok_or_else(|| KeyErr::Offline("The key server does not know this key.".into()))?;
            let sign = |why: &str, me: &Memory| {
                let text = format!("ref: {}\nkey: {}\nnonce: {}\nrefused: {why}", q.ref_, q.key_id, q.nonce);
                (text.clone(), b64(&ed::sign(&me.server, lock::D_REFUSAL, text.as_bytes())))
            };
            let device = lock::device_hash(&q.device_pub);
            let refused = if k.revoked { Some("revoked") } else if k.device.as_deref() != Some(device.as_str()) { Some("moved") } else { None };
            if let Some(why) = refused {
                // The same checks the real client makes on a signed refusal.
                let (text, sig) = sign(why, self);
                let r = check_refusal(&text, &sig, q.ref_, q.key_id, &q.nonce, &self.public())?;
                return Err(KeyErr::Refused(r.why));
            }
            k.last = Some(lock::now());
            let (lease_text, lease_sig) = self.lease(q.ref_, &k.id, &device, &q.nonce);
            Ok(Granted { key_id: k.id.clone(), lease_text, lease_sig, wrapped: if self.junk.load(Ordering::SeqCst) { Some("bad
key".into()) } else { content.map(|c| Self::wrap(q.ref_, q.version, &c, &q.device_pub)) } })
        }
    }
}

//! Device keys for the PC link, kept in the OS credential store.

use super::crypto::{b64, new_signing_key, unb64_32, SigningKey};
use crate::secrets::SecretBackend;
use std::sync::Arc;

#[derive(Clone)]
pub struct KeyStore {
    backend: Arc<dyn SecretBackend>,
    prefix: String,
}

impl std::fmt::Debug for KeyStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeyStore({})", self.prefix)
    }
}

struct Global;

impl SecretBackend for Global {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        crate::secrets::backend().get(name)
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        crate::secrets::backend().set(name, value)
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        crate::secrets::backend().delete(name)
    }
    fn label(&self) -> &'static str {
        crate::secrets::backend().label()
    }
    fn available(&self) -> bool {
        crate::secrets::backend().available()
    }
}

impl KeyStore {
    pub fn app() -> Self {
        let profile = crate::app_paths::profile().unwrap_or_else(|| "default".into());
        Self { backend: Arc::new(Global), prefix: format!("pc-link/{profile}/") }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn with_backend(backend: Arc<dyn SecretBackend>, prefix: &str) -> Self {
        Self { backend, prefix: format!("pc-link/{prefix}/") }
    }

    fn name(&self, what: &str) -> String {
        format!("{}{what}", self.prefix)
    }

    fn get32(&self, what: &str) -> Result<Option<[u8; 32]>, String> {
        Ok(self.backend.get(&self.name(what))?.and_then(|v| unb64_32(&v)))
    }

    fn set32(&self, what: &str, value: &[u8; 32]) -> Result<(), String> {
        self.backend.set(&self.name(what), &b64(value))
    }

    fn get_or_make(&self, what: &str, make: impl FnOnce() -> [u8; 32]) -> Result<[u8; 32], String> {
        if let Some(v) = self.get32(what)? {
            return Ok(v);
        }
        let v = make();
        self.set32(what, &v)?;
        self.get32(what)?.filter(|back| back == &v).ok_or_else(|| "the credential store did not keep the key".into())
    }

    pub fn device_sign(&self) -> Result<SigningKey, String> {
        self.get_or_make("device-sign", || new_signing_key().to_bytes()).map(|b| SigningKey::from_bytes(&b))
    }

    /// The seller key of shared helper templates. A key of its own: a public template must never expose the device key.
    pub fn template_seller(&self) -> Result<SigningKey, String> {
        self.get_or_make("template-seller", || new_signing_key().to_bytes()).map(|b| SigningKey::from_bytes(&b))
    }

    /// The buyer secret of locked templates: 32 random bytes, only ever used to derive one device key per template (never shared).
    pub fn template_buyer(&self) -> Result<[u8; 32], String> {
        self.get_or_make("template-buyer", crate::secure_core::crypto::random_bytes::<32>)
    }

    pub fn p2p_node(&self) -> Result<SigningKey, String> {
        self.get_or_make("p2p-node", || new_signing_key().to_bytes()).map(|b| SigningKey::from_bytes(&b))
    }
}

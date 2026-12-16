//! The AI providers an agent in the sandbox can use ("Settings > Potato Bot > Models"). Desktop only, like the rest of Potato Bot: no
//! bridge route, phone route or tool reaches these, because the base URL decides where a key is sent. The key itself is set from the page
//! through the credential-store commands under `potato_relay_key_<id>` and is never returned. Errors are one string, `CODE: plain sentence`.

use crate::potato::key_relay::{self, Probe};
use crate::potato::providers::{self, Input, Provider};

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[tauri::command]
pub async fn potato_providers_list() -> Result<Vec<Provider>, String> {
    providers::load(&crate::potato::live::root()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn potato_providers_add(input: Input) -> Result<Provider, String> {
    providers::add(&crate::potato::live::root(), &input, now_ms()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn potato_providers_update(id: String, input: Input) -> Result<Provider, String> {
    let delete = |name: &str| {
        let _ = crate::secrets::SecretBackend::delete(crate::secrets::backend(), name);
    };
    providers::update(&crate::potato::live::root(), &id, &input, &delete).map_err(|e| e.to_string())
}

/// Removes the provider and its key. An agent that used it is told to pick another the next time it runs.
#[tauri::command]
pub async fn potato_providers_remove(id: String) -> Result<(), String> {
    let delete = |name: &str| {
        let _ = crate::secrets::SecretBackend::delete(crate::secrets::backend(), name);
    };
    providers::remove(&crate::potato::live::root(), &id, &delete).map_err(|e| e.to_string())
}

/// One cheap call with the saved key. The answer is a few fixed words: never the provider's own text.
#[tauri::command]
pub async fn potato_providers_test(id: String) -> Result<Probe, String> {
    tauri::async_runtime::spawn_blocking(move || key_relay::global().probe(&id)).await.map_err(|e| format!("INTERNAL: {e}"))
}

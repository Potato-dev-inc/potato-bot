//! Tauri commands of helper templates (Labs switch `potato_templates_enabled`, which needs Workflows). Desktop only: the person at
//! this computer opens, fits and installs a template, and shares one. A template file, a link and a code are data until the person
//! has seen every step; the link fetch happens here (https only, public addresses, hash checked before it is read), never inside
//! the engine, so the engine's tests open no connection.

use serde_json::Value;

use crate::keys::KeyStore;
use crate::potato::live;
use crate::potato::service::Service;
use crate::potato::store::StoreError;
use crate::potato::template::fetch;
use crate::potato::template::keyservice::{self, KeyService};
use std::path::Path;
use std::sync::Arc;

fn text(error: StoreError) -> String {
    error.to_string()
}

fn service() -> Result<Arc<Service>, String> {
    live::service().ok_or_else(|| "POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.".to_string())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce(Arc<Service>) -> Result<T, StoreError> + Send + 'static) -> Result<T, String> {
    let svc = service()?;
    tauri::async_runtime::spawn_blocking(move || f(svc).map_err(text)).await.map_err(|e| format!("INTERNAL: {e}"))?
}

fn invalid(m: impl Into<String>) -> StoreError {
    StoreError::new("POTATO_TEMPLATE_INVALID", m)
}

/// The key server this build trusts (the app's own list, never a pack's), or a plain refusal.
fn key_service() -> Result<Arc<dyn KeyService>, StoreError> {
    keyservice::current().ok_or_else(|| invalid("Locking needs a key server. Not set up yet."))
}

fn seller_key() -> Result<crate::keys::SigningKey, StoreError> {
    KeyStore::app().template_seller().map_err(|e| invalid(format!("The seller key could not be opened: {e}")))
}

/// The seller's review copy of a helper: cleaned files and the lines that may still hold something private.
#[tauri::command]
pub async fn potato_template_export_draft(bot: String, seller: String) -> Result<Value, String> {
    blocking(move |s| s.template_export_draft(&bot, &seller)).await
}

#[tauri::command]
pub async fn potato_template_export_edit(id: String, path: String, text: String) -> Result<Value, String> {
    blocking(move |s| s.template_export_edit(&id, &path, &text)).await
}

/// Signs, packs and (with `path`, picked in the Save dialog) saves the file. `ok`: the keys of the suspects marked "This is fine".
/// `read`: the paths of every file the seller has read in full.
#[tauri::command]
pub async fn potato_template_export_pack(id: String, ok: Vec<String>, read: Vec<String>, link: Option<String>, path: Option<String>, locked: Option<bool>) -> Result<Value, String> {
    blocking(move |s| {
        let key = KeyStore::app().template_seller().map_err(|e| invalid(format!("The seller key could not be opened: {e}")))?;
        let mut done = if locked == Some(true) {
            let ks = key_service()?;
            s.template_export_locked(&*ks, &id, &ok, &read, &key, link.as_deref())?
        } else {
            s.template_export_pack(&id, &ok, &read, &key, link.as_deref())?
        };
        if let Some(p) = path.filter(|p| !p.trim().is_empty()) {
            let pack = done.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
            std::fs::write(Path::new(&p), pack).map_err(|e| invalid(format!("The file could not be saved: {e}")))?;
            done["path"] = Value::String(p);
        }
        if let Some(o) = done.as_object_mut() {
            o.remove("text");
        }
        Ok(done)
    })
    .await
}

/// Opens a template from a file (`path`), a link or a code (`link`), or a file together with its code. Nothing is made.
#[tauri::command]
pub async fn potato_template_open(path: Option<String>, link: Option<String>) -> Result<Value, String> {
    // Off means no network at all, not even a fetch that is thrown away afterwards.
    if !crate::potato::labs::templates_on() {
        return Err("POTATO_TEMPLATES_OFF: Turn on Templates (and Workflows) in Labs first.".into());
    }
    blocking(move |s| {
        let parsed = link.as_deref().filter(|l| !l.trim().is_empty()).map(fetch::parse_link).transpose().map_err(invalid)?;
        let (pack, hash) = match (path.as_deref().filter(|p| !p.trim().is_empty()), parsed) {
            (Some(p), l) => {
                let hash = l.map(|l| l.hash);
                (fetch::read_file(Path::new(p), hash.as_deref()).map_err(invalid)?, hash)
            }
            (None, Some(l)) if l.url.is_some() => (fetch::fetch(&l).map_err(invalid)?, Some(l.hash)),
            (None, Some(_)) => return Err(invalid("A code needs its file too. Open the file the seller sent you, then paste the code.")),
            (None, None) => return Err(invalid("Pick a file or paste a link.")),
        };
        s.template_open_text(&pack, hash.as_deref())
    })
    .await
}

/// Asks a helper to fit the opened template to the person's wish. Returns at once; poll `potato_template_changes`.
#[tauri::command]
pub async fn potato_template_adapt(incoming: u32, bot: String, wish: String) -> Result<(), String> {
    blocking(move |s| s.template_adapt(incoming, &bot, &wish)).await
}

/// The list of changes (worked out by the app), the preview of what would be installed and how the adapt turn is going.
#[tauri::command]
pub async fn potato_template_changes(incoming: u32) -> Result<Value, String> {
    blocking(move |s| s.template_changes(incoming)).await
}

#[tauri::command]
pub async fn potato_template_keep_original(incoming: u32) -> Result<(), String> {
    blocking(move |s| s.template_keep_original(incoming)).await
}

/// Fills a NEW helper (made by the caller just before) from the template. `seen_hash` is the hash the person looked at.
#[tauri::command]
pub async fn potato_template_install(incoming: u32, use_adapted: bool, seen_hash: String, yes: Vec<String>, bot: String) -> Result<Value, String> {
    blocking(move |s| s.template_install(incoming, use_adapted, &seen_hash, &yes, &bot)).await
}

/// Whether this build can lock and unlock (the Labs switch is on and a key server is set up).
#[tauri::command]
pub async fn potato_template_locks_ready() -> Result<bool, String> {
    blocking(|s| Ok(s.template_locks_ready())).await
}

/// A locked pack that was opened: the key goes to the key server, and the unlocked template comes back as a normal preview.
#[tauri::command]
pub async fn potato_template_unlock(incoming: u32, code: String) -> Result<Value, String> {
    blocking(move |s| {
        let ks = key_service()?;
        s.template_unlock(&*ks, incoming, &code)
    })
    .await
}

/// The locked templates published from this helper (for the "Keys" button).
#[tauri::command]
pub async fn potato_template_published(bot: String) -> Result<Value, String> {
    blocking(move |s| s.template_published(&bot)).await
}

#[tauri::command]
pub async fn potato_template_keys(template_ref: String) -> Result<Value, String> {
    blocking(move |s| s.template_keys(&*key_service()?, &seller_key()?, &template_ref)).await
}

/// Makes a key; the code comes back once and is not kept.
#[tauri::command]
pub async fn potato_template_key_new(template_ref: String, label: String) -> Result<Value, String> {
    blocking(move |s| s.template_key_new(&*key_service()?, &seller_key()?, &template_ref, &label)).await
}

#[tauri::command]
pub async fn potato_template_key_revoke(template_ref: String, key_id: String) -> Result<(), String> {
    blocking(move |s| s.template_key_revoke(&*key_service()?, &seller_key()?, &template_ref, &key_id)).await
}

#[tauri::command]
pub async fn potato_template_key_reset(template_ref: String, key_id: String) -> Result<(), String> {
    blocking(move |s| s.template_key_reset(&*key_service()?, &seller_key()?, &template_ref, &key_id)).await
}

/// What a locked helper's page shows (`null` when it did not come from a lock). Reads files only.
#[tauri::command]
pub async fn potato_template_lock_status(bot: String) -> Result<Value, String> {
    blocking(move |s| s.template_lock_status(&bot)).await
}

/// "Check now": asks the key server about this helper's key.
#[tauri::command]
pub async fn potato_template_lock_check(bot: String) -> Result<Value, String> {
    blocking(move |s| s.template_lock_check(&*key_service()?, &bot)).await
}

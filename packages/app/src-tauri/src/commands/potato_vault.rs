//! Tauri commands of the Vault (Settings > Vault) and its two uses on a card. Desktop only, like the rest of Potato Bot.
//! Errors are one string, `CODE: plain sentence`. The store is `potato::vault`; secrets live in the OS credential store only.
//!
//! Which commands return a secret: `vault_reveal` (a deliberate Show click) and nothing else. `vault_copy` puts one on the
//! clipboard from Rust and clears it after 30 seconds if it is still there; the page never holds it. The list returns metadata only.

use std::collections::HashMap;

use serde::Serialize;

use crate::potato::live;
use crate::potato::service::{AnswerOutcome, SavedLogin};
use crate::potato::store::StoreError;
use crate::potato::vault::{self, Approval, Input, Item, Use};
use crate::secrets;

const NOT_READY: &str = "POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.";
const CLEAR_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultList {
    pub items: Vec<Item>,
    pub approvals: Vec<Approval>,
    pub uses: Vec<Use>,
    /// Bot id to its name.
    pub bots: HashMap<String, String>,
    /// Whether the OS credential store works. When it does not, nothing can be saved.
    pub secure: bool,
    pub label: String,
    /// The two hard switches (see `vault::VAULT_PAYMENTS_ENABLED`): false while they wait for the safer bot computer.
    pub payments_enabled: bool,
    pub auto_signin_enabled: bool,
}

fn service() -> Result<std::sync::Arc<crate::potato::service::Service>, String> {
    live::service().ok_or_else(|| NOT_READY.to_string())
}

fn text(e: StoreError) -> String {
    e.to_string()
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| format!("INTERNAL: {e}"))?
}

#[tauri::command]
pub async fn vault_list() -> Result<VaultList, String> {
    let service = service()?;
    blocking(move || {
        let file = vault::load_checked(service.root()).map_err(text)?;
        let b = secrets::backend();
        Ok(VaultList { items: file.items, approvals: file.approvals, uses: file.uses, bots: service.vault_bot_names(), secure: b.available(), label: b.label().to_string(), payments_enabled: service.vault_switches().0, auto_signin_enabled: service.vault_switches().1 })
    })
    .await
}

/// Saves a new item or changes one. Secret parts left out of an edit stay as they were.
#[tauri::command]
pub async fn vault_save(mut input: Input) -> Result<Item, String> {
    let service = service()?;
    input.auto_sign_in &= service.vault_switches().1;
    blocking(move || vault::save_item(service.root(), secrets::backend(), input, chrono::Utc::now().timestamp_millis()).map_err(text)).await
}

/// Deletes the item and its secrets from the credential store.
#[tauri::command]
pub async fn vault_delete(id: String) -> Result<(), String> {
    let service = service()?;
    blocking(move || vault::delete_item(service.root(), secrets::backend(), &id).map_err(text)).await
}

/// The one command that returns a secret: the Show button. `part`: `password`, `number`, `cvc` or `note`.
#[tauri::command]
pub async fn vault_reveal(id: String, part: String) -> Result<String, String> {
    let service = service()?;
    blocking(move || vault::reveal(service.root(), secrets::backend(), &id, &part).map_err(text)).await
}

/// Copy: the secret goes to the clipboard from here and the page never holds it. After 30 seconds the clipboard is emptied if it
/// still holds that text.
#[tauri::command]
pub async fn vault_copy(id: String, part: String) -> Result<(), String> {
    let service = service()?;
    blocking(move || {
        let value = vault::reveal(service.root(), secrets::backend(), &id, &part).map_err(text)?;
        let mut clipboard = arboard::Clipboard::new().map_err(|_| "VAULT_CLIPBOARD: The clipboard is not available.".to_string())?;
        let set = clipboard.set();
        // Kept out of Windows clipboard history and cloud sync, which would outlive the 30 seconds below.
        #[cfg(windows)]
        let set = {
            use arboard::SetExtWindows;
            set.exclude_from_history().exclude_from_cloud()
        };
        set.text(value.clone()).map_err(|_| "VAULT_CLIPBOARD: The clipboard is not available.".to_string())?;
        std::thread::spawn(move || {
            std::thread::sleep(CLEAR_AFTER);
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                if clipboard.get_text().is_ok_and(|now| now == value) {
                    let _ = clipboard.clear();
                }
            }
        });
        Ok(())
    })
    .await
}

/// "Let bots sign in here without asking" on one login.
#[tauri::command]
pub async fn vault_set_auto(id: String, on: bool) -> Result<(), String> {
    let service = service()?;
    if on && !service.vault_switches().1 {
        return Err("Signing in without asking is not available yet.".to_string());
    }
    blocking(move || vault::set_auto(service.root(), &id, on).map_err(text)).await
}

/// Remove access: this bot may no longer use that identity without asking.
#[tauri::command]
pub async fn vault_revoke(bot_id: String, item_id: String) -> Result<(), String> {
    let service = service()?;
    blocking(move || vault::revoke(service.root(), &bot_id, &item_id).map_err(text)).await
}

/// Saved logins for the site of an open sign-in card.
#[tauri::command]
pub async fn potato_vault_login_matches(bot_id: String, card_id: String) -> Result<Vec<SavedLogin>, String> {
    let service = service()?;
    blocking(move || service.vault_login_matches(&bot_id, &card_id).map_err(text)).await
}

/// "Use saved login": takes the bot, the card and the item; never a user name or a password.
#[tauri::command]
pub async fn potato_vault_use_login(bot_id: String, card_id: String, item_id: String) -> Result<AnswerOutcome, String> {
    let service = service()?;
    blocking(move || service.use_saved_login(&bot_id, &card_id, &item_id).map_err(text)).await
}

/// "Fill and pay" on a payment card, with the saved card the owner picked.
#[tauri::command]
pub async fn potato_vault_fill_payment(bot_id: String, card_id: String, item_id: String) -> Result<AnswerOutcome, String> {
    let service = service()?;
    blocking(move || service.fill_payment(&bot_id, &card_id, &item_id).map_err(text)).await
}

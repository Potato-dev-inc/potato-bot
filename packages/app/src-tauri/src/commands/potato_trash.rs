//! Tauri commands of Recently deleted (UX-2): the list of what was deleted in the last 7 days, and "Bring back".
//! Desktop only, like the rest of Potato Bot. Errors are one string, `CODE: plain sentence`. The store is
//! `potato::trash`; the purge runs by itself (the routines tick), not from here.

use crate::potato::live;
use crate::potato::trash::{self, Item};

fn root() -> Result<std::path::PathBuf, String> {
    live::service().map(|s| s.root().to_path_buf()).ok_or_else(|| "POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.".to_string())
}

/// What was deleted in the last 7 days, newest first.
#[tauri::command]
pub async fn potato_trash_list() -> Result<Vec<Item>, String> {
    let root = root()?;
    tauri::async_runtime::spawn_blocking(move || trash::list(&root).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("INTERNAL: {e}"))?
}

/// Puts one deleted item back as it was (a note, a routine or a whole bot with its memory and routines).
#[tauri::command]
pub async fn potato_trash_restore(id: String) -> Result<(), String> {
    let root = root()?;
    tauri::async_runtime::spawn_blocking(move || trash::restore(&root, &id).map(|_| ()).map_err(|e| e.to_string()))
        .await
        .map_err(|e| format!("INTERNAL: {e}"))?
}

/// "Delete now": removes one item from Recently deleted for good. A deleted bot's keys in the OS store go too, unless the
/// bot is back in the list or still has another copy in Recently deleted.
#[tauri::command]
pub async fn potato_trash_delete_now(id: String) -> Result<(), String> {
    let root = root()?;
    tauri::async_runtime::spawn_blocking(move || {
        let keys = trash::bot_secret_names(&root, &id);
        let item = trash::delete_now(&root, &id).map_err(|e| e.to_string())?;
        // The keys stay while the bot is back in the list or another copy of it is still in Recently deleted.
        let in_use = crate::potato::store::load_bots(&root).map(|b| b.iter().any(|x| x.id == item.bot)).unwrap_or(true)
            || trash::list(&root).map(|l| l.iter().any(|i| i.kind == "bot" && i.bot == item.bot)).unwrap_or(true);
        if item.kind == "bot" && !in_use {
            if let Some(s) = live::service() {
                s.forget_keys(&keys);
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("INTERNAL: {e}"))?
}

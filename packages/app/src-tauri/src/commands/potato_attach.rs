//! The Potato Bot send with attached files (its own file, so the main command file stays as it is). Desktop only,
//! like the other Potato commands: the files are saved in the bot's own folder (and copied into its computer when that is
//! running), and the brain gets one text message, with the pictures beside it.
//! Errors are one string, `CODE: plain sentence`.

use crate::potato::attachments::{self, Incoming};
use crate::potato::live;
use crate::potato::service::SendOutcome;
use crate::potato::store::{self, StoreError};

fn failed(error: StoreError) -> String {
    error.to_string()
}

/// One message with files. The files are checked and saved first (none is kept when one is refused), then the
/// message goes out like any other send. A send that fails removes the files again.
#[tauri::command]
pub async fn potato_send_files(bot_id: String, text: String, files: Vec<Incoming>) -> Result<SendOutcome, String> {
    let service = live::service().ok_or_else(|| "POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let root = service.root().to_path_buf();
        let known = store::load_bots(&root).map_err(failed)?.iter().any(|b| b.id == bot_id);
        if !known {
            return Err("POTATO_BOT_NOT_FOUND: No bot has that name.".to_string());
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        // A running computer gets a copy of each file; a stopped one is left stopped, and a failed copy never stops the send.
        let computer = attachments::running_computer(&service, &bot_id);
        let prepared = attachments::prepare(&root, &bot_id, &text, &files, stamp, computer.as_deref()).map_err(failed)?;
        service.pc_confirm(&bot_id);
        let sent = service.send_with_files(&bot_id, &prepared);
        if sent.is_err() {
            attachments::forget(&root, &bot_id, &prepared.saved);
        }
        sent.map_err(failed)
    })
    .await
    .map_err(|e| format!("INTERNAL: {e}"))?
}

// ---- files dropped from Windows onto the chat box ---------------------------------------------
// The window keeps Tauri's drag-and-drop handler on (computer mode needs the dropped paths), and then the page gets no
// HTML drop event at all. So the app notes the paths of each drop here, and the page may read exactly those files.

static DROPPED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
/// Same cap as the page's (`ATTACH_LIMITS.fileBytes`); a bigger file is not read into memory.
const DROP_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Remembers the files of the latest drop (replacing the earlier ones).
pub fn remember_drop(paths: &[std::path::PathBuf]) {
    if let Ok(mut list) = DROPPED.lock() {
        *list = paths.to_vec();
    }
}

#[derive(serde::Serialize)]
pub struct DroppedFile {
    pub name: String,
    pub data: String,
}

/// One file of the latest drop as base64. Any other path is refused.
#[tauri::command]
pub fn potato_read_dropped(path: String) -> Result<DroppedFile, String> {
    use base64::Engine;
    let wanted = std::path::PathBuf::from(&path);
    // A path is forgotten once read, so page script cannot re-read it later (other files of the drop stay readable).
    let known = DROPPED.lock().map(|mut l| l.iter().position(|p| *p == wanted).map(|i| l.remove(i)).is_some()).unwrap_or(false);
    if !known {
        return Err("DROP_UNKNOWN: That file was not dropped here.".to_string());
    }
    let size = std::fs::metadata(&wanted).map_err(|_| "DROP_UNREADABLE: That file could not be read.".to_string())?.len();
    if size > DROP_MAX_BYTES {
        return Err("DROP_TOO_BIG: That file is too big.".to_string());
    }
    let bytes = std::fs::read(&wanted).map_err(|_| "DROP_UNREADABLE: That file could not be read.".to_string())?;
    let name = wanted.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(DroppedFile { name, data: base64::engine::general_purpose::STANDARD.encode(bytes) })
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn only_dropped_paths_are_read() {
        let dir = std::env::temp_dir().join("potato-drop-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, b"hi").unwrap();
        remember_drop(&[file.clone()]);
        assert_eq!(potato_read_dropped(file.to_string_lossy().into_owned()).unwrap().data, "aGk=");
        // read once only
        assert!(potato_read_dropped(file.to_string_lossy().into_owned()).is_err());
        assert!(potato_read_dropped(dir.join("b.txt").to_string_lossy().into_owned()).is_err());
    }
}

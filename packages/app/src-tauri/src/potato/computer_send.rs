//! Sends files the person picked on this PC into the bot's computer, into `/home/pm/Uploads` (`potato_computer_send_files`).
//!
//! Only the files the person picked are read: folders, missing paths and files over 4 GiB are refused before anything is copied.
//! The name in the computer is the PC file's base name, cleaned here; the script in the computer adds ` (2)` when the name is taken
//! and checks the size. Files go one at a time, in order, and one failure does not stop the others. Progress goes to `on_progress`,
//! at most about ten times a second per file.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::sandbox::Sandbox;

/// The biggest file that is sent (4 GiB).
pub const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// The longest sandbox-side name, in bytes.
pub const MAX_NAME_BYTES: usize = 200;
/// Progress is sent at most this often for one file.
pub const PROGRESS_EVERY: Duration = Duration::from_millis(100);

#[derive(Serialize, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub sent: Vec<Sent>,
    pub failed: Vec<Failed>,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// The cleaned name of the PC file.
    pub name: String,
    /// Where it landed in the computer (it can carry a ` (2)` the PC name does not).
    pub sandbox_path: String,
    pub bytes: u64,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Failed {
    pub name: String,
    pub reason: String,
}

/// One progress report, as the event `potato://computer-send-progress` carries it.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub name: String,
    pub sent: u64,
    pub total: u64,
}

/// Turns a PC file name into a safe name in the computer: no `/` or control characters (NUL included), no leading `-`,
/// trimmed, never `.` or `..` or empty, at most `MAX_NAME_BYTES` bytes.
pub fn clean_name(raw: &str) -> String {
    let mut name: String = raw.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).collect();
    name = name.trim().to_string();
    while name.starts_with('-') {
        name.replace_range(0..1, "_");
    }
    if name.is_empty() || name == "." || name == ".." {
        return "file".to_string();
    }
    while name.len() > MAX_NAME_BYTES {
        name.pop();
    }
    name
}

/// The size limit: a file of `len` bytes may be sent.
pub fn check_size(len: u64) -> Result<(), String> {
    if len > MAX_BYTES {
        return Err("This file is bigger than 4 GiB, so it cannot be sent.".to_string());
    }
    Ok(())
}

/// What may be sent from `src`: its cleaned name and size. Refuses anything that is not one regular file that exists.
pub fn check_source(src: &Path) -> Result<(String, u64), String> {
    if !src.is_absolute() {
        return Err("Pick a file on this PC.".to_string());
    }
    let meta = std::fs::metadata(src).map_err(|_| "That file could not be found.".to_string())?;
    if !meta.is_file() {
        return Err("Pick a single file. To send a folder, zip it first.".to_string());
    }
    check_size(meta.len())?;
    let raw = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok((clean_name(&raw), meta.len()))
}

/// Lets a progress report through at most once per `PROGRESS_EVERY`.
#[derive(Default)]
pub struct Throttle(Option<Instant>);

impl Throttle {
    pub fn due(&mut self, now: Instant) -> bool {
        match self.0 {
            Some(last) if now.saturating_duration_since(last) < PROGRESS_EVERY => false,
            _ => {
                self.0 = Some(now);
                true
            }
        }
    }
}

/// Sends each path in order. A file that cannot be sent is listed as failed and the next one still goes.
pub fn send_all(sandbox: &dyn Sandbox, paths: &[String], on_progress: &mut dyn FnMut(Progress)) -> SendResult {
    let mut result = SendResult::default();
    for path in paths {
        let src = Path::new(path);
        let (name, size) = match check_source(src) {
            Ok(checked) => checked,
            Err(reason) => {
                let label = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
                result.failed.push(Failed { name: label, reason });
                continue;
            }
        };
        let mut throttle = Throttle::default();
        let mut on_sent = |sent: u64| {
            if throttle.due(Instant::now()) {
                on_progress(Progress { name: name.clone(), sent, total: size });
            }
        };
        match sandbox.copy_in(src, &name, size, &mut on_sent) {
            Ok(sandbox_path) => {
                on_progress(Progress { name: name.clone(), sent: size, total: size });
                result.sent.push(Sent { name, sandbox_path, bytes: size });
            }
            Err(error) => result.failed.push(Failed { name, reason: error.message }),
        }
    }
    result
}

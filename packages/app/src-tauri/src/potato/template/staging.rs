//! Where template files wait: `<root>/templates/outgoing/<id>/` (the seller's review) and `<root>/templates/incoming/<n>/original|adapted/`
//! (an import). Folder names are made here (`n` counts up), never taken from a pack; file names inside are checked paths, written
//! only below the staging folder. Staging is never run from. Incoming folders older than 7 days are pruned.
use std::path::{Path, PathBuf};

use super::pack::path_ok;
use super::Files;

const KEEP_SECS: u64 = 7 * 86400;
pub const MAX_INCOMING: u32 = 20;

fn base(root: &Path) -> PathBuf {
    root.join("templates")
}

pub fn outgoing_dir(root: &Path, id: &str) -> Option<PathBuf> {
    super::helper::id_ok(id).then(|| base(root).join("outgoing").join(id))
}

/// `incoming/<n>` for a number made by `new_incoming`.
pub fn incoming_dir(root: &Path, n: u32) -> PathBuf {
    base(root).join("incoming").join(n.to_string())
}

/// Writes files below `dir` (made fresh). Every path is checked again here, so nothing can leave the folder.
pub fn write_files(dir: &Path, files: &Files) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(dir);
    for (p, t) in files {
        if !path_ok(p) {
            return Err("A file name is not allowed.".into());
        }
        let target = dir.join(p);
        std::fs::create_dir_all(target.parent().unwrap_or(dir)).map_err(|e| e.to_string())?;
        std::fs::write(&target, t).map_err(|e| format!("could not save a file: {e}"))?;
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())
}

/// Reads back what `write_files` wrote (plain files only, nothing followed).
pub fn read_files(dir: &Path) -> Result<Files, String> {
    fn walk(root: &Path, at: &Path, out: &mut Files) -> Result<(), String> {
        for e in std::fs::read_dir(at).map_err(|e| e.to_string())?.flatten() {
            let path = e.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                return Err("A link was found in the template folder.".into());
            }
            if meta.is_dir() {
                walk(root, &path, out)?;
            } else {
                let rel = path.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
                if !path_ok(&rel) || meta.len() > super::pack::MAX_FILE as u64 {
                    return Err("A file in the template folder is not allowed.".into());
                }
                out.insert(rel, std::fs::read_to_string(&path).map_err(|_| "A file is not text.".to_string())?);
            }
        }
        Ok(())
    }
    let mut out = Files::new();
    if dir.exists() {
        walk(dir, dir, &mut out)?;
    }
    Ok(out)
}

/// The next free number; also prunes folders older than 7 days. Refuses when too many are waiting.
pub fn new_incoming(root: &Path) -> Result<u32, String> {
    let dir = base(root).join("incoming");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut max = 0u32;
    let mut live = 0u32;
    for e in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        let Some(n) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > KEEP_SECS);
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        } else {
            live += 1;
            max = max.max(n);
        }
    }
    if live >= MAX_INCOMING {
        return Err("Too many opened templates are waiting. Install or delete some first.".into());
    }
    Ok(max + 1)
}

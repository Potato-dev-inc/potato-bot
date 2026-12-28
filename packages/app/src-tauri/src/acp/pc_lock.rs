//! The lock on an agent on this PC: a settings folder of ours, written fresh before every start and checked, that switches its own tools
//! off. It is below `<app data>/potato`, never in the agent's working folder, and nothing of the person's own settings is read or touched.

use std::path::{Path, PathBuf};

use super::brains::PcLock;
use super::config::AgentConfig;

pub const DIR: &str = "agent-config";

/// A path below the lock's folder, and the file's exact text.
pub type Files = Vec<(&'static str, String)>;

pub fn files(of: &[(&'static str, &str)]) -> Files {
    of.iter().map(|(path, text)| (*path, text.to_string())).collect()
}

/// Writes `files` (the lock's own, or those of a run with tools) into `<base>/agent-config/<agent>/<who>` and points `cfg` at it.
/// Any doubt is an error: the agent is then not started.
pub fn apply(cfg: &mut AgentConfig, lock: &PcLock, files: &Files, base: &Path, agent: &str, who: &str) -> Result<(), String> {
    let dir = dir(base, agent, who);
    write(files, base, &dir).map_err(|_| "Its lock could not be set up.".to_string())?;
    cfg.args.extend([lock.dir_flag.to_string(), dir.to_string_lossy().into_owned()]);
    Ok(())
}

pub fn dir(base: &Path, agent: &str, who: &str) -> PathBuf {
    base.join(DIR).join(agent).join(who)
}

/// The lock is still what was written. The hooks file byte for byte; in the settings file every key of ours, as the program may keep keys
/// of its own there.
pub fn intact(files: &Files, dir: &Path) -> bool {
    files.iter().all(|(path, text)| {
        let Ok(now) = std::fs::read(dir.join(path)) else { return false };
        if now == text.as_bytes() {
            return true;
        }
        let json = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).ok();
        let ours = json(text.as_bytes());
        path.ends_with("settings.json") && ours.as_ref().and_then(|v| v.as_object()).zip(json(&now)).is_some_and(|(ours, now)| ours.iter().all(|(k, v)| now.get(k) == Some(v)))
    })
}

fn write(files: &Files, base: &Path, dir: &Path) -> std::io::Result<()> {
    let bad = || std::io::Error::other("not the folder that was written");
    // A link on the way could put our files, or the clearing before them, into another folder (the person's own settings).
    let mut at: PathBuf = base.to_path_buf();
    for part in dir.strip_prefix(base).map_err(|_| bad())? {
        at.push(part);
        if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(bad());
        }
    }
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    for (path, text) in files {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().ok_or_else(bad)?)?;
        std::fs::write(&file, text)?;
    }
    for (path, text) in files {
        if std::fs::read(dir.join(path))? != text.as_bytes() {
            return Err(bad());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::brains::AGY;

    #[test]
    fn both_files_are_written_fresh_on_every_start_and_a_failed_write_stops_it() {
        let base = std::env::temp_dir().join(format!("pm-pc-lock-{}", uuid::Uuid::new_v4()));
        let lock = &AGY.pc.as_ref().unwrap().lock;
        let dir = base.join(DIR).join("agy").join("nimbus");
        let mut cfg = AgentConfig::default();
        let own = files(lock.files);
        apply(&mut cfg, lock, &own, &base, "agy", "nimbus").unwrap();
        assert_eq!(cfg.args, ["--gemini-dir".to_string(), dir.to_string_lossy().into_owned()]);
        // what they hold is JSON, and the hook's command prints a deny
        let hooks: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("config/hooks.json")).unwrap()).unwrap();
        let command = hooks["potato-lock"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap();
        let said: serde_json::Value = serde_json::from_str(command.strip_prefix("echo ").unwrap()).unwrap();
        assert_eq!(said["decision"], "deny");
        // a busy PC can be slow to start cmd, and a hook that times out refuses nothing
        assert_eq!(hooks["potato-lock"]["PreToolUse"][0]["hooks"][0]["timeout"], 60);
        assert!(serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(dir.join("antigravity-cli/settings.json")).unwrap()).is_ok());
        // checked again before every prompt
        assert!(intact(&own, &dir));
        // a run with tools leaves nothing behind for the next one without
        let mut more = own.clone();
        more.push(("config/mcp_config.json", "{}".into()));
        apply(&mut cfg, lock, &more, &base, "agy", "nimbus").unwrap();
        assert!(dir.join("config/mcp_config.json").exists());
        apply(&mut cfg, lock, &own, &base, "agy", "nimbus").unwrap();
        assert!(!dir.join("config/mcp_config.json").exists());
        let settings = dir.join("antigravity-cli/settings.json");
        let written = std::fs::read_to_string(&settings).unwrap();
        std::fs::write(&settings, written.replacen('{', "{\"theirs\": 1, ", 1)).unwrap();
        assert!(intact(&own, &dir), "a key of the program's own");
        std::fs::write(&settings, written.replace("false", "true")).unwrap();
        assert!(!intact(&own, &dir));
        // tampered and added files are gone at the next start
        std::fs::write(dir.join("config/hooks.json"), "{}").unwrap();
        std::fs::write(dir.join("config/mcp_config.json"), "{}").unwrap();
        apply(&mut AgentConfig::default(), lock, &own, &base, "agy", "nimbus").unwrap();
        assert!(std::fs::read_to_string(dir.join("config/hooks.json")).unwrap().contains("HOOKDENY"));
        assert!(!dir.join("config/mcp_config.json").exists());
        // a folder that cannot be made: no start
        std::fs::remove_dir_all(&base).unwrap();
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join(DIR), "a file in the way").unwrap();
        let mut cfg = AgentConfig::default();
        assert!(apply(&mut cfg, lock, &own, &base, "agy", "nimbus").is_err() && cfg.args.is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}

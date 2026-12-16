//! One click for Claude Desktop: adds the `potato-computer` MCP server to its config file, and the same snippet for
//! other agents. Every other key in the config is kept; a copy is saved first; a file that is not valid JSON is not touched.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use tauri::AppHandle;

pub const SERVER_NAME: &str = "potato-computer";
const BACKUP: &str = "claude_desktop_config.json.bak-potato";

/// The server entry: `command`, then the script, `--info` and the link file.
pub fn server_entry(node: &str, script: &Path, info: &Path) -> Value {
    json!({ "command": node, "args": [script.to_string_lossy(), "--info", info.to_string_lossy()] })
}

pub fn snippet(node: &str, script: &Path, info: &Path) -> Value {
    json!({ "mcpServers": { SERVER_NAME: server_entry(node, script, info) } })
}

/// Merges the entry into the config file at `config` (made if missing). Idempotent.
pub fn merge_into(config: &Path, entry: &Value) -> Result<(), String> {
    let mut root = match std::fs::read_to_string(config) {
        Ok(text) => {
            let value: Value = serde_json::from_str(&text)
                .map_err(|_| "Claude Desktop's settings file is not valid JSON, so Potato Bot left it alone. Fix or remove it, then try again.".to_string())?;
            if !value.is_object() {
                return Err("Claude Desktop's settings file is not what Potato Bot expected, so it left it alone.".into());
            }
            std::fs::write(config.with_file_name(BACKUP), &text).map_err(|e| format!("Could not save a copy of Claude Desktop's settings: {e}"))?;
            value
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Object(Map::new()),
        Err(e) => return Err(format!("Could not read Claude Desktop's settings: {e}")),
    };
    let servers = root.as_object_mut().expect("checked").entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Err("Claude Desktop's settings have an mcpServers entry Potato Bot does not understand, so it left the file alone.".into());
    };
    servers.insert(SERVER_NAME.to_string(), entry.clone());
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    crate::secure_file::write_private(config, &text)
}

fn claude_config() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA").ok_or("Could not find the Windows app data folder.")?;
    Ok(PathBuf::from(appdata).join("Claude").join("claude_desktop_config.json"))
}

/// The bundled script, the bundled node (or plain `node` when there is none), and the link file.
fn parts(app: &AppHandle) -> Result<(String, PathBuf, PathBuf), String> {
    #[cfg(not(test))]
    let installed = super::resource_dirs::installed(app, "potato-computer-mcp", "server.mjs");
    #[cfg(test)]
    let installed: Option<PathBuf> = {
        let _ = app;
        None
    };
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources").join("potato-computer-mcp");
    let dir = installed.or_else(|| Some(dev).filter(|d| d.join("server.mjs").exists())).ok_or("Potato Bot's computer connector is missing from this install.")?;
    let node = super::sidecar::bundled_node().filter(|p| p.exists()).map_or_else(|| "node".to_string(), |p| p.to_string_lossy().into_owned());
    Ok((node, dir.join("server.mjs"), super::computer_agent::link_file()))
}

#[tauri::command]
pub fn potato_computer_agent_setup_json(app: AppHandle) -> Result<Value, String> {
    let (node, script, info) = parts(&app)?;
    Ok(snippet(&node, &script, &info))
}

#[tauri::command]
pub fn potato_computer_connect_claude_desktop(app: AppHandle) -> Result<(), String> {
    let (node, script, info) = parts(&app)?;
    merge_into(&claude_config()?, &server_entry(&node, &script, &info))
}

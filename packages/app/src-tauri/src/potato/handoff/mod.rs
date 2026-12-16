//! Job handoff from other AIs (Labs switch `potato_handoff_enabled`). Another AI, through the small MCP server in
//! `resources/potato-handoff-mcp/`, posts a job to `serve.rs`; it waits on the job card until the owner accepts it, changes it or
//! says no; an accepted job runs as one bot's guest turn (`service/handoff_flow.rs`); the bot's text goes back to the other AI
//! only after the owner let the first one out. Files and limits: `store.rs`. What the owner's choices change: `owner.rs`.
//! No phone route in this version (loopback only).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::labs;
use super::store as pstore;

pub mod owner;
pub mod serve;
pub mod store;
#[cfg(test)]
mod owner_tests;
#[cfg(test)]
mod serve_tests;
#[cfg(test)]
mod store_tests;

/// The link file the MCP server reads: `{ "url" }` only, never a key.
const LINK: &str = "handoff.json";
const SERVER: &str = "potato-handoff";

/// One outside connection (a key per connection). The key itself is never in this view.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandoffConnection {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<i64>,
    pub jobs_today: u32,
}

/// What `potato_handoff_connect` returns, once: the setup text for the outside AI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandoffSetup {
    pub id: String,
    pub name: String,
    /// The MCP config JSON to paste into the other AI's settings. Shown once.
    pub config: String,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The local date `YYYY-MM-DD` of an instant.
pub fn day_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|utc| utc.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()).unwrap_or_default()
}

pub fn link_file(root: &Path) -> PathBuf {
    root.join(LINK)
}

pub fn write_link(root: &Path, base: &str) -> Result<(), String> {
    pstore::write_json(&link_file(root), &json!({ "url": format!("{base}/potato/handoff/v1") }), LINK).map_err(|e| e.to_string())
}

/// The bridge got a port, or the switch was turned: the link file exists only while the switch is on (and once a connection was
/// ever made), so a key is not sent to whatever listens on an old port.
pub fn refresh_link() {
    if cfg!(test) {
        return; // the real app folder
    }
    let root = super::live::root();
    match super::live::bridge_base() {
        Some(base) if labs::handoff_on() && store::conns_path(&root).exists() => {
            if write_link(&root, &base).is_err() {
                tracing::debug!("handoff link file not written");
            }
        }
        _ => drop_link(),
    }
}

/// The app leaves (or the switch is off): no link file.
pub fn drop_link() {
    if !cfg!(test) {
        let _ = std::fs::remove_file(link_file(&super::live::root()));
    }
}

fn gate() -> Result<(), String> {
    if labs::handoff_on() { Ok(()) } else { Err(labs::off_error("handoff")) }
}

fn wire(e: pstore::StoreError) -> String {
    e.to_string()
}

pub fn list_in(root: &Path, now: i64) -> Result<Vec<HandoffConnection>, String> {
    let day = day_of(now);
    let conns = store::list_conns(root).map_err(wire)?;
    Ok(conns.iter().map(|c| HandoffConnection { id: c.id.clone(), name: c.name.clone(), enabled: c.enabled, created_at: c.created_at, last_used_at: c.last_used_at, jobs_today: store::used_today(c, &day) }).collect())
}

/// Makes a connection and its link file. The setup text holds the key; it is not kept anywhere.
pub fn connect_in(root: &Path, base: &str, name: &str, node: &str, script: &Path, now: i64) -> Result<HandoffSetup, String> {
    let name = store::one_line(name);
    if name.is_empty() || name.chars().count() > store::MAX_NAME {
        return Err("POTATO_HANDOFF_BAD: Give the connection a name of 1 to 60 characters.".to_string());
    }
    write_link(root, base)?;
    let (conn, key) = store::add_conn(root, &name, now).map_err(wire)?;
    let config = json!({ "mcpServers": { SERVER: { "command": node, "args": [script.to_string_lossy(), "--info", link_file(root).to_string_lossy()], "env": { "POTATO_HANDOFF_KEY": key } } } });
    Ok(HandoffSetup { id: conn.id, name: conn.name, config: serde_json::to_string_pretty(&config).map_err(|e| e.to_string())? })
}

/// The bundled script and the bundled node (or plain `node` when there is none).
fn parts(app: &tauri::AppHandle) -> Result<(String, PathBuf), String> {
    #[cfg(not(test))]
    let installed = super::resource_dirs::installed(app, "potato-handoff-mcp", "server.mjs");
    #[cfg(test)]
    let installed: Option<PathBuf> = {
        let _ = app;
        None
    };
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources").join("potato-handoff-mcp");
    let dir = installed.or_else(|| Some(dev).filter(|d| d.join("server.mjs").exists())).ok_or("POTATO_HANDOFF_MISSING: Potato Bot's job connector is missing from this install.")?;
    let node = super::sidecar::bundled_node().filter(|p| p.exists()).map_or_else(|| "node".to_string(), |p| p.to_string_lossy().into_owned());
    Ok((node, dir.join("server.mjs")))
}

fn changed() {
    if let Some(service) = super::live::service() {
        service.handoff_changed();
    }
}

fn service() -> Result<std::sync::Arc<super::service::Service>, String> {
    super::live::service().ok_or_else(|| "POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.".to_string())
}

// ---- commands -------------------------------------------------------------------------------------------------------

#[tauri::command]
pub async fn potato_handoff_list() -> Result<Vec<HandoffConnection>, String> {
    gate()?;
    list_in(&super::live::root(), now_ms())
}

#[tauri::command]
pub async fn potato_handoff_connect(app: tauri::AppHandle, name: String) -> Result<HandoffSetup, String> {
    gate()?;
    let (node, script) = parts(&app)?;
    let base = super::live::bridge_base().ok_or("POTATO_NOT_READY: The local server is not ready yet. Try again in a moment.")?;
    let setup = connect_in(&super::live::root(), &base, &name, &node, &script, now_ms())?;
    changed();
    Ok(setup)
}

#[tauri::command]
pub async fn potato_handoff_set(id: String, enabled: bool) -> Result<(), String> {
    gate()?;
    store::set_enabled(&super::live::root(), &id, enabled).map_err(wire)?;
    changed();
    Ok(())
}

#[tauri::command]
pub async fn potato_handoff_remove(id: String) -> Result<(), String> {
    gate()?;
    store::remove_conn(&super::live::root(), &id, now_ms()).map_err(wire)?;
    changed();
    Ok(())
}

#[tauri::command]
pub async fn potato_handoff_jobs() -> Result<Vec<store::Job>, String> {
    gate()?;
    service()?.handoff_jobs()
}

#[tauri::command]
pub async fn potato_handoff_answer(app: tauri::AppHandle, id: String, answer: Value) -> Result<store::Job, String> {
    gate()?;
    let answer: owner::Answer = serde_json::from_value(answer).map_err(|_| "POTATO_HANDOFF_BAD: That answer is not understood.".to_string())?;
    let service = service()?;
    let groups_on = super::live::groups_labs_on(&crate::settings_store::read_public_settings(&app));
    tauri::async_runtime::spawn_blocking(move || service.handoff_answer(&id, answer, groups_on)).await.map_err(|_| "INTERNAL: A job task stopped.".to_string())?
}

// ---- brain tools: none (the outside AI talks to the MCP server, not to a bot's brain). ------------------------------------

pub const TOOL_NAMES: [&str; 0] = [];

pub fn is_tool(name: &str) -> bool {
    labs::handoff_on() && TOOL_NAMES.contains(&name)
}

pub fn tool_item(call_id: &str, _tool: &str) -> Value {
    super::protocol::sandbox_result_err(call_id, "NOT_READY", labs::NOT_READY, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_answer_off_while_the_switch_is_off() {
        labs::set_handoff_for_test(false);
        assert!(gate().unwrap_err().starts_with("POTATO_HANDOFF_OFF"));
        labs::set_handoff_for_test(true);
        assert!(gate().is_ok());
        labs::set_handoff_for_test(false);
    }
}

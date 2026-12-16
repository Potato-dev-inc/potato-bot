//! What one Fish reply cost, in nano-dollars (a billionth of a dollar). The cost is an estimate from the tokens the
//! brain reports. It lives in a small sidecar file (`reply_costs.json` in the Potato root), keyed by message id, so the
//! conversation files stay as they are. `service` records the cost when a turn's usage arrives and reads it back when
//! the messages are listed.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::store;

/// The newest costs kept. Older ones are dropped; their replies just show no cost.
pub const KEEP: usize = 2000;

#[derive(Serialize, Deserialize, Default)]
struct Costs {
    #[serde(default)]
    entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    id: String,
    nano: u64,
    // The fields below are newer than the file: an old file has none of them and still loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_token_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    /// Set only when the backup model answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup_model: Option<String>,
}

/// What else is known about a reply: the model that answered and how long it took.
pub struct Detail {
    pub model: String,
    pub timing: super::protocol::ReplyTiming,
}

pub fn path(root: &Path) -> PathBuf {
    root.join("reply_costs.json")
}

fn read(root: &Path) -> Costs {
    fs::read_to_string(path(root)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Remember what the reply `message_id` cost. Best effort: a failed write leaves the reply without a cost.
#[cfg_attr(not(test), allow(dead_code))]
pub fn record(root: &Path, message_id: &str, cost_nano: u64) -> Result<(), String> {
    write_entry(root, Entry { id: message_id.to_string(), nano: cost_nano, model: None, first_token_ms: None, total_ms: None, temperature: None, backup_model: None })
}

/// `record` with the model and the timing of the reply.
pub fn record_with(root: &Path, message_id: &str, cost_nano: u64, detail: &Detail) -> Result<(), String> {
    let model = Some(detail.model.clone()).filter(|m| !m.is_empty());
    let t = &detail.timing;
    write_entry(root, Entry { id: message_id.to_string(), nano: cost_nano, model, first_token_ms: t.first_token_ms, total_ms: t.total_ms, temperature: t.temperature, backup_model: t.backup_model.clone() })
}

fn write_entry(root: &Path, entry: Entry) -> Result<(), String> {
    let _files = store::files_lock();
    let mut costs = read(root);
    costs.entries.push(entry);
    let extra = costs.entries.len().saturating_sub(KEEP);
    costs.entries.drain(..extra);
    let text = serde_json::to_string(&costs).map_err(|e| e.to_string())?;
    crate::secure_file::write_private(&path(root), &text)
}

/// Message id to the backup model that answered it, for the replies the backup model gave.
pub fn load_backup(root: &Path) -> HashMap<String, String> {
    read(root).entries.into_iter().filter_map(|e| e.backup_model.map(|m| (e.id, m))).collect()
}

/// Message id to the model that wrote the reply, for the replies that recorded one.
pub fn load_models(root: &Path) -> HashMap<String, String> {
    read(root).entries.into_iter().filter_map(|e| e.model.map(|m| (e.id, m))).collect()
}

/// Message id to cost in nano-dollars, for the replies that have one.
pub fn load(root: &Path) -> HashMap<String, u64> {
    read(root).entries.into_iter().map(|e| (e.id, e.nano)).collect()
}

//! Tauri commands of live workflows (Labs switch `potato_workflows_enabled`). Desktop only: a workflow is switched on, run and
//! stopped by the person at this computer. Errors are one string, `CODE: plain sentence`, like the other Potato Bot commands.

use serde_json::Value;

use crate::potato::live;
use crate::potato::service::Service;
use crate::potato::store::StoreError;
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

/// The bot's workflows: name, what the person must see before switching on (sends, sites, calls), switch state, errors.
#[tauri::command]
pub async fn potato_workflows_list(bot: String) -> Result<Vec<Value>, String> {
    blocking(move |s| s.workflows_list(&bot)).await
}

/// One workflow's file text and what the check says.
#[tauri::command]
pub async fn potato_workflow_read(bot: String, folder: String) -> Result<Value, String> {
    blocking(move |s| s.workflow_read(&bot, &folder)).await
}

/// A practice run with fake samples: coverage ("N of M arrows tried") and what it would send. Nothing is sent.
#[tauri::command]
pub async fn potato_workflow_practice(bot: String, folder: String) -> Result<Value, String> {
    blocking(move |s| s.workflow_practice(&bot, &folder)).await
}

/// Switch on (pins the file as it is now) or off.
#[tauri::command]
pub async fn potato_workflow_switch(bot: String, folder: String, on: bool, hash: Option<String>) -> Result<(), String> {
    blocking(move |s| s.workflow_switch(&bot, &folder, on, hash.as_deref())).await
}

/// Moves a switched-off workflow to Recently deleted (the confirm is in the app).
#[tauri::command]
pub async fn potato_workflow_delete(bot: String, folder: String) -> Result<(), String> {
    blocking(move |s| s.workflow_delete(&bot, &folder)).await
}

/// "You ask": starts a run now. Returns the run id.
#[tauri::command]
pub async fn potato_workflow_run(bot: String, folder: String) -> Result<String, String> {
    blocking(move |s| s.workflow_run(&bot, &folder)).await
}

/// The bot's runs, newest first (the same short view the phone shows).
#[tauri::command]
pub async fn potato_workflow_runs(bot: String) -> Result<Vec<Value>, String> {
    blocking(move |s| s.workflow_runs(&bot)).await
}

#[tauri::command]
pub async fn potato_workflow_stop(bot: String, run: String) -> Result<(), String> {
    blocking(move |s| s.workflow_stop(&bot, &run)).await
}

/// The canvas's picture of one workflow (graph, errors per step, hash). Desktop only.
#[tauri::command]
pub async fn potato_workflow_graph(bot: String, folder: String) -> Result<Value, String> {
    blocking(move |s| s.workflow_graph(&bot, &folder)).await
}

/// Dry run of an edited graph. Writes nothing.
#[tauri::command]
pub async fn potato_workflow_check_graph(bot: String, folder: String, graph: Value) -> Result<Value, String> {
    blocking(move |s| s.workflow_check_graph(&bot, &folder, &graph).map(|e| serde_json::to_value(e).unwrap_or(Value::Null))).await
}

/// The person's Save from the canvas. Switches the workflow off.
#[tauri::command]
pub async fn potato_workflow_save_graph(bot: String, folder: String, graph: Value, seen: String) -> Result<Value, String> {
    blocking(move |s| s.workflow_save_graph(&bot, &folder, &graph, &seen)).await
}

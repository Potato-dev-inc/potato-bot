//! The outside-agent route (checks, actions, body cap), the link file, and the Claude Desktop config merge.

use std::path::PathBuf;

use serde_json::{json, Value};

use super::computer_agent::{self as agent, Asked};
use super::computer_agent_connect::{merge_into, server_entry, snippet};
use super::sandbox::{FakeSandbox, Recorded};

const GOOD: &str = "tok-abc";

fn ask(local: bool, on: bool, given: Option<&'static str>) -> Asked<'static> {
    Asked { local, mode_on: on, expected: Some(GOOD), given }
}

fn send(fake: &FakeSandbox, a: &Asked, method: &str, action: &str, body: &[u8]) -> (u16, Value) {
    agent::respond(fake, a, method, &["potato", "computer-agent", "v1", action], body)
}

fn call(a: &Asked, action: &str, body: &Value) -> (u16, Value) {
    send(&FakeSandbox::new(), a, "POST", action, body.to_string().as_bytes())
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-cagent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn refused_without_the_token_with_a_wrong_one_when_off_or_not_local() {
    for a in [ask(true, true, None), ask(true, true, Some("nope")), ask(true, false, Some(GOOD)), ask(false, true, Some(GOOD))] {
        let (status, body) = call(&a, "status", &json!({}));
        assert_eq!(status, 403);
        assert_eq!(body, json!({ "error": "Not allowed." }));
    }
    let none = Asked { local: true, mode_on: true, expected: None, given: Some("") };
    assert_eq!(call(&none, "status", &json!({})).0, 403);
}

#[test]
fn right_token_local_and_on_is_handled() {
    let a = ask(true, true, Some(GOOD));
    let (status, body) = call(&a, "status", &json!({}));
    assert_eq!(status, 200);
    assert_eq!(body["on"], true);
    assert!(body["width"].is_number());
    let (status, body) = call(&a, "screenshot", &json!({}));
    assert_eq!((status, body["mime"].as_str()), (200, Some("image/png")));
    assert!(!body["data"].as_str().unwrap().is_empty());
    assert_eq!(call(&a, "nothing", &json!({})).0, 400);
    assert_eq!(send(&FakeSandbox::new(), &a, "GET", "status", b"").0, 405);
}

#[test]
fn act_runs_the_bots_action_shapes_and_can_return_a_picture() {
    let a = ask(true, true, Some(GOOD));
    let fake = FakeSandbox::new();
    let body = json!({ "actions": [{ "kind": "click", "x": 10, "y": 20 }, { "kind": "key", "key": "ctrl+c" }], "screenshot": true });
    let (status, out) = send(&fake, &a, "POST", "act", body.to_string().as_bytes());
    assert_eq!(status, 200, "{out}");
    assert_eq!((out["ok"].clone(), out["done"].clone()), (json!(true), json!(2)));
    assert!(out["image"]["data"].is_string());
    assert!(fake.calls().iter().any(|c| matches!(c, Recorded::Act(list) if list.len() == 2)));
    assert_eq!(call(&a, "act", &json!({ "actions": [{ "kind": "nonsense" }] })).0, 400);
    assert_eq!(call(&a, "act", &json!({})).0, 400);
}

#[test]
fn run_returns_the_output_and_asks_for_a_command() {
    let a = ask(true, true, Some(GOOD));
    let fake = FakeSandbox::new();
    let (status, out) = send(&fake, &a, "POST", "run", br#"{"command":"echo hi","timeoutSec":999}"#);
    assert_eq!(status, 200, "{out}");
    assert!(out["exitCode"].is_number() && out["stdout"].is_string() && out["stderr"].is_string());
    assert!(fake.calls().iter().any(|c| matches!(c, Recorded::Shell(cmd) if cmd == "echo hi")));
    assert_eq!(call(&a, "run", &json!({})).0, 400);
}

#[test]
fn a_body_over_the_cap_is_refused() {
    let a = ask(true, true, Some(GOOD));
    let big = vec![b' '; agent::MAX_BODY + 1];
    assert_eq!(send(&FakeSandbox::new(), &a, "POST", "act", &big).0, 413);
}

#[test]
fn the_link_file_is_written_and_removed() {
    let dir = temp("link");
    let file = dir.join("computer-agent.json");
    agent::write_link(&file, "http://127.0.0.1:4242", "deadbeef").unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(v, json!({ "url": "http://127.0.0.1:4242/potato/computer-agent/v1", "token": "deadbeef" }));
    agent::remove_link(&file);
    assert!(!file.exists());
    agent::remove_link(&file);
}

fn entry() -> Value {
    server_entry("node", &PathBuf::from("C:/x/server.mjs"), &PathBuf::from("C:/x/computer-agent.json"))
}

#[test]
fn merge_keeps_other_keys_makes_a_backup_and_is_idempotent() {
    let dir = temp("merge");
    let config = dir.join("claude_desktop_config.json");
    std::fs::write(&config, r#"{ "theme": "dark", "mcpServers": { "other": { "command": "x" } } }"#).unwrap();
    merge_into(&config, &entry()).unwrap();
    merge_into(&config, &entry()).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(v["theme"], "dark");
    assert_eq!(v["mcpServers"]["other"]["command"], "x");
    assert_eq!(v["mcpServers"]["potato-computer"], entry());
    assert_eq!(v["mcpServers"].as_object().unwrap().len(), 2);
    assert!(std::fs::read_to_string(dir.join("claude_desktop_config.json.bak-potato")).unwrap().contains("\"theme\""));
    assert!(!dir.join("claude_desktop_config.json.tmp").exists());
}

#[test]
fn merge_makes_a_missing_file_and_refuses_invalid_json() {
    let dir = temp("missing");
    let config = dir.join("Claude").join("claude_desktop_config.json");
    merge_into(&config, &entry()).unwrap();
    assert!(!config.with_file_name("claude_desktop_config.json.bak-potato").exists());
    let want = snippet("node", &PathBuf::from("C:/x/server.mjs"), &PathBuf::from("C:/x/computer-agent.json"));
    assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(&config).unwrap()).unwrap(), want);
    let bad = dir.join("bad.json");
    std::fs::write(&bad, "{ not json").unwrap();
    assert!(merge_into(&bad, &entry()).unwrap_err().contains("not valid JSON"));
    assert_eq!(std::fs::read_to_string(&bad).unwrap(), "{ not json");
}

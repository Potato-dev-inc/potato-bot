//! The bot's tools for an agent on this PC. Its tool server (`resources/potato-bot-tools-mcp/server.mjs`) is started by the agent on
//! this PC and calls the local bridge; the call comes out of the tools pipe `acp_brain.rs` reads, so it meets the same gate as every
//! other brain's and acts in the bot's computer, never on this PC.
//!
//! The door: `POST /potato/bot-tools/v1/<bot>/<list|call>`, for a local caller with the token of one run in `X-PM-Bot-Tools-Token`.
//! The token is made for that run (random), handed to the server in a file, and forgotten when the run's pipe closes.
//! Nothing here logs it. Anything that does not fit is a plain 403.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{json, Value};
use subtle::ConstantTimeEq;

use super::bot_settings::{self, ToolSwitches};
use super::sandbox::wsl::{Pipe, WslError};
use super::sandbox_calls::Tool;

pub const ROUTE: &str = "/potato/bot-tools/v1";
pub const HEADER: &str = "X-PM-Bot-Tools-Token";
/// What the agent calls the server, and what every tool's name starts with: it must not look like a tool of the agent's own.
pub const SERVER_NAME: &str = "potato";
pub const PREFIX: &str = "bot_";
/// The biggest request body the route takes (a file of 512 KB, escaped as JSON).
pub const MAX_BODY: usize = 4 * 1024 * 1024;
/// The longest one call waits here. No call waits for a card (the gate answers at once and the turn ends), and a terminal
/// command is at most two minutes. The order matters: this gives up first, then the server's own request (`server.mjs`), then the
/// agent (`CALL_LIMIT_SEC`), so each is told in plain words by the one before.
const WAIT: Duration = Duration::from_secs(4 * 60);
/// What the agent is told to wait for a call. Without it, it cuts every call at three minutes.
const CALL_LIMIT_SEC: u64 = 1800;
/// The folder of the link files, below the bot store.
pub const LINK_DIR: &str = "agent-links";
const ENDED: &str = "This run has ended, so the tool did not answer.";

/// Where the tool server is and how the bridge is reached. Without all of it no tool is offered.
#[derive(Clone)]
pub struct ToolServer {
    pub node: PathBuf,
    pub script: PathBuf,
    /// `http://127.0.0.1:<port>`.
    pub base: String,
}

impl ToolServer {
    /// The file the server reads the address and this run's token from, so neither is an argument. One per start; the ones of
    /// earlier starts of this bot are removed, and this one goes with the run.
    pub fn write_link(&self, root: &Path, bot: &str, token: &str) -> Result<PathBuf, String> {
        let dir = root.join(LINK_DIR).join(bot);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join(format!("{}.json", uuid::Uuid::new_v4()));
        let text = json!({ "url": format!("{}{ROUTE}/{bot}", self.base), "token": token }).to_string();
        crate::secure_file::write_private(&file, &text)?;
        Ok(file)
    }

    /// The agent's tool server file: our one server, every offered tool marked `eager` (only then does it reach the lock under its
    /// own name; the others go through the agent's own tool, which stays refused).
    pub fn config(&self, link: &Path, tools: &[Value]) -> String {
        let tools: serde_json::Map<String, Value> = tools.iter().filter_map(|t| t["name"].as_str()).map(|n| (format!("{PREFIX}{n}"), json!({ "eager": true }))).collect();
        let server = json!({
            "command": self.node.to_string_lossy(),
            "args": [self.script.to_string_lossy(), "--info", link.to_string_lossy()],
            "timeoutSeconds": CALL_LIMIT_SEC,
            "tools": tools,
        });
        json!({ "mcpServers": { SERVER_NAME: server } }).to_string()
    }
}

static SCRIPT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Set once at start, from the installed app's resources.
pub fn set_script(path: Option<PathBuf>) {
    *SCRIPT.lock() = path;
}

/// The app's own Node by full path (never `node` from PATH), the server script and the local bridge.
pub fn tool_server() -> Option<ToolServer> {
    let node = super::sidecar::bundled_node().filter(|p| p.is_absolute() && p.exists())?;
    let dev = || Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/potato-bot-tools-mcp/server.mjs")).filter(|p| p.exists());
    let script = SCRIPT.lock().clone().or_else(dev)?;
    Some(ToolServer { node, script, base: super::live::bridge_base()? })
}

/// Which of the computer's tools an agent on this PC may be given. `None`: never (a lent app is on the owner's PC, a connected
/// service uses the owner's accounts, a task outlives the run). `Some(false)`: files, offered as soon as there is a computer.
/// `Some(true)`: it can bring in text that tries to trick the agent, or uses the screen, so only with the bot's switch.
fn needs_switch(tool: Tool) -> Option<bool> {
    match tool {
        Tool::WriteFile | Tool::EditFile | Tool::ListFiles | Tool::SendFile => Some(false),
        Tool::ReadFile | Tool::RunTerminal | Tool::ComputerObserve | Tool::ComputerAct | Tool::AskPersonForScreen | Tool::SetWallpaper => Some(true),
        Tool::BrowserNavigate | Tool::BrowserSnapshot | Tool::BrowserAct | Tool::WebFetch => Some(true),
        Tool::McpListTools | Tool::McpCallTool | Tool::AppObserve | Tool::AppAct | Tool::Task => None,
    }
}

/// The specs offered to one run, from the list every brain gets (`all`): the bot's Computer and Web switches count too. Names are
/// without the prefix. The browser tools lose `app`, which would reach a web app on the owner's PC.
pub fn offered(all: &Value, switches: &ToolSwitches, outside: bool) -> Vec<Value> {
    all.as_array()
        .into_iter()
        .flatten()
        .filter(|spec| {
            let Some(name) = spec["name"].as_str() else { return false };
            Tool::parse(name).and_then(needs_switch).is_some_and(|switch| (outside || !switch) && bot_settings::sandbox_tool_on(switches, name))
        })
        .cloned()
        .map(|mut spec| {
            if let Some(properties) = spec.pointer_mut("/parameters/properties").and_then(Value::as_object_mut) {
                properties.remove("app");
            }
            spec
        })
        .collect()
}

/// One run's door.
struct Door {
    bot: String,
    token: String,
    tools: Vec<Value>,
    calls: Mutex<mpsc::Sender<String>>,
    /// call id -> who waits for its answer.
    waiting: Mutex<HashMap<String, mpsc::Sender<Value>>>,
    link_file: Option<PathBuf>,
}

static DOORS: Mutex<Vec<Arc<Door>>> = Mutex::new(Vec::new());

/// The brain's end: `recv` gives the calls, `send` takes their answers. Stopping or dropping it closes the door.
pub struct Link {
    door: Arc<Door>,
    calls: mpsc::Receiver<String>,
}

pub fn open(bot: &str, token: &str, tools: &[Value], link_file: Option<PathBuf>) -> Link {
    let (tx, calls) = mpsc::channel();
    let door = Arc::new(Door { bot: bot.to_string(), token: token.to_string(), tools: tools.to_vec(), calls: Mutex::new(tx), waiting: Mutex::default(), link_file });
    DOORS.lock().push(door.clone());
    Link { door, calls }
}

impl Link {
    fn close(&self) {
        DOORS.lock().retain(|d| !Arc::ptr_eq(d, &self.door));
        // whoever still waits hears that the run ended
        self.door.waiting.lock().clear();
        if let Some(file) = &self.door.link_file {
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Pipe for Link {
    fn send(&mut self, line: &str) -> Result<(), WslError> {
        let value: Value = serde_json::from_str(line).unwrap_or(Value::Null);
        if let Some(to) = value["result"]["id"].as_str().and_then(|id| self.door.waiting.lock().remove(id)) {
            let _ = to.send(value["result"].clone());
        }
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        // the door holds the sender, so this is never "closed"
        self.calls.recv_timeout(timeout).map(Some).map_err(|_| WslError::Timeout)
    }

    fn alive(&mut self) -> bool {
        true
    }

    fn stop(&mut self) {
        self.close();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

fn refuse() -> (u16, Value) {
    (403, json!({ "error": "Not allowed." }))
}

/// The route for the bridge. A `call` waits for its answer. `segments` are the path parts.
pub fn serve(local: bool, given: Option<&str>, method: &str, segments: &[&str], body: &[u8]) -> (u16, Value) {
    let ["potato", "bot-tools", "v1", bot, action] = segments else { return refuse() };
    let given = given.filter(|g| local && !g.is_empty());
    let door = given.and_then(|g| DOORS.lock().iter().find(|d| bool::from(d.token.as_bytes().ct_eq(g.as_bytes()))).cloned());
    let Some(door) = door.filter(|d| d.bot == *bot && method == "POST") else { return refuse() };
    if body.len() > MAX_BODY {
        return (413, json!({ "error": "That request is too big." }));
    }
    match *action {
        "list" => {
            let tools: Vec<Value> = door
                .tools
                .iter()
                .map(|t| json!({ "name": format!("{PREFIX}{}", t["name"].as_str().unwrap_or("")), "description": t["description"], "inputSchema": t["parameters"] }))
                .collect();
            (200, json!({ "tools": tools }))
        }
        "call" => call(&door, serde_json::from_slice(body).unwrap_or(Value::Null)),
        _ => refuse(),
    }
}

fn call(door: &Arc<Door>, asked: Value) -> (u16, Value) {
    let tool = asked["name"].as_str().and_then(|n| n.strip_prefix(PREFIX)).unwrap_or("");
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, answer) = mpsc::channel();
    door.waiting.lock().insert(id.clone(), tx);
    // closed between the look-up and here: nobody would answer
    if !DOORS.lock().iter().any(|d| Arc::ptr_eq(d, door)) {
        return (200, json!({ "ok": false, "error": { "code": "ENDED", "message": ENDED } }));
    }
    let _ = door.calls.lock().send(json!({ "call": { "id": id, "tool": tool, "args": asked["arguments"] } }).to_string());
    match answer.recv_timeout(WAIT) {
        Ok(result) => (200, result),
        Err(e) => {
            door.waiting.lock().remove(&id);
            let (code, message) = match e {
                mpsc::RecvTimeoutError::Timeout => ("TIMEOUT", "The tool took too long to answer. It may still finish: check before you run it again."),
                mpsc::RecvTimeoutError::Disconnected => ("ENDED", ENDED),
            };
            (200, json!({ "ok": false, "error": { "code": code, "message": message } }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_that_can_be_offered_has_a_name_the_lock_takes_and_no_reserved_argument() {
        let all: Value = serde_json::from_str(include_str!("../../resources/brain-tools.json")).unwrap();
        let tools = offered(&all, &ToolSwitches::default(), true);
        assert!(tools.len() >= 14);
        for tool in &tools {
            let name = tool["name"].as_str().unwrap();
            assert!(name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'), "{name}");
            // the agent adds `toolSummary` to every call and does not send it on
            assert!(tool.pointer("/parameters/properties/toolSummary").is_none() && tool.pointer("/parameters/properties/app").is_none(), "{name}");
        }
        let closed = offered(&all, &ToolSwitches::default(), false);
        assert!(closed.iter().all(|t| !Tool::parse(t["name"].as_str().unwrap()).unwrap().reads_outside()));
        assert!(offered(&all, &ToolSwitches { computer: false, web: false, ..Default::default() }, true).is_empty());
    }

    #[test]
    fn this_side_gives_up_before_the_server_and_the_server_before_the_agent() {
        let server = include_str!("../../resources/potato-bot-tools-mcp/server.mjs");
        assert!(server.contains("AbortSignal.timeout(290_000)"));
        assert!(WAIT.as_secs() < 290 && 290 < CALL_LIMIT_SEC);
    }
}

//! One page-tool call on a lent web app: make sure the door in the computer is open, give the call a token for this lend only,
//! run the tool with it, and take the token back whatever happens (the call ended, failed, or the lend was stopped).

use serde_json::Value;

use super::proxy::Hub;
use crate::potato::sandbox::browser;
use crate::potato::sandbox::Sandbox;
use crate::potato::sandbox_calls::CallError;

/// Takes the token back when the call is over, even when it failed: a connection it opened is closed with it.
struct Token<'a> {
    hub: &'a Hub,
    value: String,
}

impl Drop for Token<'_> {
    fn drop(&mut self) {
        self.hub.revoke(&self.value);
    }
}

/// `args` are the page tool's arguments (`snapshot`, or `act` with a rebuilt action list).
pub fn run_page_tool(hub: &Hub, sandbox: &dyn Sandbox, lend: &str, bot: &str, args: &[String]) -> Result<Value, CallError> {
    hub.ensure(sandbox)?;
    // The real door of this app: the computer must not be able to reach it by itself (shared localhost). Tested on the first call.
    if let Some(port) = hub.untested_port(lend) {
        if sandbox.reaches_own_loopback(port)? {
            hub.stop_lend(lend);
            return Err(CallError::new("APP_DOOR_REACHABLE", "This computer can reach the app's debug door on its own, so the app cannot be lent as a web app. Lend it as a picture instead."));
        }
        hub.door_is_shut(lend);
    }
    let value = hub.mint(lend, bot).ok_or_else(|| CallError::new("APP_NOT_LENT_AS_WEB", "That app is no longer lent as a web app. Ask the person to lend it again."))?;
    let token = Token { hub, value };
    Ok(browser::parse_reply(&sandbox.browser_lend(&token.value, args)?))
}

//! Who may use a lent app: the owner's own private chat with the bot, on a normal turn. Not a room (even a line the owner wrote there
//! may be sitting beside a stranger's or another bot's), not a Space, not a routine or workflow turn, not a helper's relay: text from
//! someone else in that context could steer the model into the owner's app.

use serde_json::Value;

use super::*;

/// A tool call that reaches a lent app: `app_observe`/`app_act`, or the page tools with an `app`.
fn reaches_lent_app(tool: &str, args: &Value) -> bool {
    match tool {
        "app_observe" | "app_act" => true,
        "browser_snapshot" | "browser_act" => args.get("app").and_then(Value::as_str).is_some_and(|a| !a.trim().is_empty()),
        _ => false,
    }
}

impl Service {
    /// `Some(refusal)` when this call may not reach a lent app from this conversation.
    pub(super) fn lent_app_refusal(&self, ctx: &sandbox_calls::Context, call_id: &str, tool: &str, args: &Value) -> Option<Value> {
        if !reaches_lent_app(tool, args) {
            return None;
        }
        let from_routine = self.inner.lock().bots.get(&ctx.bot).is_some_and(|rt| rt.turn_routine.contains(&ctx.conversation));
        let in_dm = ctx.conversation == store::app_conversation(&ctx.bot);
        if in_dm && ctx.trust.is_owner() && !from_routine {
            return None;
        }
        Some(protocol::sandbox_result_err(call_id, "TOOL_NOT_ALLOWED", "A lent app can only be used in your private chat with the owner, not in a group, a Space, a routine or for someone else.", false))
    }
}

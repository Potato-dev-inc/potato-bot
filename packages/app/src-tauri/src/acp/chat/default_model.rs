//! The model a new chat starts on when nobody picked one (ported from the workspace app's `acp/chat/default_model.rs`).
//!
//! Order, decided in one place (`choose`): the request's model, then the bot's saved model (`BotSettings::acp_model`), then
//! the agent default (no setting for it exists in this app yet: `None`), then the model the person last picked in a chat of
//! this agent, then the agent's own. A model the agent does not offer is never sent and never swapped: the agent keeps its own
//! choice and the chat carries a plain notice (`choice_warnings`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{choice, AcpChat};

/// Where a starting model came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Request,
    Bot,
    AgentDefault,
    LastPicked,
}

/// The first of request, bot, agent default, last picked that says something. `None`: keep the agent's own.
pub fn choose(request: Option<&str>, bot: Option<&str>, agent_default: Option<&str>, last_picked: Option<&str>) -> Option<(String, Source)> {
    let pick = |v: Option<&str>| v.map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    pick(request)
        .map(|v| (v, Source::Request))
        .or_else(|| pick(bot).map(|v| (v, Source::Bot)))
        .or_else(|| pick(agent_default).map(|v| (v, Source::AgentDefault)))
        .or_else(|| pick(last_picked).map(|v| (v, Source::LastPicked)))
}

/// The models people picked last, one per agent. The path is a parameter so tests use a temp file.
#[derive(Debug, Clone)]
pub struct LastPicked {
    path: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PickedFile {
    agents: BTreeMap<String, String>,
}

impl LastPicked {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn in_app_data() -> Self {
        Self::at(crate::app_paths::app_data_dir().join("acp_last_model.json"))
    }

    fn read(&self) -> PickedFile {
        std::fs::read_to_string(&self.path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn get(&self, agent: &str) -> Option<String> {
        self.read().agents.get(&agent.trim().to_ascii_lowercase()).cloned()
    }

    pub fn set(&self, agent: &str, value: &str) {
        let mut file = self.read();
        file.agents.insert(agent.trim().to_ascii_lowercase(), value.to_string());
        if let Ok(text) = serde_json::to_string(&file) {
            let _ = std::fs::write(&self.path, text);
        }
    }
}

/// The value to send (one the agent offers), nothing when no model is chosen, or the note to show when the chosen model is
/// not offered. Pure: it reads only the agent's `options`.
pub fn plan(options: &[Value], label: &str, request: Option<&str>, bot: Option<&str>, agent_default: Option<&str>, last: Option<&str>) -> Result<Option<String>, String> {
    let Some((wanted, source)) = choose(request, bot, agent_default, last) else { return Ok(None) };
    match choice::offered_model(options, &wanted) {
        Some(value) => Ok(Some(value)),
        None => Err(match source {
            Source::Bot => format!("This bot's saved model '{wanted}' isn't available in {label} any more. {label} is using its own model."),
            _ => format!("The model '{wanted}' isn't available in {label}. {label} is using its own model."),
        }),
    }
}

/// Applies the starting model right after the session opened. Never fails the start.
pub fn apply_at_start(chat: &AcpChat, request: Option<&str>, bot: Option<&str>) {
    apply_with(chat, &LastPicked::in_app_data(), request, bot);
}

pub fn apply_with(chat: &AcpChat, store: &LastPicked, request: Option<&str>, bot: Option<&str>) {
    let options = chat.session().snapshot().config_options;
    let last = store.get(chat.agent_id());
    match plan(&options, chat.label(), request, bot, None, last.as_deref()) {
        Ok(Some(value)) => {
            if choice::current_model(&options).as_deref() != Some(value.as_str()) {
                let id = choice::model_option_id(&options).unwrap_or_else(|| "model".to_string());
                if let Err(error) = chat.set_config(&id, &value) {
                    chat.set_choice_warnings(vec![format!("The {} model {value} could not be set: {error}", chat.label())]);
                }
            }
        }
        Ok(None) => {}
        Err(note) => chat.set_choice_warnings(vec![note]),
    }
}

/// The person picked `value` for `option_id`: remember it when it is the model setting, and drop an old notice.
pub fn remember_pick(chat: &AcpChat, option_id: &str, value: &str) {
    let options = chat.session().snapshot().config_options;
    if choice::model_option_id(&options).as_deref() == Some(option_id) {
        LastPicked::in_app_data().set(chat.agent_id(), value);
        chat.set_choice_warnings(Vec::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn options() -> Vec<Value> {
        vec![json!({ "id": "model", "category": "model", "currentValue": "a", "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}] })]
    }

    #[test]
    fn the_order_is_request_bot_agent_last_then_the_agents_own() {
        assert_eq!(choose(Some("r"), Some("b"), Some("d"), Some("l")), Some(("r".into(), Source::Request)));
        assert_eq!(choose(None, Some("b"), Some("d"), Some("l")), Some(("b".into(), Source::Bot)));
        assert_eq!(choose(Some(" "), None, Some("d"), Some("l")), Some(("d".into(), Source::AgentDefault)));
        assert_eq!(choose(None, None, None, Some("l")), Some(("l".into(), Source::LastPicked)));
        assert_eq!(choose(None, None, None, None), None);
    }

    #[test]
    fn a_missing_model_is_a_plain_notice_not_a_swap() {
        assert_eq!(plan(&options(), "Fake", None, Some("b"), None, Some("a")), Ok(Some("b".into())), "the bot's model beats the last pick");
        let note = plan(&options(), "Fake", None, Some("gone"), None, Some("a")).unwrap_err();
        assert!(note.contains("gone") && note.contains("saved model"), "{note}");
        assert!(plan(&options(), "Fake", Some("zzz"), Some("b"), None, None).is_err(), "a request that is not offered does not fall to the bot's");
        assert_eq!(plan(&options(), "Fake", None, None, None, None), Ok(None));
    }

    #[test]
    fn last_picked_is_kept_per_agent_in_a_file() {
        let path = std::env::temp_dir().join(format!("pm-last-model-{}.json", uuid::Uuid::new_v4()));
        let store = LastPicked::at(&path);
        assert_eq!(store.get("Claude"), None);
        store.set("Claude", "opus");
        assert_eq!(store.get("claude").as_deref(), Some("opus"));
        let _ = std::fs::remove_file(path);
    }
}

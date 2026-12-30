//! The model list as the chat header chip shows it: Small / Medium / Large, with every exact model under Advanced.
//! One table here feeds the PC chip and the phone chip, so they can never disagree. A model that matches no word of the
//! table is `other` (listed only under Advanced).
//!
//! shortcut: sizes come from words in the model's id and name (no price data is offered by ACP), update `SMALL`/`MEDIUM`/`LARGE`
//! when a new family appears; an unknown family is `other`, never guessed.

use serde_json::{json, Value};

const SMALL: &[&str] = &["haiku", "mini", "flash", "nano", "lite", "small", "fast", "instant"];
const MEDIUM: &[&str] = &["sonnet", "medium", "standard", "balanced"];
const LARGE: &[&str] = &["opus", "pro", "ultra", "max", "large", "heavy"];

/// `small`, `medium`, `large` or `other`.
pub fn size_of(value: &str, name: &str) -> &'static str {
    let text = format!("{value} {name}").to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    // Small words win ("flash lite" is small even next to "pro"-like words), then large, then medium.
    if has(SMALL) {
        "small"
    } else if has(LARGE) {
        "large"
    } else if has(MEDIUM) {
        "medium"
    } else {
        "other"
    }
}

/// The chip's data for one agent. `options` are the agent's `configOptions`; `current` the model in use; `saved` the bot's
/// saved model. The model offered for a size is the current one when it has that size, else the first of that size in the
/// agent's own order. `notice`: the saved model is not offered (never swapped silently).
pub fn view(agent: &str, label: &str, options: &[Value], current: Option<&str>, saved: Option<&str>) -> Value {
    let list = super::chat::choice::model_choices(options);
    let models: Vec<Value> = list.iter().map(|(value, name)| json!({ "value": value, "name": name, "size": size_of(value, name) })).collect();
    let pick = |size: &str| -> Value {
        list.iter()
            .filter(|(v, n)| size_of(v, n) == size)
            .find(|(v, _)| Some(v.as_str()) == current)
            .or_else(|| list.iter().find(|(v, n)| size_of(v, n) == size))
            .map(|(value, name)| json!({ "value": value, "name": name }))
            .unwrap_or(Value::Null)
    };
    let shown = saved.or(current);
    let size_now = shown.and_then(|s| list.iter().find(|(v, _)| v == s)).map(|(v, n)| size_of(v, n));
    let notice = saved.filter(|s| !list.iter().any(|(v, _)| v == s)).map(|s| format!("The saved model {s} isn't offered by {label} any more. {label} is using its own choice."));
    json!({
        "agent": agent, "label": label, "models": models, "current": current, "saved": saved,
        "size": size_now, "sizes": { "small": pick("small"), "medium": pick("medium"), "large": pick("large") }, "notice": notice,
    })
}

/// The chip's data for `agent`. The models come from `pane`'s live chat, else any live chat of the agent, else the cache; with
/// `probe` a missing list is read by a short session (no prompt), without it a list nobody read yet is an error (the phone never
/// starts an adapter). `Err`: one plain sentence.
pub fn list(agent: &str, pane: Option<&str>, saved: Option<&str>, probe: bool) -> Result<Value, String> {
    use super::chat::{self, choice};
    use super::model_probe::{global, LiveProbe, Outcome};
    let agent = agent.trim().to_ascii_lowercase();
    let label = super::model_probe::config_for(&agent).map(|c| c.label).ok_or("This agent has no chat (ACP) way to run.")?;
    let has_models = |o: &Vec<Value>| choice::model_group(o).is_some();
    let live = pane
        .and_then(chat::get)
        .filter(|c| c.agent_id() == agent)
        .map(|c| c.session().snapshot().config_options)
        .filter(has_models)
        .or_else(|| chat::all().iter().filter(|c| c.agent_id() == agent && !c.is_closed()).map(|c| c.session().snapshot().config_options).find(has_models));
    if let Some(options) = live {
        // kept, so the next screen can show it with nothing running
        #[cfg(not(test))]
        global().remember(&LiveProbe, &agent, &options);
        return Ok(view(&agent, &label, &options, choice::current_model(&options).as_deref(), saved));
    }
    // An agent that is a locked brain on this PC is never started for a list: what its last run reported is shown.
    let probe = probe && super::brains::find(&agent).is_none_or(|a| a.pc.is_none());
    let outcome = if probe {
        global().resolve(&LiveProbe, &agent, None)
    } else {
        match global().peek(&LiveProbe, &agent) {
            Some(Some(option)) => Outcome::Found(option),
            Some(None) => Outcome::NoList,
            None => return Err(format!("The models of {label} have not been read yet. Open a chat with it on the PC once.")),
        }
    };
    match outcome {
        Outcome::Found(option) => {
            let options = vec![option];
            Ok(view(&agent, &label, &options, choice::current_model(&options).as_deref(), saved))
        }
        Outcome::NoList => Err(format!("{label} does not offer a choice of models.")),
        Outcome::Failed(why) => Err(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(list: &[(&str, &str)], current: &str) -> Vec<Value> {
        vec![json!({ "id": "model", "category": "model", "type": "select", "currentValue": current,
            "options": list.iter().map(|(v, n)| json!({ "value": v, "name": n })).collect::<Vec<_>>() })]
    }

    #[test]
    fn the_table_sorts_known_families_and_leaves_the_rest_under_other() {
        assert_eq!(size_of("haiku", "Haiku"), "small");
        assert_eq!(size_of("opencode/gpt-5-mini", "GPT-5 mini"), "small");
        assert_eq!(size_of("sonnet", "Sonnet"), "medium");
        assert_eq!(size_of("google/gemini-2.5-pro", "Gemini 2.5 Pro"), "large");
        assert_eq!(size_of("google/gemini-2.5-flash-lite", "Flash Lite"), "small");
        assert_eq!(size_of("deepseek-v4", "DeepSeek V4"), "other");
    }

    #[test]
    fn a_size_offers_the_current_model_else_the_first_in_the_agents_order() {
        let o = options(&[("haiku", "Haiku"), ("gpt-mini", "GPT mini"), ("sonnet", "Sonnet"), ("opus", "Opus"), ("weird", "Weird")], "gpt-mini");
        let v = view("claude", "Claude", &o, Some("gpt-mini"), None);
        assert_eq!(v["sizes"]["small"]["value"], "gpt-mini", "the current one wins its size");
        assert_eq!(v["sizes"]["medium"]["value"], "sonnet");
        assert_eq!(v["sizes"]["large"]["value"], "opus");
        let first = view("claude", "Claude", &o, Some("sonnet"), None);
        assert_eq!(first["sizes"]["small"]["value"], "haiku", "no current of that size: the first listed");
        assert_eq!(first["size"], "medium");
        assert_eq!(view("claude", "Claude", &o, Some("weird"), None)["size"], "other");
        assert_eq!(first["models"].as_array().unwrap().len(), 5, "Advanced lists every exact model");
    }

    #[test]
    fn a_saved_model_that_is_gone_says_so() {
        let o = options(&[("haiku", "Haiku"), ("opus", "Opus")], "haiku");
        let v = view("claude", "Claude", &o, Some("haiku"), Some("sonnet-old"));
        assert!(v["notice"].as_str().unwrap().contains("sonnet-old"));
        assert!(view("claude", "Claude", &o, Some("haiku"), Some("opus"))["notice"].is_null());
    }
}

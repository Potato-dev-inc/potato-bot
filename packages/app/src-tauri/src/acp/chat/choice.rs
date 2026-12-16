//! Which model an agent offers for a name (ported from the workspace app's `acp/chat/choice.rs`).
//!
//! The adapters list their models as a `configOptions` entry (category `model`) whose values do not always match what a
//! person or a saved setting says ("claude-haiku-5-5" is the `haiku` alias). This maps a name onto the value the agent
//! really offers and never substitutes a different version: no match means no model, and the caller says so.

use serde_json::Value;

const MODEL_CATEGORY: &str = "model";
const MODEL_IDS: &[&str] = &["model"];

/// The agent's model setting (a list of choices), when it offers one.
pub fn model_group(options: &[Value]) -> Option<&Value> {
    options
        .iter()
        .find(|o| o.get("category").and_then(Value::as_str) == Some(MODEL_CATEGORY))
        .or_else(|| options.iter().find(|o| o.get("id").and_then(Value::as_str).is_some_and(|id| MODEL_IDS.contains(&id))))
        .filter(|o| o.get("options").and_then(Value::as_array).is_some_and(|list| !list.is_empty()))
}

/// The id of the model setting (what `session/set_config_option` is called with).
pub fn model_option_id(options: &[Value]) -> Option<String> {
    model_group(options).and_then(|g| g.get("id")).and_then(Value::as_str).map(str::to_string)
}

/// The model the agent reports in use.
pub fn current_model(options: &[Value]) -> Option<String> {
    model_group(options).and_then(|g| g.get("currentValue")).and_then(Value::as_str).map(str::to_string)
}

/// The models the agent offers, (value, name), in the agent's own order.
pub fn model_choices(options: &[Value]) -> Vec<(String, String)> {
    model_group(options).map(choices).unwrap_or_default()
}

/// The value the agent offers for `requested`, when it offers one. Nothing is sent.
pub fn offered_model(options: &[Value], requested: &str) -> Option<String> {
    select(model_group(options)?, requested).ok().map(|(value, _)| value)
}

fn choices(group: &Value) -> Vec<(String, String)> {
    group
        .get("options")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|option| {
                    let value = option.get("value").and_then(Value::as_str)?.to_string();
                    let name = option.get("name").and_then(Value::as_str).unwrap_or(&value).to_string();
                    Some((value, name))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Lower-case words of a model/effort name. Filler words that never distinguish a choice are dropped.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .filter(|w| !matches!(*w, "claude" | "anthropic" | "model" | "the" | "latest" | "auto" | "default" | "version"))
        .map(str::to_string)
        .collect()
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit())
}

/// Why the request did not match: the offered values, for the error text.
type Offered = String;

fn offered_text(list: &[(String, String)]) -> Offered {
    let mut names: Vec<String> = list
        .iter()
        .map(|(value, name)| if value == name { value.clone() } else { format!("{value} ({name})") })
        .collect();
    names.sort();
    names.join(", ")
}

/// Pick the offered value `requested` names. An exact value or name wins; otherwise the words must
/// identify one family, and a requested version must be present unless the agent offers only a
/// version-less alias for that family. Never substitutes a different version.
fn select(group: &Value, requested: &str) -> Result<(String, String), Offered> {
    let list = choices(group);
    let wanted = words(requested);
    if let Some(hit) = list.iter().find(|(value, _)| value.eq_ignore_ascii_case(requested.trim())) {
        return Ok(hit.clone());
    }
    if let Some(hit) = list.iter().find(|(_, name)| name.eq_ignore_ascii_case(requested.trim())) {
        return Ok(hit.clone());
    }

    let alpha: Vec<&String> = wanted.iter().filter(|w| !is_number(w)).collect();
    let numbers: Vec<&String> = wanted.iter().filter(|w| is_number(w)).collect();
    let family: Vec<&(String, String)> = list
        .iter()
        .filter(|(value, name)| {
            let candidate = words(&format!("{value} {name}"));
            !alpha.is_empty() && alpha.iter().all(|word| candidate.contains(word))
        })
        .collect();

    if family.is_empty() {
        return Err(offered_text(&list));
    }
    if numbers.is_empty() {
        return Ok(family[0].clone());
    }

    let numbers_in = |text: &str| words(text).into_iter().filter(|w| is_number(w)).collect::<Vec<_>>();
    let numbers_of = |(value, name): &(String, String)| -> Vec<String> {
        let from_value = numbers_in(value);
        if from_value.is_empty() { numbers_in(name) } else { from_value }
    };
    if let Some(hit) = family.iter().find(|choice| {
        let candidate = numbers_of(choice);
        !numbers.is_empty() && contains_sequence(&candidate, &numbers)
    }) {
        return Ok((*hit).clone());
    }
    // No versioned match. A version-less alias ("haiku") is the agent's current model for that
    // family; a different version ("haiku-4-5" for a 5.5 request) is a silent substitution, refused.
    if let Some(hit) = family.iter().find(|choice| numbers_of(choice).is_empty()) {
        return Ok((*hit).clone());
    }
    Err(offered_text(&list))
}

/// True when `wanted` appears inside `have` in order, an occurrence per element (so [5,5] does not
/// match [3,5], while [5] does).
fn contains_sequence(have: &[String], wanted: &[&String]) -> bool {
    let mut at = 0;
    for word in have {
        if at < wanted.len() && word == wanted[at] {
            at += 1;
        }
    }
    at == wanted.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn group_with(options: Value) -> Value {
        json!({ "id": "model", "category": "model", "currentValue": "sonnet", "options": options })
    }

    #[test]
    fn a_provider_prefixed_id_matches_in_any_case_but_a_different_version_does_not() {
        let g = group_with(json!([{"value": "opencode-go/deepseek-v4.1-flash", "name": "DeepSeek V4.1 Flash"}]));
        assert_eq!(select(&g, "OpenCode-Go/Deepseek-V4.1-Flash").unwrap().0, "opencode-go/deepseek-v4.1-flash");
        assert!(select(&g, "opencode-go/Deepseek-V4.1-Flash-1017").is_err(), "a different snapshot is not silently swapped in");
    }

    #[test]
    fn opencode_provider_slash_model_ids_map_to_the_offered_option_value() {
        let g = group_with(json!([
            {"value": "opencode/iceman-free", "name": "OpenCode Zen/Iceman Free"},
            {"value": "anthropic/claude-sonnet-4-5", "name": "Anthropic/Claude Sonnet 4.5"},
            {"value": "openai/gpt-5", "name": "OpenAI/GPT-5"}
        ]));
        // The saved default is written the way the agent lists it, or as the bare model.
        assert_eq!(select(&g, "openai/gpt-5").unwrap().0, "openai/gpt-5");
        assert_eq!(select(&g, "gpt-5").unwrap().0, "openai/gpt-5");
        assert_eq!(select(&g, "anthropic/claude-sonnet-4-5").unwrap().0, "anthropic/claude-sonnet-4-5");
        assert!(select(&g, "openai/gpt-6").is_err(), "an unknown model is refused, never swapped for the agent's default");
    }

    #[test]
    fn an_exact_value_wins() {
        let g = group_with(json!([{"value": "sonnet", "name": "Sonnet"}, {"value": "opus", "name": "Opus"}]));
        assert_eq!(select(&g, "opus").unwrap().0, "opus");
        assert_eq!(select(&g, "Opus").unwrap().0, "opus");
    }

    #[test]
    fn a_full_model_name_matches_the_agents_alias() {
        let g = group_with(json!([{"value": "sonnet", "name": "Sonnet"}, {"value": "haiku", "name": "Haiku"}]));
        assert_eq!(select(&g, "claude-haiku-5-5").unwrap().0, "haiku");
        assert_eq!(select(&g, "haiku 5.5").unwrap().0, "haiku");
    }

    #[test]
    fn a_versioned_name_matches_the_same_version_only() {
        let g = group_with(json!([
            {"value": "haiku-3-5", "name": "Haiku 3.5"},
            {"value": "haiku-4-5", "name": "Haiku 4.5"},
            {"value": "haiku-5-5", "name": "Haiku 5.5"}
        ]));
        assert_eq!(select(&g, "claude-haiku-5-5").unwrap().0, "haiku-5-5");
        assert_eq!(select(&g, "haiku 4.5").unwrap().0, "haiku-4-5");
    }

    #[test]
    fn a_different_version_is_refused_not_substituted() {
        let g = group_with(json!([{"value": "haiku-4-5", "name": "Haiku 4.5"}]));
        let err = select(&g, "claude-haiku-5-5").unwrap_err();
        assert!(err.contains("haiku-4-5"), "{err}");
    }

    #[test]
    fn an_effort_named_by_the_agent_is_found_by_category() {
        let g = json!({
            "id": "reasoning_effort",
            "category": "thought_level",
            "currentValue": "medium",
            "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]
        });
        assert_eq!(select(&g, "low").unwrap().0, "low");
        assert!(select(&g, "medium").is_err(), "a value it does not offer is refused");
    }
}

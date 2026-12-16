//! The model chip of a bot's chat on the phone: `GET /bots/:id/model` (the sizes, every exact model, the saved one) and
//! `POST /bots/:id/model {"model"}` (save it for the bot's chat sessions). Reading needs `watch`, changing needs `control` (the
//! gate's default for a POST). It answers from the PC's cache and any live chat only: a phone request never starts an adapter.
//! The agent is the one the bot has a saved model for, else the first agent whose models the PC has read.

use serde_json::{json, Value};

use super::gate::Ctx;
use super::http::{Request, Response};
use crate::potato::bot_settings::{saved_acp_model, AcpModel};

fn view_for(root: &std::path::Path, bot: &str) -> Value {
    // A bot with a saved model is only ever shown (and saved for) that agent: no fallback to another agent's list.
    if let Some(saved) = saved_acp_model(root, bot) {
        return crate::acp::model_view::list(&saved.agent, None, Some(&saved.model), false)
            .unwrap_or_else(|_| json!({ "agent": null, "notice": "The models are not known yet. Open a chat with this agent on the PC once." }));
    }
    for agent in crate::acp::config::builtin_agents().into_iter().map(|c| c.id) {
        if let Ok(view) = crate::acp::model_view::list(&agent, None, None, false) {
            return view;
        }
    }
    json!({ "agent": null })
}

pub fn route(ctx: &Ctx, req: &Request, seg: &[&str]) -> Response {
    let Some(s) = ctx.env.service() else {
        return Response::error(503, "not_ready", "Potato Bot is not ready yet. Try again in a moment.");
    };
    let ["bots", id, "model"] = seg else { return Response::error(404, "not_found", "There is no such route.") };
    if let Err(e) = s.require_bot(id) {
        return Response::error(404, &e.code.to_ascii_lowercase(), &e.message);
    }
    match req.method.as_str() {
        "GET" => Response::json(200, &view_for(s.root(), id)),
        "POST" => {
            let wanted = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("model").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            let now = view_for(s.root(), id);
            let asked = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("agent").and_then(Value::as_str).map(str::to_string));
            if asked.is_some_and(|a| now["agent"].as_str() != Some(a.as_str())) {
                return Response::error(409, "wrong_agent", "This bot's saved model is for a different agent.");
            }
            let Some(agent) = now["agent"].as_str() else { return Response::error(409, "no_models", "The PC has not read this agent's models yet.") };
            // Only a model the agent really offers is saved.
            let offered = now["models"].as_array().is_some_and(|l| l.iter().any(|m| m["value"] == wanted.as_str()));
            let Some(pick) = AcpModel::clean(agent, &wanted).filter(|_| offered) else { return Response::error(400, "unknown_model", "That is not a model this agent offers.") };
            match s.set_acp_model(id, Some(pick)) {
                Ok(_) => {
                    ctx.changes.bump();
                    Response::json(200, &view_for(s.root(), id))
                }
                Err(e) => Response::error(400, &e.code.to_ascii_lowercase(), &e.message),
            }
        }
        _ => Response::error(404, "not_found", "There is no such route."),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::testkit::kit;
    use crate::mobile_pairing::{Cap, Caps};
    use crate::potato::service_card_tests::rig;

    #[test]
    fn a_phone_reads_the_model_chip_and_saves_only_an_offered_model_with_the_right_ability() {
        let (rig, _fake) = rig("phone-model");
        let k = kit("phone-model", Some(rig.svc.clone()));
        let (_, full) = k.pair();
        let (_, watch) = k.pair_with(Caps::none().with(Cap::Watch, true));
        let call = |t: &str, m: &str, p: &str, b: serde_json::Value| k.authed(t, m, p, &b.to_string());
        assert_eq!(k.call("GET", "/api/bots/nimbus/model", &[], "").status, 401);
        let got = call(&watch, "GET", "/api/bots/nimbus/model", json!({}));
        assert_eq!(got.status, 200);
        assert!(got.body_json().get("agent").is_some(), "the chip hides itself on agent: null");
        assert_eq!(call(&watch, "POST", "/api/bots/nimbus/model", json!({"model": "x"})).status, 403);
        assert_eq!(call(&full, "GET", "/api/bots/ghost/model", json!({})).status, 404);
        // No model list is cached in a test run, or the model is not in it: nothing is saved either way.
        let refused = call(&full, "POST", "/api/bots/nimbus/model", json!({"model": "not-a-real-model-zzz"}));
        assert!([400, 409].contains(&refused.status), "{}", refused.status);
        assert_eq!(crate::potato::bot_settings::saved_acp_model(rig.svc.root(), "nimbus"), None);
        // A saved model whose agent has no known list: no fallback to another agent, and a save for another agent is refused.
        let pick = crate::potato::bot_settings::AcpModel::clean("no-such-agent", "keep-me").unwrap();
        rig.svc.set_acp_model("nimbus", Some(pick.clone())).unwrap();
        assert_eq!(call(&watch, "GET", "/api/bots/nimbus/model", json!({})).body_json()["agent"], json!(null));
        for body in [json!({"model": "other"}), json!({"model": "other", "agent": "codex"})] {
            assert_eq!(call(&full, "POST", "/api/bots/nimbus/model", body).status, 409);
        }
        assert_eq!(crate::potato::bot_settings::saved_acp_model(rig.svc.root(), "nimbus"), Some(pick));
    }
}

//! A bot's voice from the phone: `GET /bots/:id/persona` (the voice now, the packs to pick from, the mood),
//! `POST /bots/:id/persona {"pack"}` and `POST /bots/:id/mood/reset`. The pack is checked against the real list
//! (`store::PACKS`); the change is the PC's own `Service::set_persona`. Reading needs `watch`, changing needs `control`.

use serde_json::{json, Value};

use super::gate::Ctx;
use super::http::{Request, Response};
use crate::potato::store;

/// Name, one line, and the moods a pack can show (the plain pack has none).
fn describe(pack: &str) -> (&'static str, &'static str, &'static [&'static str]) {
    match pack {
        "fish" => ("Fish", "A playful blue whale girl with a tail, a rice bowl and moods.", &["sleepy", "hungry", "genki", "tsundere"]),
        "potato" => ("Potato", "A warm, simple everyday companion.", &[]),
        _ => ("Plain", "No persona. Short, direct answers.", &[]),
    }
}

/// `vault/state/mood.json`, only when no folder on the way is a link or junction: the bot can write in its vault,
/// so a planted link must not send the PC's read or write anywhere else.
fn mood_path(root: &std::path::Path, bot: &str) -> Option<std::path::PathBuf> {
    let brain = store::brain_dir(root, bot).ok()?;
    let state = store::state_dir(root, bot).ok()?;
    for dir in [brain.clone(), store::vault_dir(root, bot).ok()?, state.clone()] {
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return None;
        }
    }
    let file = state.join("mood.json");
    if std::fs::symlink_metadata(&file).is_ok_and(|m| !m.file_type().is_file()) {
        return None;
    }
    Some(file)
}

/// The mood the bot is in now, when it has one (a plain bot or a new bot has none yet). Only a word the brain knows.
fn mood_of(root: &std::path::Path, bot: &str) -> Value {
    let read = mood_path(root, bot).and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let Some(v) = read else { return Value::Null };
    match v.get("mood").and_then(Value::as_str).filter(|m| describe("fish").2.contains(m)) {
        Some(m) => json!({ "mood": m, "intensity": v.get("intensity").and_then(Value::as_u64).unwrap_or(1).clamp(1, 3) }),
        None => Value::Null,
    }
}

fn reset_mood(root: &std::path::Path, bot: &str, now_ms: u64) -> std::io::Result<()> {
    let Some(path) = mood_path(root, bot) else { return Err(std::io::Error::other("no folder")) };
    let at = chrono::DateTime::from_timestamp_millis(now_ms as i64).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    // The brain's neutral numbers (potato-brain mood.ts: resetMood); it derives the word from the clock on the next turn.
    let neutral = json!({ "mood": "genki", "intensity": 2, "energy": 60, "hunger": 30, "lastTick": at, "lastMoodChange": at, "overrideTurns": 0 });
    // Atomic: a temp file then a rename, which replaces a link at mood.json instead of writing through it.
    crate::secure_file::write_private(&path, &(serde_json::to_string_pretty(&neutral).unwrap_or_default() + "
")).map_err(std::io::Error::other)
}

pub fn route(ctx: &Ctx, req: &Request, seg: &[&str]) -> Response {
    let Some(s) = ctx.env.service() else {
        return Response::error(503, "not_ready", "Potato Bot is not ready yet. Try again in a moment.");
    };
    let id = match seg {
        ["bots", id, ..] => *id,
        _ => return Response::error(404, "not_found", "There is no such route."),
    };
    let bot = match s.require_bot(id) {
        Ok(b) => b,
        Err(e) => return Response::error(404, &e.code.to_ascii_lowercase(), &e.message),
    };
    let packs = || -> Vec<Value> {
        store::PACKS.iter().map(|p| { let (name, line, moods) = describe(p); json!({ "id": p, "name": name, "line": line, "moods": moods, "plain": *p == "pro" }) }).collect()
    };
    match (req.method.as_str(), seg) {
        ("GET", ["bots", _, "persona"]) => Response::json(200, &json!({ "current": bot.talk_persona, "packs": packs(), "mood": mood_of(s.root(), id) })),
        ("POST", ["bots", _, "persona"]) => {
            let pack = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("pack").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            if !store::valid_pack(&pack) {
                return Response::error(400, "unknown_persona", "That is not a persona this bot can use.");
            }
            match s.set_persona(id, &pack) {
                Ok(b) => {
                    ctx.changes.bump();
                    Response::json(200, &json!({ "current": b.talk_persona, "mood": mood_of(s.root(), id) }))
                }
                Err(e) => Response::error(400, &e.code.to_ascii_lowercase(), &e.message),
            }
        }
        ("POST", ["bots", _, "mood", "reset"]) => match reset_mood(s.root(), id, ctx.env.now_ms()) {
            Ok(()) => {
                ctx.changes.bump();
                Response::json(200, &json!({ "ok": true, "mood": mood_of(s.root(), id) }))
            }
            Err(_) => Response::error(500, "internal", "Could not reset the mood."),
        },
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
    fn a_phone_reads_and_changes_a_bot_persona_with_the_right_ability_and_only_real_packs() {
        let (rig, _fake) = rig("phone-persona");
        let k = kit("phone-persona", Some(rig.svc.clone()));
        let (_, full) = k.pair();
        let (_, watch) = k.pair_with(Caps::none().with(Cap::Watch, true));
        let call = |t: &str, m: &str, p: &str, b: serde_json::Value| k.authed(t, m, p, &b.to_string());
        // No token, no answer.
        assert_eq!(k.call("GET", "/api/bots/nimbus/persona", &[], "").status, 401);
        let got = call(&full, "GET", "/api/bots/nimbus/persona", json!({})).body_json();
        assert_eq!(got["packs"].as_array().unwrap().len(), 3);
        assert!(got["packs"].as_array().unwrap().iter().any(|p| p["plain"] == true));
        // A phone that may only watch can read, not change.
        assert_eq!(call(&watch, "GET", "/api/bots/nimbus/persona", json!({})).status, 200);
        assert_eq!(call(&watch, "POST", "/api/bots/nimbus/persona", json!({"pack": "pro"})).status, 403);
        assert_eq!(call(&watch, "POST", "/api/bots/nimbus/mood/reset", json!({})).status, 403);
        // An unknown pack (or a path) is refused and nothing changes.
        for bad in ["wizard", "../x", "", "Fish"] {
            assert_eq!(call(&full, "POST", "/api/bots/nimbus/persona", json!({"pack": bad})).status, 400, "{bad}");
        }
        assert_eq!(call(&full, "GET", "/api/bots/ghost/persona", json!({})).status, 404);
        // A real pack is saved the way the PC saves it.
        let r = call(&full, "POST", "/api/bots/nimbus/persona", json!({"pack": "pro"}));
        assert_eq!((r.status, r.body_json()["current"].clone()), (200, json!("pro")));
        assert_eq!(rig.svc.require_bot_exists("nimbus").is_ok(), true);
        assert_eq!(call(&full, "GET", "/api/bots/nimbus/persona", json!({})).body_json()["current"], "pro");
        // Reset mood writes the neutral numbers.
        assert_eq!(call(&full, "POST", "/api/bots/nimbus/mood/reset", json!({})).status, 200);
        let text = std::fs::read_to_string(crate::potato::store::vault_dir(rig.svc.root(), "nimbus").unwrap().join("state").join("mood.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!((v["hunger"].as_f64(), v["energy"].as_f64(), v["overrideTurns"].as_u64()), (Some(30.0), Some(60.0), Some(0)));
    }

    #[cfg(windows)]
    #[test]
    fn a_mood_reset_never_writes_through_a_link_in_the_vault() {
        let (rig, _fake) = rig("phone-persona-link");
        let k = kit("phone-persona-link", Some(rig.svc.clone()));
        let (_, full) = k.pair();
        let state = crate::potato::store::state_dir(rig.svc.root(), "nimbus").unwrap();
        let outside = std::env::temp_dir().join(format!("pm-persona-outside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&outside).unwrap();
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir_all(state.parent().unwrap()).unwrap();
        // A junction needs no admin right, like one a bot could make in its own vault.
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&state).arg(&outside).output().unwrap();
        assert!(made.status.success());
        assert_eq!(k.authed(&full, "POST", "/api/bots/nimbus/mood/reset", "{}").status, 500);
        assert!(!outside.join("mood.json").exists());
        std::fs::write(outside.join("mood.json"), r#"{"mood":"hungry"}"#).unwrap();
        assert_eq!(k.authed(&full, "GET", "/api/bots/nimbus/persona", "").body_json()["mood"], json!(null));
        let _ = std::fs::remove_dir(&state);
        let _ = std::fs::remove_dir_all(&outside);
    }
}

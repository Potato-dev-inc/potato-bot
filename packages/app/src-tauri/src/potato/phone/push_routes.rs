//! Web push for a phone: `GET /push/key`, `POST /push/subscribe`, `DELETE /push/subscribe`, `POST /push/presence`, `GET|POST /push/prefs`.
//! The Android app reads `GET /push/inbox` and turns it on with `POST /push/native` instead.
//! The PC sends the pushes itself with its own VAPID key (RFC 8030/8291/8292); there is no hosted service.
//! A subscription belongs to the device whose token made the request, never to a device named in the body.

use serde_json::{json, Value};

use super::gate::{Caller, Ctx};
use super::http::{Request, Response};
use crate::push::store::Subscription;

pub fn route(ctx: &Ctx, req: &Request, seg: &[&str], who: &Caller) -> Response {
    let Some(hub) = ctx.env.push() else {
        return Response::error(503, "push_unavailable", "Notifications are not ready on the PC yet.");
    };
    let now = ctx.env.now_ms();
    match (req.method.as_str(), seg) {
        ("GET", ["push", "key"]) => Response::json(200, &json!({ "publicKey": hub.vapid().public_key_b64url() })),
        ("POST", ["push", "subscribe"]) => {
            let v: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Response::error(400, "bad_request", "That is not a push subscription."),
            };
            let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or("").to_string();
            let sub = Subscription {
                endpoint: text(v.get("endpoint")),
                p256dh: text(v.pointer("/keys/p256dh")),
                auth: text(v.pointer("/keys/auth")),
                created_at: now / 1000,
            };
            match hub.store().lock().upsert(&who.device_id, sub) {
                Ok(()) => Response::json(200, &json!({ "ok": true })),
                Err(why) => Response::error(400, "invalid_subscription", &format!("That push address is not accepted: {why}.")),
            }
        }
        ("DELETE", ["push", "subscribe"]) => {
            let removed = hub.store().lock().remove(&who.device_id).unwrap_or(false);
            Response::json(200, &json!({ "ok": true, "removed": removed }))
        }
        ("POST", ["push", "presence"]) => {
            let visible = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("visible").and_then(Value::as_bool)).unwrap_or(false);
            hub.set_visible(&who.device_id, visible, now);
            Response::json(200, &json!({ "ok": true }))
        }
        // A phone reads and changes only its own device's switch: the id comes from its token, never from the body.
        ("GET", ["push", "prefs"]) => {
            let store = hub.store().lock();
            Response::json(200, &json!({ "subscribed": store.subscribed(&who.device_id), "hideDetails": store.hides_details(&who.device_id) }))
        }
        ("POST", ["push", "prefs"]) => {
            let Some(hide) = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("hideDetails").and_then(Value::as_bool)) else {
                return Response::error(400, "bad_request", "Say hideDetails: true or false.");
            };
            match hub.store().lock().set_hide_details(&who.device_id, hide) {
                Ok(true) => Response::json(200, &json!({ "ok": true, "hideDetails": hide })),
                Ok(false) => Response::error(409, "not_subscribed", "Turn notifications on for this phone first."),
                Err(_) => Response::error(500, "internal", "Could not save that."),
            }
        }
        // The Android app has no Web Push: it turns its inbox on here and reads `GET /push/inbox?since=N`
        // (no `since`: only the newest number, so a first look never replays old alerts).
        ("POST", ["push", "native"]) => {
            let Some(on) = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v.get("enabled").and_then(Value::as_bool)) else {
                return Response::error(400, "bad_request", "Say enabled: true or false.");
            };
            match hub.store().lock().set_native(&who.device_id, on) {
                Ok(()) => Response::json(200, &json!({ "ok": true, "enabled": on })),
                Err(_) => Response::error(500, "internal", "Could not save that."),
            }
        }
        ("GET", ["push", "inbox"]) => {
            let (native, hide) = {
                let store = hub.store().lock();
                (store.is_native(&who.device_id), store.hides_details(&who.device_id))
            };
            // Only a phone that switched its inbox on reads it; the app stops asking on 403.
            if !native {
                return Response::error(403, "notifications_off", "Notifications are off for this phone.");
            }
            let since = req.query_param("since").and_then(|v| v.parse::<u64>().ok());
            let (items, head) = hub.inbox_since(since.unwrap_or(u64::MAX), hide);
            let items: Vec<Value> = items
                .into_iter()
                .map(|i| json!({ "seq": i.seq, "title": i.title, "body": i.body, "bot": i.bot, "room": i.room }))
                .collect();
            Response::json(200, &json!({ "head": head, "items": items, "hideDetails": hide }))
        }
        _ => Response::error(404, "not_found", "There is no such route."),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::testkit::kit;
    use crate::push::hub::testing::{hub_with, FakeDirectory};
    use crate::push::store::test_subscription;

    #[test]
    fn a_phone_flips_only_its_own_hide_switch_and_the_body_goes_empty() {
        let k = kit("push-prefs", None);
        let (id_a, tok_a) = k.pair();
        let (id_b, tok_b) = k.pair();
        let dir = Arc::new(FakeDirectory::new(&[(tok_a.as_str(), id_a.as_str()), (tok_b.as_str(), id_b.as_str())]));
        let hub = Arc::new(hub_with("route-prefs", dir));
        *k.env.push.lock() = Some(hub.clone());
        let sub = |a: &str| serde_json::json!({ "endpoint": "https://fcm.googleapis.com/fcm/send/x", "keys": { "p256dh": test_subscription(a).0.p256dh, "auth": test_subscription(a).0.auth } }).to_string();
        // Not subscribed yet: the switch is refused, nothing is stored.
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/prefs", r#"{"hideDetails":true}"#).status, 409);
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/subscribe", &sub("https://fcm.googleapis.com/fcm/send/x")).status, 200);
        assert_eq!(k.authed(&tok_b, "POST", "/api/push/subscribe", &sub("https://fcm.googleapis.com/fcm/send/y")).status, 200);
        let off = k.authed(&tok_a, "GET", "/api/push/prefs", "").body_json();
        assert_eq!((off["subscribed"].as_bool(), off["hideDetails"].as_bool()), (Some(true), Some(false)));
        // A body naming another device changes nothing for it: the id is the token's.
        let flip = format!(r#"{{"hideDetails":true,"deviceId":"{id_b}"}}"#);
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/prefs", &flip).status, 200);
        assert!(hub.store().lock().hides_details(&id_a) && !hub.store().lock().hides_details(&id_b));
        assert_eq!(k.authed(&tok_b, "GET", "/api/push/prefs", "").body_json()["hideDetails"], false);
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/prefs", r#"{"hideDetails":"yes"}"#).status, 400);
        // A's alert has no text; B's still does.
        let ds = hub.alert_deliveries("A needs you", "Deploy", "t", "a", None, 1);
        let body_of = |id: &str| -> serde_json::Value { serde_json::from_slice(&ds.iter().find(|d| d.device_id == id).unwrap().payload).unwrap() };
        assert_eq!(body_of(&id_a)["body"], "");
        assert_eq!(body_of(&id_b)["body"], "Deploy");
        // No token, no answer.
        assert_eq!(k.call("POST", "/api/push/prefs", &[], r#"{"hideDetails":false}"#).status, 401);
        // Turning notifications off forgets the switch.
        assert_eq!(k.authed(&tok_a, "DELETE", "/api/push/subscribe", "").status, 200);
        assert!(!hub.store().lock().hides_details(&id_a));
    }

    #[test]
    fn the_android_inbox_needs_a_token_hides_text_per_phone_and_starts_at_now() {
        let k = kit("push-inbox", None);
        let (id_a, tok_a) = k.pair();
        let (id_b, tok_b) = k.pair();
        let dir = Arc::new(FakeDirectory::new(&[(tok_a.as_str(), id_a.as_str()), (tok_b.as_str(), id_b.as_str())]));
        let hub = Arc::new(hub_with("route-inbox", dir));
        *k.env.push.lock() = Some(hub.clone());
        // No token, no inbox.
        assert_eq!(k.call("GET", "/api/push/inbox", &[], "").status, 401);
        // Not switched on: no inbox (the app stops asking).
        assert_eq!(k.authed(&tok_a, "GET", "/api/push/inbox", "").status, 403);
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/native", r#"{"enabled":true}"#).status, 200);
        assert_eq!(k.authed(&tok_b, "POST", "/api/push/native", r#"{"enabled":true}"#).status, 200);
        // The first look has no `since`: the newest number and no old alerts.
        hub.note_alert("Nimbus", "Old news", "nimbus", None);
        let first = k.authed(&tok_a, "GET", "/api/push/inbox", "").body_json();
        assert_eq!(first["items"].as_array().unwrap().len(), 0);
        let head = first["head"].as_u64().unwrap();
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/native", r#"{"enabled":"yes"}"#).status, 400);
        assert_eq!(k.authed(&tok_a, "GET", "/api/push/prefs", "").body_json()["subscribed"], true);
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/prefs", r#"{"hideDetails":true}"#).status, 200);
        hub.note_alert("Nimbus", "Deploy now?
second line", "nimbus", Some("r0123456789ab"));
        let path = format!("/api/push/inbox?since={head}");
        let hidden = k.authed(&tok_a, "GET", &path, "").body_json();
        let shown = k.authed(&tok_b, "GET", &path, "").body_json();
        assert_eq!(hidden["hideDetails"], true);
        let (h, s) = (&hidden["items"][0], &shown["items"][0]);
        assert_eq!((h["title"].as_str(), h["body"].as_str(), h["room"].as_str(), h["bot"].as_str()), (Some("Nimbus"), Some(""), Some("r0123456789ab"), Some("nimbus")));
        assert_eq!(s["body"], "Deploy now?");
        // Nothing new after the head it reported.
        let again = format!("/api/push/inbox?since={}", hidden["head"]);
        assert_eq!(k.authed(&tok_a, "GET", &again, "").body_json()["items"].as_array().unwrap().len(), 0);
        // Switching off forgets the phone and its hide switch; the inbox closes.
        assert_eq!(k.authed(&tok_a, "POST", "/api/push/native", r#"{"enabled":false}"#).status, 200);
        let prefs = k.authed(&tok_a, "GET", "/api/push/prefs", "").body_json();
        assert_eq!((prefs["subscribed"].as_bool(), prefs["hideDetails"].as_bool()), (Some(false), Some(false)));
        assert_eq!(k.authed(&tok_a, "GET", "/api/push/inbox", "").status, 403);
        // A phone without the watch ability, and a forgotten phone, get nothing.
        let (_, answer_only) = k.pair_with(crate::mobile_pairing::Caps::none().with(crate::mobile_pairing::Cap::Answer, true));
        assert_eq!(k.authed(&answer_only, "GET", "/api/push/inbox", "").status, 403);
        k.pairing.lock().revoke_phone_device(&id_b).unwrap();
        let gone = k.authed(&tok_b, "GET", "/api/push/inbox", "");
        assert_eq!(gone.status, 401);
        assert!(!String::from_utf8_lossy(&gone.body).contains("Nimbus"));
    }
}

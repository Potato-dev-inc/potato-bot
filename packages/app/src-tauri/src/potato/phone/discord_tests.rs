//! The Discord door: ticket checks (made by the Worker's own code, cross-checked with fixed vectors) and the route through the real gate.

use std::sync::Arc;

use super::discord::*;
use super::testkit::kit;

const KEY: &str = "ticket-key-for-tests";
const HOST: &str = "quiet-sky-1234.trycloudflare.com";
const NONCE: &str = "00112233445566778899aabbccddeeff";
const NOW: u64 = 1_999_999_990;
const EXP: u64 = 2_000_000_000;

fn ticket(nonce: &str, exp: u64, host: &str, challenge: &str) -> String {
    format!("{nonce}.{exp}.{challenge}.{}", sign(KEY, nonce, exp, host, challenge))
}

#[test]
fn the_signature_matches_the_one_the_worker_makes() {
    // Produced by worker.js (hmacHex) for the same fields: a mismatch here means the two sides drifted apart.
    assert_eq!(sign(KEY, NONCE, EXP, HOST, "-"), "d82f86c386260cb69685029e9dd58721dd1f209b92f1751203eada917396813c");
}

#[test]
fn a_good_ticket_passes_and_a_bad_signature_does_not() {
    let t = ticket(NONCE, EXP, HOST, "-");
    assert_eq!(verify(KEY, HOST, &t, None, NOW).unwrap().nonce, NONCE);
    let mut flipped = t.clone();
    flipped.replace_range(flipped.len() - 1.., if t.ends_with('0') { "1" } else { "0" });
    assert_eq!(verify(KEY, HOST, &flipped, None, NOW), Err(TicketFail::BadSignature));
    assert_eq!(verify("another-key", HOST, &t, None, NOW), Err(TicketFail::BadSignature));
}

#[test]
fn a_ticket_made_for_another_host_is_refused() {
    let t = ticket(NONCE, EXP, "other-name.trycloudflare.com", "-");
    assert_eq!(verify(KEY, HOST, &t, None, NOW), Err(TicketFail::BadSignature));
}

#[test]
fn an_expired_or_too_far_ahead_ticket_is_refused() {
    let t = ticket(NONCE, EXP, HOST, "-");
    assert_eq!(verify(KEY, HOST, &t, None, EXP + 1), Err(TicketFail::Expired));
    assert!(verify(KEY, HOST, &t, None, EXP).is_ok());
    assert_eq!(verify(KEY, HOST, &t, None, EXP - 500), Err(TicketFail::Expired));
}

#[test]
fn junk_is_malformed() {
    for bad in ["", "a.b.c", "x.y.z.w", &"a".repeat(500), "00112233445566778899aabbccddeeff.notanumber.-.00"] {
        assert_eq!(verify(KEY, HOST, bad, None, NOW), Err(TicketFail::Malformed), "{bad}");
    }
}

#[test]
fn a_ticket_with_a_challenge_needs_the_secret_it_came_from() {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let verifier = "v".repeat(43);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    assert_eq!(challenge.len(), 43);
    let t = ticket(NONCE, EXP, HOST, &challenge);
    assert_eq!(verify(KEY, HOST, &t, None, NOW), Err(TicketFail::BadProof));
    assert_eq!(verify(KEY, HOST, &t, Some(&"w".repeat(43)), NOW), Err(TicketFail::BadProof));
    assert_eq!(verify(KEY, HOST, &t, Some("short"), NOW), Err(TicketFail::BadProof));
    assert_eq!(verify(KEY, HOST, &t, Some(&verifier), NOW).unwrap().challenge.as_deref(), Some(challenge.as_str()));
}

#[test]
fn a_nonce_works_once_and_is_remembered_across_a_restart() {
    let dir = std::env::temp_dir().join(format!("pm-discord-nonce-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("nonces.json");
    let t = ticket(NONCE, EXP, HOST, "-");
    let gate = DiscordGate::new(|| Some(KEY.to_string()), Some(file.clone()));
    assert!(gate.check(HOST, &t, None, NOW).is_ok());
    assert_eq!(gate.check(HOST, &t, None, NOW), Err(TicketFail::Replay));
    let after_restart = DiscordGate::new(|| Some(KEY.to_string()), Some(file));
    assert_eq!(after_restart.check(HOST, &t, None, NOW), Err(TicketFail::Replay));
    // Spent nonces are dropped once their ticket could not pass anyway.
    let later = ticket("ffeeddccbbaa99887766554433221100", EXP + 500, HOST, "-");
    assert!(after_restart.check(HOST, &later, None, EXP + 400).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_key_means_nobody_gets_in() {
    let gate = DiscordGate::new(|| None, None);
    assert_eq!(gate.check(HOST, &ticket(NONCE, EXP, HOST, "-"), None, NOW), Err(TicketFail::BadSignature));
    assert!(!gate.has_key());
}

// ---- the route, through the real gate ------------------------------------------------------------------------------

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn with_gate(name: &str) -> super::testkit::Kit {
    let k = kit(name, None);
    *k.env.discord.lock() = Some(Arc::new(DiscordGate::new(|| Some(KEY.to_string()), None)));
    k.env.hosts.lock().tunnel = Some(HOST.to_string());
    k
}

fn fresh(nonce: &str, host: &str) -> String {
    ticket(nonce, now_secs() + 60, host, "-")
}

#[test]
fn a_good_ticket_gives_the_same_session_a_pairing_code_gives() {
    let k = with_gate("discord-good");
    let t = fresh("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", HOST);
    let r = k.call("GET", &format!("/_pm/discord-login?t={t}"), &[("host", HOST)], "");
    assert_eq!(r.status, 302);
    let loc = r.headers.iter().find(|(n, _)| n == "Location").map(|(_, v)| v.clone()).unwrap();
    let code = loc.strip_prefix("/#/discord/").expect("fragment route");
    assert!(!loc.contains("token"), "the address carries a code, never the session");
    let x = k.call("POST", "/api/discord/exchange", &[("host", HOST)], &format!("{{\"code\":\"{code}\"}}"));
    assert_eq!(x.status, 200);
    let session = x.body_json();
    assert_eq!(k.call("POST", "/api/discord/exchange", &[("host", HOST)], &format!("{{\"code\":\"{code}\"}}")).status, 403, "a code works once");
    // The token it gives is a real device token with every ability, like a pairing.
    let me = k.authed(session["token"].as_str().unwrap(), "GET", "/api/me", "");
    assert_eq!(me.status, 200, "{}", String::from_utf8_lossy(&me.body));
    assert_eq!(k.pairing.lock().phone_devices().len(), 1);
    let name = k.pairing.lock().phone_devices()[0].name.clone();
    assert!(name.starts_with("Discord: Phone, "), "{name}");
    // The same link cannot be used twice, and nothing else paired.
    let again = k.call("GET", &format!("/_pm/discord-login?t={t}"), &[("host", HOST)], "");
    assert_eq!(again.status, 403);
    assert_eq!(k.pairing.lock().phone_devices().len(), 1);
}

#[test]
fn a_swap_code_runs_out_and_a_guess_gets_nothing() {
    let gate = DiscordGate::new(|| Some(KEY.to_string()), None);
    let code = gate.stash(serde_json::json!({ "token": "x" }), 100);
    assert!(gate.redeem("nope", 100).is_none());
    assert!(gate.redeem(&code, 161).is_none(), "60 seconds");
    let code = gate.stash(serde_json::json!({ "token": "x" }), 100);
    assert!(gate.redeem(&code, 160).is_some());
    assert!(gate.redeem(&code, 160).is_none());
}

#[test]
fn a_ticket_for_another_host_or_with_a_bad_signature_gets_nobody_in() {
    let k = with_gate("discord-bad");
    let other = fresh("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "elsewhere.trycloudflare.com");
    assert_eq!(k.call("GET", &format!("/_pm/discord-login?t={other}"), &[("host", HOST)], "").status, 403);
    assert_eq!(k.call("GET", "/_pm/discord-login?t=nonsense", &[("host", HOST)], "").status, 403);
    assert_eq!(k.call("GET", "/_pm/discord-login", &[("host", HOST)], "").status, 403);
    assert!(k.pairing.lock().phone_devices().is_empty());
}

#[test]
fn an_expired_ticket_gets_nobody_in() {
    let k = with_gate("discord-old");
    let t = ticket("cccccccccccccccccccccccccccccccc", now_secs() - 5, HOST, "-");
    assert_eq!(k.call("GET", &format!("/_pm/discord-login?t={t}"), &[("host", HOST)], "").status, 403);
    assert!(k.pairing.lock().phone_devices().is_empty());
}

#[test]
fn without_setup_the_door_is_closed_and_the_host_check_still_applies() {
    let k = kit("discord-off", None);
    assert_eq!(k.call("GET", "/_pm/discord-login?t=x", &[], "").status, 404);
    let k = with_gate("discord-host");
    assert_eq!(k.call("GET", "/_pm/discord-login?t=x", &[("host", "evil.example.com")], "").status, 421);
    assert_eq!(k.call("POST", "/_pm/discord-login?t=x", &[("host", HOST)], "").status, 405);
}

#[test]
fn a_flood_of_wrong_tickets_is_slowed_down() {
    let k = with_gate("discord-flood");
    let codes: Vec<u16> = (0..30).map(|_| k.call("GET", "/_pm/discord-login?t=nonsense", &[("host", HOST)], "").status).collect();
    assert!(codes.contains(&429));
    assert!(!codes.contains(&302));
}

/// Cross-language proof: a ticket the real Worker code made (written by the proof harness) is accepted by this door.
/// Runs only when PM_DISCORD_TICKET_FILE points at that file (see docs/evidence-1208-discord).
#[test]
fn a_ticket_made_by_the_real_worker_is_accepted_end_to_end() {
    let Ok(file) = std::env::var("PM_DISCORD_TICKET_FILE") else { return };
    let proof: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let k = kit("discord-xlang", None);
    let key = proof["ticketKey"].as_str().unwrap().to_string();
    *k.env.discord.lock() = Some(Arc::new(DiscordGate::new(move || Some(key.clone()), None)));
    let host = proof["host"].as_str().unwrap();
    k.env.hosts.lock().tunnel = Some(host.to_string());
    let url = proof["location"].as_str().unwrap();
    let path = url.split_once(host).unwrap().1;
    let first = k.call("GET", path, &[("host", host)], "");
    assert_eq!(first.status, 302);
    assert!(first.headers.iter().any(|(n, v)| n == "Location" && v.starts_with("/#/discord/")));
    assert_eq!(k.call("GET", path, &[("host", host)], "").status, 403, "the same ticket twice");
    assert_eq!(k.pairing.lock().phone_devices().len(), 1);
}

// ---- one device per browser, and a cap -----------------------------------------------------------------------------

/// Signs in once (a fresh ticket), optionally from a browser holding `cookie`. Returns the device id and token of the session.
fn sign_in(k: &super::testkit::Kit, n: u32, cookie: Option<&str>, ua: &str) -> (String, String, String) {
    let t = fresh(&format!("{n:032x}"), HOST);
    let mut headers = vec![("host", HOST), ("user-agent", ua)];
    let jar = cookie.map(|c| format!("pm_dd={c}"));
    if let Some(j) = &jar {
        headers.push(("cookie", j.as_str()));
    }
    let r = k.call("GET", &format!("/_pm/discord-login?t={t}"), &headers, "");
    assert_eq!(r.status, 302);
    let set = r.headers.iter().find(|(n, _)| n == "Set-Cookie").map(|(_, v)| v.clone()).expect("the browser is told its device");
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax") && set.contains("Path=/_pm/discord-login"), "{set}");
    assert!(!set.contains("token"));
    let id = set.strip_prefix("pm_dd=").unwrap().split(';').next().unwrap().to_string();
    let loc = r.headers.iter().find(|(n, _)| n == "Location").map(|(_, v)| v.clone()).unwrap();
    let x = k.call("POST", "/api/discord/exchange", &[("host", HOST)], &format!("{{\"code\":\"{}\"}}", loc.strip_prefix("/#/discord/").unwrap()));
    (id, x.body_json()["token"].as_str().unwrap().to_string(), set)
}

fn me(k: &super::testkit::Kit, token: &str) -> u16 {
    k.authed(token, "GET", "/api/me", "").status
}

const ANDROID: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/120 Mobile Safari/537.36";

#[test]
fn the_same_browser_signing_in_again_keeps_one_device_and_the_old_token_stops() {
    let k = with_gate("discord-reuse");
    let (id, first, _) = sign_in(&k, 1, None, ANDROID);
    assert_eq!(me(&k, &first), 200);
    let (again, second, _) = sign_in(&k, 2, Some(&id), ANDROID);
    assert_eq!(again, id, "same device");
    assert_eq!(k.pairing.lock().phone_devices().len(), 1);
    assert_eq!(me(&k, &first), 401, "the replaced token is dead");
    assert_eq!(me(&k, &second), 200);
    let name = k.pairing.lock().phone_devices()[0].name.clone();
    assert!(name.starts_with("Discord: Android, "), "{name}");
}

#[test]
fn a_cookie_naming_a_pairing_code_device_or_junk_makes_a_new_device_instead() {
    let k = with_gate("discord-cookie");
    let (paired, token) = k.pair();
    let (id, _, _) = sign_in(&k, 1, Some(&paired), ANDROID);
    assert_ne!(id, paired, "a QR-paired phone is never taken over");
    assert_eq!(me(&k, &token), 200, "and its token still works");
    let (other, _, _) = sign_in(&k, 2, Some("not-a-device"), ANDROID);
    assert_ne!(other, "not-a-device");
    assert_eq!(k.pairing.lock().phone_devices().len(), 3);
}

#[test]
fn only_five_discord_devices_are_kept_and_the_least_recently_seen_go() {
    let k = with_gate("discord-cap");
    let mut signed = Vec::new();
    for n in 1..=5 {
        let (id, token, _) = sign_in(&k, n, None, ANDROID);
        k.pairing.lock().set_last_seen_for_test(&id, 1_000 + n as u64);
        signed.push((id, token));
    }
    let (paired, paired_token) = k.pair();
    assert_eq!(k.pairing.lock().phone_devices().len(), 6);
    let (_, sixth, _) = sign_in(&k, 6, None, "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)");
    let ids: Vec<String> = k.pairing.lock().phone_devices().into_iter().map(|d| d.id).collect();
    assert_eq!(ids.len(), 6, "five Discord devices and the paired one");
    assert!(!ids.contains(&signed[0].0), "the oldest went");
    assert!(ids.contains(&paired), "a QR-paired phone is not counted or removed");
    assert_eq!(me(&k, &signed[0].1), 401);
    assert_eq!(me(&k, &signed[1].1), 200);
    assert_eq!(me(&k, &sixth), 200);
    assert_eq!(me(&k, &paired_token), 200);
    assert!(k.pairing.lock().phone_devices().iter().any(|d| d.name.starts_with("Discord: iPhone, ")));
}

#[test]
fn removing_a_discord_device_signs_it_out_and_its_browser_gets_a_new_one_next_time() {
    let k = with_gate("discord-remove");
    let (id, token, _) = sign_in(&k, 1, None, ANDROID);
    assert!(k.pairing.lock().revoke_phone_device(&id).unwrap());
    assert_eq!(me(&k, &token), 401);
    let (again, token2, _) = sign_in(&k, 2, Some(&id), ANDROID);
    assert_ne!(again, id, "the removed device is not brought back");
    assert_eq!(me(&k, &token2), 200);
}

#[test]
fn signing_in_again_keeps_the_persons_choice_about_controlling_the_computer() {
    let k = with_gate("discord-control");
    let (id, _, _) = sign_in(&k, 1, None, ANDROID);
    assert!(k.pairing.lock().phone_control_ids().contains(&id), "a new device starts with the yes, like a pairing");
    k.pairing.lock().set_phone_control(&id, false).unwrap();
    k.env.hub.revoke_phone_control(&id);
    let (_, _, _) = sign_in(&k, 2, Some(&id), ANDROID);
    assert!(!k.pairing.lock().phone_control_ids().contains(&id));
    assert!(!k.env.hub.phone_may_control(&id), "the screen hub was not switched back on");
}

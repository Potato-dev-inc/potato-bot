//! The Vault on a card, in the engine. Fakes only. What it shows: a saved login signs in only for the card's exact site and only
//! the owner's click (or the item's own "without asking" switch) does it; a payment card is filled only when the page in front is
//! the card's site, only by the owner's click, and the number is nowhere but the page tool's stdin; an identity is handed over
//! only after the owner allowed that bot; no secret is in the thread, the card, the brain's inbox, the log or any file.

use std::path::Path;

use serde_json::{json, Value};

use super::cards::{self, State};
use super::login;
use super::pay;
use super::sandbox::Recorded;
use super::service_card_tests::{code, ok, one_card, open, rig, tool, DM};
use super::service_tests::Rig;
use super::store::{self, MsgKind};
use super::vault::{self, Input, Kind};

const PASSWORD: &str = "fake-pw-Zq81x";
const CARD: &str = "4242424242424242";
const CVC: &str = "737";
const SITE: &str = "https://login.example.com";
const SHOP: &str = "https://shop.example.com";
const SIGNED_IN: &str = r#"{"ok":true,"submitted":true,"origin":"https://login.example.com","clearedFromPage":false,"loginBoxStillShown":false,"stillOnPage":false}"#;
const PAID: &str = r#"{"ok":true,"submitted":true,"clearedFromPage":true}"#;

fn up(name: &str) -> (Rig, std::sync::Arc<super::sandbox::FakeSandbox>) {
    let (rig, fake) = rig(name);
    super::sandbox::Sandbox::start(&*fake).unwrap();
    // The two hard switches are off in the app; the tests of what is behind them turn them on here.
    rig.svc.set_vault_switches(true, true);
    (rig, fake)
}

fn origin(o: &str) -> String {
    json!({"ok": true, "origin": o}).to_string()
}

fn store() -> &'static dyn crate::secrets::SecretBackend {
    crate::secrets::backend()
}

fn save(rig: &Rig, input: Input) -> vault::Item {
    vault::save_item(&rig.root, store(), input, 1).unwrap()
}

fn login_item(rig: &Rig, site: &str, auto: bool) -> vault::Item {
    save(rig, Input { kind: Some(Kind::Login), title: "Example".into(), site: Some(site.into()), username: Some("pat@example.com".into()), password: Some(PASSWORD.into()), auto_sign_in: auto, ..Input::default() })
}

fn card_item(rig: &Rig) -> vault::Item {
    save(rig, Input { kind: Some(Kind::Card), title: "Test card".into(), number: Some(CARD.into()), exp: Some("03/2030".into()), cvc: Some(CVC.into()), ..Input::default() })
}

fn identity_item(rig: &Rig, title: &str) -> vault::Item {
    save(rig, Input { kind: Some(Kind::Identity), title: title.into(), full_name: Some("Pat Example".into()), email: Some("pat@example.com".into()), ..Input::default() })
}

fn ask_login(rig: &Rig, id: &str) -> Value {
    tool(rig, DM, id, login::TOOL, json!({"site": "login.example.com", "why": "to read your orders"}))
}

fn ask_pay(rig: &Rig, id: &str) -> Value {
    tool(rig, DM, id, pay::TOOL, json!({"site": "shop.example.com/checkout?x=1", "amount": "$12.50"}))
}

fn all_text(dir: &Path, out: &mut String) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all_text(&path, out);
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
}

/// Whether `secret` is in `text`. A short code sits by chance inside timestamps and ids, so it counts only as a value of its
/// own: no letter or digit right before or after it.
fn holds(text: &str, secret: &str) -> bool {
    let joined = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(secret).any(|(at, _)| secret.len() >= 5 || !(joined(text[..at].chars().next_back()) || joined(text[at + secret.len()..].chars().next())))
}

/// Nowhere the bot, the thread, the log or a file under the app's data (except `vault.json`, which holds metadata) holds a secret.
fn assert_no_secret_anywhere(rig: &Rig, secrets: &[&str]) {
    let sent = rig.inbox(0).0.iter().map(Value::to_string).collect::<String>();
    let thread = rig.thread().iter().map(|m| format!("{m:?}")).collect::<String>();
    let log = rig.svc.log_lines("nimbus").join("\n");
    let mut files = String::new();
    all_text(&rig.root, &mut files);
    for secret in secrets {
        assert!(!holds(&sent, secret), "sent to the brain: {secret}");
        assert!(!holds(&thread, secret), "in the thread: {secret}");
        assert!(!holds(&log, secret), "in the log: {secret}");
        assert!(!holds(&files, secret), "in a file: {secret}");
    }
}

#[test]
fn a_short_code_is_found_as_a_value_and_not_inside_a_longer_one() {
    for text in ["737", "cvc=737", r#"{"cvc":"737"}"#, "code 737.", "a1737 then 737"] {
        assert!(holds(text, "737"), "{text}");
    }
    for text in [r#"{"at":1798737000}"#, "m-5e8737989986", "7370"] {
        assert!(!holds(text, "737"), "{text}");
    }
    assert!(holds("x4242 4242y", "4242 4242"), "a long secret is found anywhere");
}

// ---- saved logins -------------------------------------------------------------------------------------------------

#[test]
fn use_saved_login_fills_the_page_for_the_cards_exact_site_and_the_password_goes_nowhere_else() {
    let (rig, fake) = up("vault-login");
    let item = login_item(&rig, "login.example.com", false);
    ask_login(&rig, "l-1");
    let card = one_card(&rig);
    let matches = rig.svc.vault_login_matches("nimbus", &card.id).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].username, "pat@example.com");
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    let done = rig.svc.use_saved_login("nimbus", &card.id, &item.id).expect("signed in");
    assert_eq!(done.answer, "choice:0");
    assert_eq!(cards::find(&rig.root, "nimbus", &card.id).map(|c| c.state), Some(State::Answered));
    let stdin = fake.login_stdin();
    assert_eq!(stdin.len(), 1);
    assert!(String::from_utf8_lossy(&stdin[0]).contains(PASSWORD) && String::from_utf8_lossy(&stdin[0]).contains("pat@example.com"));
    assert!(!format!("{:?}", fake.calls()).contains(PASSWORD));
    assert_eq!(vault::load(&rig.root).uses.len(), 1, "the use is recorded");
    assert_no_secret_anywhere(&rig, &[PASSWORD]);
}

#[test]
fn a_saved_login_for_another_site_is_not_offered_and_not_used() {
    let (rig, fake) = up("vault-lookalike");
    login_item(&rig, "login.example.com.evil.org", false);
    let sub = login_item(&rig, "evil.login.example.com", false);
    ask_login(&rig, "l-1");
    let card = one_card(&rig);
    assert!(rig.svc.vault_login_matches("nimbus", &card.id).unwrap().is_empty(), "no lookalike or subdomain is offered");
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    let err = rig.svc.use_saved_login("nimbus", &card.id, &sub.id).unwrap_err();
    assert_eq!(err.code, "VAULT_SITE_MISMATCH");
    assert!(fake.login_stdin().is_empty(), "nothing was typed anywhere");
    assert_eq!(open(&rig).len(), 1, "the card is still open");
}

#[test]
fn a_saved_login_cannot_be_used_when_the_page_in_front_is_another_site() {
    let (rig, fake) = up("vault-front");
    let item = login_item(&rig, "login.example.com", false);
    ask_login(&rig, "l-1");
    let card = one_card(&rig);
    fake.queue_browser_replies(&[&origin("https://login.example.com.evil.org"), SIGNED_IN]);
    let err = rig.svc.use_saved_login("nimbus", &card.id, &item.id).unwrap_err();
    assert_eq!(err.code, "LOGIN_WRONG_SITE");
    assert!(fake.login_stdin().is_empty(), "the password never left the app");
    assert_eq!(open(&rig).len(), 1);
}

#[test]
fn auto_sign_in_happens_only_when_the_items_switch_is_on() {
    // off: the card just waits
    let (rig, fake) = up("vault-auto-off");
    login_item(&rig, "login.example.com", false);
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    ask_login(&rig, "l-1");
    assert_eq!(open(&rig).len(), 1, "the card is open for the owner");
    assert!(fake.login_stdin().is_empty());
    // on, for a different site: still nothing
    let (rig, fake) = up("vault-auto-other");
    login_item(&rig, "other.example.com", true);
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    ask_login(&rig, "l-1");
    assert_eq!(open(&rig).len(), 1);
    assert!(fake.login_stdin().is_empty());
    // on, same site: signed in at once, with a note, and the bot is only told it signed in
    let (rig, fake) = up("vault-auto-on");
    login_item(&rig, "login.example.com", true);
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    ask_login(&rig, "l-1");
    assert!(open(&rig).is_empty(), "answered by the app");
    assert_eq!(fake.login_stdin().len(), 1);
    assert!(rig.thread().iter().any(|m| m.kind == MsgKind::Note && m.text == "Signed in with your saved login"));
    assert_no_secret_anywhere(&rig, &[PASSWORD]);
}

#[test]
fn auto_sign_in_does_not_run_again_right_after_one_so_a_bot_cannot_loop_it() {
    let (rig, fake) = up("vault-auto-again");
    login_item(&rig, "login.example.com", true);
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    ask_login(&rig, "l-1");
    assert!(open(&rig).is_empty());
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    ask_login(&rig, "l-2");
    assert_eq!(open(&rig).len(), 1, "the second card waits for the owner");
    assert_eq!(fake.login_stdin().len(), 1, "one fill only");
}

#[test]
fn a_failed_auto_sign_in_leaves_the_card_for_the_owner() {
    let (rig, fake) = up("vault-auto-fail");
    login_item(&rig, "login.example.com", true);
    fake.queue_browser_replies(&[&origin("https://elsewhere.example.com")]);
    ask_login(&rig, "l-1");
    assert_eq!(open(&rig).len(), 1);
    assert!(!rig.thread().iter().any(|m| m.text == "Signed in with your saved login"));
}

// ---- payment cards ------------------------------------------------------------------------------------------------

#[test]
fn request_payment_fill_makes_a_card_with_the_bots_claim_and_takes_no_secret() {
    let (rig, _) = up("vault-pay-card");
    card_item(&rig);
    let answer = ask_pay(&rig, "p-1");
    assert!(ok(&answer) && answer["result"]["card"] == json!(true), "{answer:?}");
    let card = one_card(&rig);
    let ask = card.vault.clone().expect("a vault card");
    assert_eq!((ask.kind.as_str(), ask.site.as_deref(), ask.amount.as_deref()), ("payment", Some(SHOP), Some("$12.50")));
    assert_eq!(card.choices, vec!["Fill and pay".to_string(), "Not now".to_string()]);
    assert!(card.login.is_none());
    // a number, a code, a name or anything else in the arguments is refused whole
    for extra in [json!({"site": "shop.example.com", "amount": "$5", "number": CARD}), json!({"site": "shop.example.com", "amount": "$5", "cvc": CVC})] {
        let refused = tool(&rig, DM, "p-x", pay::TOOL, extra);
        assert_eq!(code(&refused), "VAULT_NO_SECRETS", "{refused:?}");
        assert!(!refused.to_string().contains(CARD));
    }
    assert_eq!(open(&rig).len(), 1, "no second card");
    let bad = tool(&rig, DM, "p-y", pay::TOOL, json!({"site": "shop.example.com", "amount": "free"}));
    assert_eq!(code(&bad), "PAY_BAD_AMOUNT");
}

#[test]
fn request_payment_fill_needs_a_saved_card_and_the_owners_private_chat() {
    let (rig, _) = up("vault-pay-none");
    let none = ask_pay(&rig, "p-1");
    assert_eq!(code(&none), "VAULT_NO_CARD", "{none:?}");
    card_item(&rig);
    store::add_bot(&rig.root, "mochi", "potato", 2).unwrap();
    super::rooms::store::save_rooms(&rig.root, &[super::rooms::store::Room { id: "r0123456789ab".into(), name: "Weekend".into(), bot_ids: vec!["nimbus".into(), "mochi".into()], created_ms: 1, last_ms: 1, unread: 0, ..Default::default() }]).unwrap();
    let room = store::app_room_conversation("r0123456789ab");
    let group = tool(&rig, &room, "p-2", pay::TOOL, json!({"site": "shop.example.com", "amount": "$5"}));
    assert_eq!(code(&group), "TOOL_NOT_ALLOWED", "{group:?}");
    assert!(open(&rig).is_empty());
}

#[test]
fn fill_payment_fills_the_page_when_the_origin_matches_and_the_number_goes_nowhere_else() {
    let (rig, fake) = up("vault-pay-ok");
    let item = card_item(&rig);
    ask_pay(&rig, "p-1");
    let card = one_card(&rig);
    fake.queue_browser_replies(&[&origin(SHOP), PAID]);
    let done = rig.svc.fill_payment("nimbus", &card.id, &item.id).expect("filled");
    assert_eq!(done.answer, "choice:0");
    assert_eq!(cards::find(&rig.root, "nimbus", &card.id).map(|c| c.state), Some(State::Answered));
    let stdin = fake.pay_stdin();
    assert_eq!(stdin.len(), 1);
    let line = String::from_utf8_lossy(&stdin[0]).to_string();
    assert!(line.contains(CARD) && line.contains(CVC) && line.contains("03/30") && line.contains(SHOP), "{line}");
    assert!(!format!("{:?}", fake.calls()).contains(CARD), "the call log holds a length only");
    assert_eq!(vault::load(&rig.root).uses.len(), 1);
    // the bot is told "filled": no number, no code
    let continued = rig.inbox(0).0.iter().map(Value::to_string).collect::<String>();
    assert!(continued.contains("filled") || continued.contains("shop.example.com"), "{continued}");
    assert_no_secret_anywhere(&rig, &[CARD, CVC, "4242 4242"]);
}

#[test]
fn fill_payment_is_refused_when_the_page_in_front_is_not_the_cards_site() {
    let (rig, fake) = up("vault-pay-origin");
    let item = card_item(&rig);
    ask_pay(&rig, "p-1");
    let card = one_card(&rig);
    for front in ["https://shop.example.com.evil.test", "https://evil.shop.example.com", "http://shop.example.com", "https://shop.example.com:8443"] {
        fake.queue_browser_replies(&[&origin(front), PAID]);
        let err = rig.svc.fill_payment("nimbus", &card.id, &item.id).unwrap_err();
        assert!(["LOGIN_WRONG_SITE", "LOGIN_NOT_HTTPS"].contains(&err.code), "{front}: {}", err.code);
        assert!(fake.pay_stdin().is_empty(), "{front}: the number never left the app");
        fake.queue_browser_replies(&[]);
    }
    assert!(!fake.calls().iter().any(|c| matches!(c, Recorded::BrowserPay(_))));
    assert_eq!(open(&rig).len(), 1, "the card is still open");
}

#[test]
fn a_payment_that_may_have_been_sent_closes_the_card_so_a_second_click_cannot_pay_twice() {
    for (name, reply) in [("vault-pay-left", r#"{"ok":false,"code":"PAY_LEFT","error":"x"}"#), ("vault-pay-unsure", r#"{"ok":false,"code":"PAY_UNSURE","error":"x"}"#), ("vault-pay-silent", "")] {
        let (rig, fake) = up(name);
        let item = card_item(&rig);
        ask_pay(&rig, "p-1");
        let card = one_card(&rig);
        fake.queue_browser_replies(&[&origin(SHOP), reply]);
        let err = rig.svc.fill_payment("nimbus", &card.id, &item.id).unwrap_err();
        assert!(pay::maybe_sent(err.code), "{name}: {}", err.code);
        assert_eq!(cards::find(&rig.root, "nimbus", &card.id).map(|c| c.state), Some(State::Answered), "{name}");
        fake.queue_browser_replies(&[&origin(SHOP), PAID]);
        assert!(rig.svc.fill_payment("nimbus", &card.id, &item.id).is_err(), "{name}: no second fill");
        assert_eq!(fake.pay_stdin().len(), 1, "{name}");
        assert_no_secret_anywhere(&rig, &[CARD, CVC]);
    }
}

#[test]
fn a_payment_card_is_not_answered_by_a_plain_click_and_one_card_is_one_use() {
    let (rig, fake) = up("vault-pay-plain");
    let item = card_item(&rig);
    ask_pay(&rig, "p-1");
    let card = one_card(&rig);
    let err = rig.svc.answer_card("nimbus", &card.id, "0").unwrap_err();
    assert_eq!(err.code, cards::BAD_ANSWER);
    assert_eq!(open(&rig).len(), 1, "nothing was answered");
    // Not now is an ordinary answer, and the bot is told it was declined
    let declined = rig.svc.answer_card("nimbus", &card.id, "1").expect("declined");
    assert_eq!(declined.answer, "choice:1");
    fake.queue_browser_replies(&[&origin(SHOP), PAID]);
    assert!(rig.svc.fill_payment("nimbus", &card.id, &item.id).is_err(), "an answered card cannot be filled");
    assert!(fake.pay_stdin().is_empty());
    // a login item is not a card
    let login = login_item(&rig, "shop.example.com", false);
    ask_pay(&rig, "p-2");
    let second = one_card(&rig);
    assert!(rig.svc.fill_payment("nimbus", &second.id, &login.id).is_err());
}

// ---- identities ---------------------------------------------------------------------------------------------------

#[test]
fn an_identity_is_given_as_text_only_after_the_owner_allowed_that_bot() {
    let (rig, _) = up("vault-identity");
    let none = tool(&rig, DM, "i-0", "request_identity", json!({}));
    assert_eq!(code(&none), "VAULT_NO_IDENTITY");
    let home = identity_item(&rig, "Home");
    let work = identity_item(&rig, "Work");
    let which = tool(&rig, DM, "i-1", "request_identity", json!({}));
    assert_eq!(code(&which), "VAULT_WHICH", "two saved: it must say which");
    // first time: a card, no details
    let asked = tool(&rig, DM, "i-2", "request_identity", json!({"identity": "home", "why": "to fill the form"}));
    assert!(ok(&asked) && asked["result"]["card"] == json!(true) && !asked.to_string().contains("pat@example.com"), "{asked:?}");
    let card = one_card(&rig);
    assert_eq!(card.vault.as_ref().and_then(|v| v.item.clone()), Some(home.id.clone()));
    assert!(!vault::approved(&rig.root, "nimbus", &home.id));
    // Not now approves nothing
    // Allow approves this bot and this identity only
    let done = rig.svc.answer_card("nimbus", &card.id, "0").expect("allowed");
    assert_eq!(done.answer, "choice:0");
    assert!(vault::approved(&rig.root, "nimbus", &home.id));
    assert!(!vault::approved(&rig.root, "nimbus", &work.id), "another identity still needs its own yes");
    // now the details come back as text, with no card
    let again = tool(&rig, DM, "i-3", "request_identity", json!({"identity": "Home"}));
    assert!(ok(&again), "{again:?}");
    assert_eq!(again["result"]["identity"], json!("Home"));
    let details = again["result"]["details"].as_str().unwrap();
    assert!(details.contains("Name: Pat Example") && details.contains("Email: pat@example.com"), "{details}");
    assert!(open(&rig).is_empty());
    assert_eq!(vault::load(&rig.root).uses.len(), 1);
    // the other identity asks again
    let other = tool(&rig, DM, "i-4", "request_identity", json!({"identity": "Work"}));
    assert_eq!(other["result"]["card"], json!(true));
    // remove access: the next ask raises a card again
    vault::revoke(&rig.root, "nimbus", &home.id).unwrap();
    let after = tool(&rig, DM, "i-5", "request_identity", json!({"identity": "Home"}));
    assert_eq!(after["result"]["card"], json!(true));
}

#[test]
fn not_now_on_an_identity_card_approves_nothing_and_unknown_names_are_refused() {
    let (rig, _) = up("vault-identity-no");
    let home = identity_item(&rig, "Home");
    tool(&rig, DM, "i-1", "request_identity", json!({}));
    let card = one_card(&rig);
    rig.svc.answer_card("nimbus", &card.id, "1").unwrap();
    assert!(!vault::approved(&rig.root, "nimbus", &home.id));
    let wrong = tool(&rig, DM, "i-2", "request_identity", json!({"identity": "Nobody"}));
    assert_eq!(code(&wrong), "VAULT_WHICH");
    let extra = tool(&rig, DM, "i-3", "request_identity", json!({"password": PASSWORD}));
    assert_eq!(code(&extra), "VAULT_NO_SECRETS");
    assert!(!extra.to_string().contains(PASSWORD));
}

// ---- the bot's other programs are stopped before a fill -----------------------------------------------------------------

fn position(fake: &super::sandbox::FakeSandbox, wanted: impl Fn(&Recorded) -> bool) -> Option<usize> {
    fake.calls().iter().position(wanted)
}

#[test]
fn a_payment_stops_the_bots_other_programs_first_and_says_so_and_a_sign_in_does_not() {
    let (rig, fake) = up("vault-quiet-ok");
    let item = login_item(&rig, "login.example.com", false);
    ask_login(&rig, "l-1");
    let card = one_card(&rig);
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    rig.svc.use_saved_login("nimbus", &card.id, &item.id).expect("signed in");
    assert!(position(&fake, |c| matches!(c, Recorded::BrowserLogin(_))).is_some());
    assert!(position(&fake, |c| matches!(c, Recorded::Quiet)).is_none(), "a sign-in stops nothing: a two-step sign-in keeps the bot's programs");
    assert!(!rig.thread().iter().any(|m| m.text == "Paused the bot's other programs while filling"));
    // a payment stops them first
    let (rig, fake) = up("vault-quiet-pay");
    let item = card_item(&rig);
    ask_pay(&rig, "p-1");
    let card = one_card(&rig);
    fake.queue_browser_replies(&[&origin(SHOP), PAID]);
    rig.svc.fill_payment("nimbus", &card.id, &item.id).expect("filled");
    let quiet = position(&fake, |c| matches!(c, Recorded::Quiet)).expect("stopped");
    let typed = position(&fake, |c| matches!(c, Recorded::BrowserPay(_))).expect("filled");
    assert!(quiet < typed);
    assert!(rig.thread().iter().any(|m| m.text == "Paused the bot's other programs while filling"));
}

#[test]
fn a_computer_that_cannot_stop_the_bots_programs_is_not_paid_on() {
    // payment: refused, and the card is not closed as if it had been charged
    let (rig, fake) = up("vault-quiet-no-pay");
    let item = card_item(&rig);
    ask_pay(&rig, "p-1");
    let card = one_card(&rig);
    fake.fail_next(super::sandbox::SandboxError::new("VAULT_NOT_ISOLATED", "A program would not stop."));
    let err = rig.svc.fill_payment("nimbus", &card.id, &item.id).unwrap_err();
    assert_eq!(err.code, "VAULT_NOT_ISOLATED");
    assert!(fake.pay_stdin().is_empty());
    assert_eq!(cards::find(&rig.root, "nimbus", &card.id).map(|c| c.state), Some(State::Open));
}

#[test]
fn the_amount_loses_direction_marks_and_zero_width_characters() {
    assert_eq!(pay::clean_amount("$12\u{200B}.50\u{202E}").unwrap(), "$12.50");
    assert_eq!(pay::clean_amount("\u{2066}$5\u{2069}").unwrap(), "$5");
    assert!(pay::clean_amount("\u{200B}\u{202E}").is_err(), "nothing left but marks");
}

#[test]
fn a_form_that_posts_to_another_site_says_so() {
    let err = pay::parse_pay_reply(r#"{"ok":false,"code":"PAY_OFFSITE"}"#).unwrap_err();
    assert_eq!(err.code, "PAY_OFFSITE");
    assert!(err.message.contains("sends your card to a different site, so it was not filled"));
}

// ---- the two hard switches ------------------------------------------------------------------------------------------------

#[test]
fn the_switches_are_off_in_the_app() {
    assert!(!vault::VAULT_PAYMENTS_ENABLED && !vault::VAULT_AUTO_SIGNIN_ENABLED);
}

#[test]
fn with_payments_off_the_tool_answers_that_it_is_not_available_and_nothing_is_asked_or_filled() {
    let (rig, fake) = up("vault-pay-off");
    rig.svc.set_vault_switches(false, true);
    let item = card_item(&rig);
    let answer = ask_pay(&rig, "p-1");
    assert_eq!(code(&answer), "VAULT_PAYMENTS_OFF", "{answer:?}");
    assert!(answer.to_string().contains("Paying with a saved card isn't available yet."));
    assert!(open(&rig).is_empty(), "no card was raised");
    // a click that arrives anyway (an old card, a command) is refused too
    let err = rig.svc.fill_payment("nimbus", "c-none", &item.id).unwrap_err();
    assert_eq!(err.code, "VAULT_PAYMENTS_OFF");
    assert!(fake.pay_stdin().is_empty());
    // saving the card is still fine
    assert_eq!(vault::load(&rig.root).items.len(), 1);
}

#[test]
fn with_auto_sign_in_off_a_flagged_login_still_waits_for_the_owner() {
    let (rig, fake) = up("vault-auto-switch-off");
    rig.svc.set_vault_switches(true, false);
    login_item(&rig, "login.example.com", true);
    fake.queue_browser_replies(&[&origin(SITE), SIGNED_IN]);
    ask_login(&rig, "l-1");
    assert_eq!(open(&rig).len(), 1, "the card waits");
    assert!(fake.login_stdin().is_empty());
    // "Use saved login" by the owner's own click still works: it is not the automatic path
    let card = one_card(&rig);
    let item = vault::load(&rig.root).items[0].clone();
    rig.svc.use_saved_login("nimbus", &card.id, &item.id).expect("owner click");
    assert_eq!(fake.login_stdin().len(), 1);
}

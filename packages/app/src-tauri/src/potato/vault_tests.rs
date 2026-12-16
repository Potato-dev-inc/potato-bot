//! The Vault's store, on a fake credential store: secrets go to the store and never to the file, a login is for exactly one origin,
//! an identity is approved per bot, and delete leaves nothing behind. Fake data only.

use std::path::PathBuf;

use super::vault::{self, Input, Kind};
use crate::secrets::{MemoryBackend, SecretBackend};

const PASSWORD: &str = "fake-pw-Zq81x";
const CARD: &str = "4242 4242 4242 4242";
const CVC: &str = "123";
const NOTE: &str = "the safe code is 0000-fake";

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("pm-potato-vault-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn login_input(site: &str) -> Input {
    Input { kind: Some(Kind::Login), title: "Example".into(), site: Some(site.into()), username: Some("pat@example.com".into()), password: Some(PASSWORD.into()), ..Input::default() }
}

fn card_input() -> Input {
    Input { kind: Some(Kind::Card), title: "Test card".into(), number: Some(CARD.into()), exp: Some("03/2030".into()), cvc: Some(CVC.into()), holder: Some("Pat Example".into()), ..Input::default() }
}

fn identity_input(title: &str) -> Input {
    Input { kind: Some(Kind::Identity), title: title.into(), full_name: Some("Pat Example".into()), email: Some("pat@example.com".into()), phone: Some("555-0100".into()), address: Some("1 Example Street".into()), ..Input::default() }
}

#[test]
fn secrets_go_to_the_credential_store_and_the_metadata_file_holds_none() {
    let (root, b) = (root("split"), MemoryBackend::new());
    let login = vault::save_item(&root, &b, login_input("example.com"), 1).unwrap();
    let card = vault::save_item(&root, &b, card_input(), 2).unwrap();
    let note = vault::save_item(&root, &b, Input { kind: Some(Kind::Note), title: "Safe".into(), note: Some(NOTE.into()), ..Input::default() }, 3).unwrap();
    // in the credential store
    assert_eq!(b.get(&vault::secret_name(&login.id, "password")).unwrap().as_deref(), Some(PASSWORD));
    assert_eq!(b.get(&vault::secret_name(&card.id, "number")).unwrap().as_deref(), Some("4242424242424242"));
    assert_eq!(b.get(&vault::secret_name(&card.id, "cvc")).unwrap().as_deref(), Some(CVC));
    assert_eq!(b.get(&vault::secret_name(&note.id, "note")).unwrap().as_deref(), Some(NOTE));
    // not in the file
    let file = std::fs::read_to_string(root.join("vault.json")).unwrap();
    for secret in [PASSWORD, "4242424242424242", CARD, NOTE, "\"123\""] {
        assert!(!file.contains(secret), "the file holds {secret}");
    }
    assert!(file.contains("pat@example.com") && file.contains("\"last4\": \"4242\"") && file.contains("03/30"), "{file}");
    // the list the page gets is the same metadata
    assert_eq!(card.brand.as_deref(), Some("Visa"));
    assert_eq!(login.secrets, vec!["password".to_string()]);
    // no other file under the folder holds a secret
    for entry in std::fs::read_dir(&root).unwrap().flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        assert!(!text.contains(PASSWORD) && !text.contains("4242424242424242"));
    }
}

#[test]
fn nothing_is_saved_when_there_is_no_secure_store() {
    let (root, b) = (root("nostore"), MemoryBackend::unavailable());
    let err = vault::save_item(&root, &b, login_input("example.com"), 1).unwrap_err();
    assert_eq!(err.code, "VAULT_INVALID");
    assert!(!root.join("vault.json").exists(), "no file was written");
}

#[test]
fn a_store_that_does_not_keep_the_secret_saves_nothing() {
    struct Lossy(MemoryBackend);
    impl SecretBackend for Lossy {
        fn get(&self, _: &str) -> Result<Option<String>, String> { Ok(Some("something else".into())) }
        fn set(&self, n: &str, v: &str) -> Result<(), String> { self.0.set(n, v) }
        fn delete(&self, n: &str) -> Result<(), String> { self.0.delete(n) }
        fn label(&self) -> &'static str { "lossy" }
        fn available(&self) -> bool { true }
    }
    let root = root("lossy");
    assert!(vault::save_item(&root, &Lossy(MemoryBackend::new()), login_input("example.com"), 1).is_err());
    assert!(vault::load(&root).items.is_empty());
}

#[test]
fn the_generic_secret_commands_cannot_reach_a_vault_secret() {
    for part in ["password", "number", "cvc", "note"] {
        let name = vault::secret_name("vabc123def456", part);
        assert!(!crate::secrets::is_ui_secret(&name) && !crate::secrets::is_provider_secret(&name) && !crate::secrets::is_sidecar_secret(&name), "{name}");
    }
}

#[test]
fn card_checks_and_the_parts_a_card_keeps() {
    let (root, b) = (root("card"), MemoryBackend::new());
    let mut bad = card_input();
    bad.number = Some("4242 4242 4242 4241".into());
    assert!(vault::save_item(&root, &b, bad, 1).is_err(), "fails the check digit");
    let mut bad = card_input();
    bad.cvc = Some("12".into());
    assert!(vault::save_item(&root, &b, bad, 1).is_err());
    let mut bad = card_input();
    bad.exp = Some("13/30".into());
    assert!(vault::save_item(&root, &b, bad, 1).is_err());
    assert!(vault::load(&root).items.is_empty(), "nothing half saved");
    let card = vault::save_item(&root, &b, card_input(), 1).unwrap();
    assert_eq!((card.last4.as_deref(), card.exp.as_deref()), (Some("4242"), Some("03/30")));
    // an edit that leaves the number and the code out keeps them
    let edit = Input { id: Some(card.id.clone()), title: "Renamed".into(), exp: Some("04/31".into()), ..Input::default() };
    let card = vault::save_item(&root, &b, edit, 2).unwrap();
    assert_eq!((card.title.as_str(), card.exp.as_deref(), card.last4.as_deref()), ("Renamed", Some("04/31"), Some("4242")));
    assert_eq!(b.get(&vault::secret_name(&card.id, "number")).unwrap().as_deref(), Some("4242424242424242"));
}

#[test]
fn a_login_is_for_exactly_one_origin() {
    let saved = vault::normalize_origin("login.example.com/signin?next=/home").unwrap();
    assert_eq!(saved, "https://login.example.com");
    assert!(vault::same_site(&saved, "https://login.example.com"));
    assert!(vault::same_site(&saved, "https://LOGIN.example.com"), "host case does not matter");
    for page in [
        "https://example.com",                    // the parent
        "https://evil.login.example.com",         // a subdomain
        "https://login.example.com.evil.test",    // a lookalike that starts the same
        "https://login-example.com",              // a lookalike
        "http://login.example.com",               // downgrade
        "https://login.example.com:8443",         // another port
        "null",
        "",
    ] {
        assert!(!vault::same_site(&saved, page), "{page} must not match");
    }
    assert!(vault::normalize_origin("http://login.example.com").is_err(), "plain http cannot be saved");
    assert!(vault::normalize_origin("https://me:pw@login.example.com").is_err());
    assert!(vault::normalize_origin("https://192.168.0.1").is_err());
    let (root, b) = (root("origin"), MemoryBackend::new());
    vault::save_item(&root, &b, login_input("login.example.com"), 1).unwrap();
    assert_eq!(vault::logins_for(&root, "https://login.example.com").len(), 1);
    assert!(vault::logins_for(&root, "https://example.com").is_empty());
    assert!(vault::logins_for(&root, "https://login.example.com.evil.test").is_empty());
}

#[test]
fn a_login_needs_a_user_name_and_a_password_and_a_password_change_replaces_it() {
    let (root, b) = (root("login"), MemoryBackend::new());
    let mut no_pw = login_input("example.com");
    no_pw.password = None;
    assert!(vault::save_item(&root, &b, no_pw, 1).is_err());
    let item = vault::save_item(&root, &b, login_input("example.com"), 1).unwrap();
    assert!(!item.auto_sign_in, "off by default");
    let edit = Input { id: Some(item.id.clone()), title: "Example".into(), site: Some("example.com".into()), username: Some("pat@example.com".into()), password: Some("fake-pw-other".into()), auto_sign_in: true, ..Input::default() };
    let item = vault::save_item(&root, &b, edit, 2).unwrap();
    assert!(item.auto_sign_in);
    assert_eq!(b.get(&vault::secret_name(&item.id, "password")).unwrap().as_deref(), Some("fake-pw-other"));
    vault::set_auto(&root, &item.id, false).unwrap();
    assert!(!vault::find(&root, &item.id).unwrap().auto_sign_in);
}

#[test]
fn an_identity_is_approved_for_one_bot_and_one_identity_and_can_be_removed() {
    let (root, b) = (root("approve"), MemoryBackend::new());
    let home = vault::save_item(&root, &b, identity_input("Home"), 1).unwrap();
    let work = vault::save_item(&root, &b, identity_input("Work"), 2).unwrap();
    assert!(!vault::approved(&root, "nimbus", &home.id));
    vault::approve(&root, "nimbus", &home.id, 5).unwrap();
    vault::approve(&root, "nimbus", &home.id, 6).unwrap();
    assert!(vault::approved(&root, "nimbus", &home.id));
    assert!(!vault::approved(&root, "mochi", &home.id), "another bot is not approved");
    assert!(!vault::approved(&root, "nimbus", &work.id), "another identity is not approved");
    assert_eq!(vault::load(&root).approvals.len(), 1, "once, not twice");
    // a login cannot be "approved" as an identity
    let login = vault::save_item(&root, &b, login_input("example.com"), 3).unwrap();
    assert!(vault::approve(&root, "nimbus", &login.id, 7).is_err());
    vault::revoke(&root, "nimbus", &home.id).unwrap();
    assert!(!vault::approved(&root, "nimbus", &home.id));
    let text = vault::identity_text(&home);
    assert!(text.contains("Name: Pat Example") && text.contains("Email: pat@example.com") && !text.contains("fake-pw"));
}

#[test]
fn delete_removes_the_secrets_the_record_the_approvals_and_the_uses() {
    let (root, b) = (root("delete"), MemoryBackend::new());
    let card = vault::save_item(&root, &b, card_input(), 1).unwrap();
    let keep = vault::save_item(&root, &b, login_input("example.com"), 2).unwrap();
    vault::record_use(&root, "nimbus", &card.id, "payment", 3);
    vault::record_use(&root, "nimbus", &keep.id, "sign-in", 4);
    vault::delete_item(&root, &b, &card.id).unwrap();
    for part in ["number", "cvc"] {
        assert_eq!(b.get(&vault::secret_name(&card.id, part)).unwrap(), None, "{part} left in the credential store");
    }
    let file = vault::load(&root);
    assert!(file.items.iter().all(|i| i.id != card.id) && file.uses.iter().all(|u| u.item != card.id));
    assert_eq!(b.get(&vault::secret_name(&keep.id, "password")).unwrap().as_deref(), Some(PASSWORD), "the other item is untouched");
    assert_eq!(file.uses.len(), 1);
    assert!(vault::delete_item(&root, &b, "../etc").is_err(), "an id that is not ours is refused");
}

#[test]
fn reveal_gives_back_only_a_saved_part() {
    let (root, b) = (root("reveal"), MemoryBackend::new());
    let card = vault::save_item(&root, &b, card_input(), 1).unwrap();
    assert_eq!(vault::reveal(&root, &b, &card.id, "number").unwrap(), "4242424242424242");
    assert!(vault::reveal(&root, &b, &card.id, "password").is_err(), "that part is not saved");
    assert!(vault::reveal(&root, &b, &card.id, "../x").is_err());
    assert!(vault::reveal(&root, &b, "vmissing", "number").is_err());
}

#[test]
fn the_uses_list_keeps_the_latest_200() {
    let (root, b) = (root("uses"), MemoryBackend::new());
    let item = vault::save_item(&root, &b, login_input("example.com"), 1).unwrap();
    for n in 0..230 {
        vault::record_use(&root, "nimbus", &item.id, "sign-in", n);
    }
    let uses = vault::load(&root).uses;
    assert_eq!((uses.len(), uses[0].at, uses[199].at), (200, 30, 229));
}

#[test]
fn a_damaged_list_is_kept_and_reported_never_replaced_by_an_empty_one() {
    let (root, b) = (root("corrupt"), MemoryBackend::new());
    let first = vault::save_item(&root, &b, login_input("example.com"), 1).unwrap();
    let path = root.join("vault.json");
    std::fs::write(&path, "{ this is not json").unwrap();
    // showing it reports the problem
    let err = vault::load_checked(&root).unwrap_err();
    assert_eq!(err.code, "VAULT_CORRUPT");
    assert_eq!(std::fs::read_to_string(root.join("vault.json.bad")).unwrap(), "{ this is not json", "a copy is kept");
    // saving, deleting and approving all refuse, and the file is not touched
    assert_eq!(vault::save_item(&root, &b, login_input("other.example.com"), 2).unwrap_err().code, "VAULT_CORRUPT");
    assert_eq!(vault::delete_item(&root, &b, &first.id).unwrap_err().code, "VAULT_CORRUPT");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ this is not json");
    // and no secret was written for the refused save
    assert_eq!(b.get(&vault::secret_name(&first.id, "password")).unwrap().as_deref(), Some(PASSWORD));
    assert!(vault::load(&root).items.is_empty(), "the bot's checks just see no items");
    // a missing file is simply an empty list
    std::fs::remove_file(&path).unwrap();
    assert!(vault::load_checked(&root).unwrap().items.is_empty());
}

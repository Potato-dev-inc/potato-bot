//! Facts and app-sites: the files, the limits and what must never be saved.

use std::path::PathBuf;

use super::{app_sites, facts};
use crate::potato::store;

/// A temp data folder with one bot, `nimbus`.
pub(super) fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("pm-life-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    store::add_bot(&root, "nimbus", "fish", 1).unwrap();
    root
}

const DAY: &str = "2026-12-11";

fn save(root: &std::path::Path, text: &str) -> crate::potato::store::StoreResult<super::Fact> {
    facts::save(root, "nimbus", text, "school", "chat", DAY, 5)
}

#[test]
fn a_fact_is_saved_with_the_app_made_source_and_read_back() {
    let root = root("facts-save");
    let f = save(&root, "Goes to Sunrise High").unwrap();
    assert!(facts::is_id(&f.id));
    assert_eq!((f.kind.as_str(), f.source.as_str(), f.saved_at), ("school", "chat 2026-12-11", 5));
    assert_eq!(facts::list(&root, "nimbus").unwrap(), vec![f]);
    // a kind nobody knows is `other`; a newline or a bar cannot split the line
    let g = facts::save(&root, "nimbus", "Likes tea | a lot\nreally", "moon", "PC", DAY, 6).unwrap();
    assert_eq!((g.kind.as_str(), g.text.as_str(), g.source.as_str()), ("other", "Likes tea / a lot really", "PC 2026-12-11"));
    assert_eq!(facts::list(&root, "nimbus").unwrap().len(), 2);
}

#[test]
fn the_same_text_twice_is_one_fact() {
    let root = root("facts-dup");
    let first = save(&root, "Lives in Taipei").unwrap();
    let second = save(&root, "  lives IN taipei ").unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(facts::list(&root, "nimbus").unwrap().len(), 1);
}

#[test]
fn fifty_facts_is_the_most() {
    let root = root("facts-cap");
    for i in 0..facts::MAX_FACTS {
        save(&root, &format!("Fact number {i}")).unwrap();
    }
    assert_eq!(save(&root, "One too many").unwrap_err().code, "POTATO_LIFE_FULL");
    assert_eq!(facts::list(&root, "nimbus").unwrap().len(), facts::MAX_FACTS);
}

#[test]
fn nothing_that_looks_like_a_secret_is_saved() {
    let root = root("facts-secret");
    for text in [
        "My password is hunter2",
        "wifi passcode 1234",
        "我的密碼是 abc",
        "the api key for it",
        "token for the site",
        "pwd=letmein",
        "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8",
        "my key is sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789",
    ] {
        assert_eq!(save(&root, text).unwrap_err().code, "POTATO_LIFE_SECRET", "{text}");
    }
    assert!(facts::list(&root, "nimbus").unwrap().is_empty());
    assert!(!facts::path(&root, "nimbus").unwrap().exists(), "a refusal writes nothing");
    assert_eq!(save(&root, "   ").unwrap_err().code, "POTATO_LIFE_EMPTY");
}

#[test]
fn forget_removes_one_fact_and_keeps_every_other_line() {
    let root = root("facts-forget");
    let file = facts::path(&root, "nimbus").unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "# Facts\n\nA line a person wrote.\n- [city] Lives in Taipei ^fc-0a0a0a0a\n- not a fact at all\n- [color] Blue ^fc-0b0b0b0b\n").unwrap();
    // a hand-written fact has no source: it reads back as `hand`; a line with an unknown kind is only a line
    let listed = facts::list(&root, "nimbus").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].source.as_str(), listed[0].saved_at), ("hand", 0));
    let added = save(&root, "Studies maths").unwrap();
    facts::forget(&root, "nimbus", "fc-0a0a0a0a").unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("A line a person wrote.") && text.contains("- not a fact at all") && text.contains("- [color] Blue ^fc-0b0b0b0b"), "{text}");
    assert!(!text.contains("Taipei") && text.contains(&added.id), "{text}");
    assert_eq!(facts::forget(&root, "nimbus", "fc-0a0a0a0a").unwrap_err().code, "POTATO_LIFE_NOT_FOUND");
}

#[test]
fn a_damaged_facts_file_is_an_error_and_is_never_overwritten() {
    let root = root("facts-damaged");
    let file = facts::path(&root, "nimbus").unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let junk = vec![0xff, 0xfe, 0x00, 0x80, b'x'];
    std::fs::write(&file, &junk).unwrap();
    assert_eq!(facts::list(&root, "nimbus").unwrap_err().code, "POTATO_LIFE_DAMAGED");
    assert_eq!(save(&root, "Lives in Taipei").unwrap_err().code, "POTATO_LIFE_DAMAGED");
    assert_eq!(facts::forget(&root, "nimbus", "fc-0a0a0a0a").unwrap_err().code, "POTATO_LIFE_DAMAGED");
    assert_eq!(std::fs::read(&file).unwrap(), junk);
}

#[test]
fn an_unknown_bot_has_no_facts() {
    let root = root("facts-nobot");
    assert!(facts::list(&root, "ghost").is_err() && save_to(&root, "ghost").is_err());
}

fn save_to(root: &std::path::Path, bot: &str) -> crate::potato::store::StoreResult<super::Fact> {
    facts::save(root, bot, "x y", "other", "chat", DAY, 1)
}

// ---- app-sites -------------------------------------------------------------------------------------------------------

#[test]
fn a_secret_itself_is_known_and_only_naming_one_is_not() {
    for text in ["Card 4111 1111 1111 1111", "4111-1111-1111-1111 exp 12/28", "PIN 4821", "PIN code: 4821", "passphrase is tiger42", "CVV 123", "pwd=letmein", "wifi password hunter2", "wifi pw: Sunflower77", "密码是 abc123", "驗證碼 482913", "OTP: 482913", "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789"] {
        assert!(facts::holds_secret(text), "{text}");
        assert!(facts::looks_secret(text), "{text}");
    }
    for text in ["Change my Netflix password", "Password reset is due Friday", "改密碼", "Pin the poster", "Call 0912 345 678", "Pay 12000 by 2026-12-20", "Order 4111 1111 1111 1112", "Read chapter 4", "https://shop.example/item/123456"] {
        assert!(!facts::holds_secret(text), "{text}");
    }
    let root = root("facts-secret-value");
    let nb = super::store::create(&root, "nimbus", "School", 1).unwrap();
    assert_eq!(super::store::create(&root, "nimbus", "PIN 4821", 1).unwrap_err().code, "POTATO_LIFE_SECRET");
    let op = |section: &str, fields: serde_json::Value| super::LifeOp { op: "add".into(), section: Some(section.into()), id: None, fields: Some(fields) };
    for (section, fields) in [("todos", serde_json::json!({"text": "PIN 4821"})), ("people", serde_json::json!({"name": "Bank", "note": "4111 1111 1111 1111"})), ("notes", serde_json::json!({"text": "pwd=letmein"}))] {
        assert_eq!(super::store::apply(&root, "nimbus", &nb.id, &op(section, fields), "PC", DAY).unwrap_err().code, "POTATO_LIFE_SECRET", "{section}");
    }
    assert!(super::store::apply(&root, "nimbus", &nb.id, &op("todos", serde_json::json!({"text": "Change my Netflix password", "link": "https://x.test/4111111111111111"})), "PC", DAY).is_ok());
}

#[test]
fn an_address_with_a_key_in_it_is_not_kept() {
    assert_eq!(app_sites::check("Tron", "", "https://x.edu/login/a1b2c3d4e5f6a7b8c9d0e1f2a3b4").unwrap_err().code, "POTATO_LIFE_BAD_SITE");
    assert_eq!(app_sites::check("Tron", "", "https://x.edu/login").unwrap().2, "https://x.edu/login");
}

#[test]
fn an_app_address_is_checked_and_cleaned() {
    for (raw, want) in [
        ("https://School.Example.com/login", "https://school.example.com/login"),
        ("http://tronclass.local:8080/", "http://tronclass.local:8080"),
        ("https://x.edu/portal?token=abc123&x=1#frag", "https://x.edu/portal"),
        ("  https://x.edu  ", "https://x.edu"),
    ] {
        assert_eq!(app_sites::clean_site(raw).unwrap(), want, "{raw}");
    }
    for bad in [
        "",
        "tronclass.example.com",
        "ftp://x.edu",
        "javascript:alert(1)",
        "https://",
        "https://user:pass@x.edu/",
        "https://user@x.edu/",
        "https://x.edu with space",
        "https://x..edu",
        "https://x.edu:abc/",
        "file:///c:/secret",
    ] {
        assert_eq!(app_sites::clean_site(bad).unwrap_err().code, "POTATO_LIFE_BAD_SITE", "{bad}");
    }
    assert!(app_sites::clean_site(&format!("https://x.edu/{}", "a".repeat(200))).is_err());
}

#[test]
fn saving_an_address_for_an_app_replaces_the_old_one() {
    let root = root("sites");
    assert!(app_sites::list(&root, "nimbus").unwrap().is_empty());
    app_sites::save(&root, "nimbus", "Tronclass", "School site", "https://old.example.edu/?t=1", 10).unwrap();
    app_sites::save(&root, "nimbus", "tronclass", "", "https://new.example.edu/", 20).unwrap();
    app_sites::save(&root, "nimbus", "Mail", "", "https://mail.example.com", 30).unwrap();
    let all = app_sites::list(&root, "nimbus").unwrap();
    assert_eq!(all.len(), 2);
    let t = all.iter().find(|s| s.app == "tronclass").unwrap();
    assert_eq!((t.site.as_str(), t.label.as_str(), t.confirmed_at), ("https://new.example.edu", "tronclass", 20));
    assert!(app_sites::save(&root, "nimbus", "Bad", "", "https://u:p@x.edu", 1).is_err());
    app_sites::remove(&root, "nimbus", "TRONCLASS").unwrap();
    assert_eq!(app_sites::list(&root, "nimbus").unwrap().len(), 1);
    // the file lives outside the vault, so a memory export and the brain's memory search never see it
    assert!(!app_sites::path(&root, "nimbus").unwrap().starts_with(store::vault_dir(&root, "nimbus").unwrap()));
}

#[test]
fn a_damaged_app_sites_file_is_never_overwritten() {
    let root = root("sites-damaged");
    let file = app_sites::path(&root, "nimbus").unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{ not json").unwrap();
    assert_eq!(app_sites::save(&root, "nimbus", "A", "", "https://x.edu", 1).unwrap_err().code, "POTATO_LIFE_DAMAGED");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not json");
}

#[test]
fn an_ordinary_word_and_number_phrase_is_not_a_secret() {
    for text in ["remember the word blue-kettle-42", "My test buyer is called Mika, the word is blue-kettle-42", "blue-kettle-42", "Order code word: red-fox-7"] {
        assert!(!facts::holds_secret(text), "{text}");
    }
}

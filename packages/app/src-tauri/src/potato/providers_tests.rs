//! The provider list: a round trip, the addresses it refuses, and that no key is ever in the file. Fakes only.

use super::providers::*;

fn input(url: &str) -> Input {
    Input { name: "My OpenRouter".into(), kind: Kind::Openai, base_url: url.into(), model: "vendor/model".into() }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-providers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_provider_round_trips_and_the_file_holds_no_key() {
    let dir = scratch("round");
    let added = add(&dir, &input("https://openrouter.ai/api/v1/"), 5).unwrap();
    assert!(is_id(&added.id) && added.base_url == "https://openrouter.ai/api/v1" && added.added_at == 5);
    assert_eq!(load(&dir).unwrap(), vec![added.clone()]);
    let wiped = std::cell::RefCell::new(Vec::new());
    let renamed = update(&dir, &added.id, &Input { name: "Renamed".into(), kind: Kind::Openai, base_url: "https://openrouter.ai/api/v1".into(), model: "m0".into() }, &|n| wiped.borrow_mut().push(n.to_string())).unwrap();
    assert_eq!(renamed.name, "Renamed");
    assert!(wiped.borrow().is_empty(), "a new name or model keeps the key");
    let updated = update(&dir, &added.id, &Input { name: "Other".into(), kind: Kind::Anthropic, base_url: "https://api.example.com".into(), model: "m1".into() }, &|n| wiped.borrow_mut().push(n.to_string())).unwrap();
    assert_eq!(*wiped.borrow(), vec![key_name(&added.id)], "a new address deletes the key, so it is asked for again");
    assert_eq!((updated.name.as_str(), updated.kind, updated.id.as_str()), ("Other", Kind::Anthropic, added.id.as_str()));
    let text = std::fs::read_to_string(dir.join("providers.json")).unwrap();
    assert!(text.contains("\"v\"") && text.contains("anthropic") && !text.to_lowercase().contains("key") && !text.contains("sk-"), "{text}");
    let deleted = std::cell::RefCell::new(Vec::new());
    remove(&dir, &added.id, &|name| deleted.borrow_mut().push(name.to_string())).unwrap();
    assert!(load(&dir).unwrap().is_empty());
    assert_eq!(*deleted.borrow(), vec![key_name(&added.id)], "removing a provider removes its key");
    assert!(remove(&dir, &added.id, &|_| {}).is_err());
}

#[test]
fn these_addresses_are_refused() {
    let dir = scratch("urls");
    for url in [
        "http://openrouter.ai/api/v1",
        "https://localhost/v1",
        "https://10.0.0.5/v1",
        "https://169.254.169.254/latest",
        "https://2130706433/v1",
        "https://0x7f.0.0.1/v1",
        "https://[::1]/v1",
        "https://user:pass@openrouter.ai/v1",
        "https://openrouter.ai@evil.example.com/v1",
        "https://openrouter.ai/v1?x=1",
        "https://openrouter.ai/v1#frag",
        "https://openrouter.ai/../v1",
        "https://openrouter.ai//v1",
        "https://openrouter.ai:0/v1",
        "https://openrouter.ai:99999/v1",
        "https://openrouter.ai/v1 x",
        "ftp://openrouter.ai/v1",
        "openrouter.ai/v1",
        "https://router.internal/v1",
        "https://printer.local/v1",
        "https://singlelabel/v1",
        "",
    ] {
        assert!(check_base_url(url).is_err(), "{url} must be refused");
        assert!(add(&dir, &input(url), 1).is_err(), "{url} must not be saved");
    }
    assert!(load(&dir).unwrap().is_empty());
    for url in ["https://openrouter.ai/api/v1", "https://api.anthropic.com", "https://example.com:8443/v1"] {
        assert!(check_base_url(url).is_ok(), "{url}");
    }
}

#[test]
fn names_models_and_the_count_are_limited() {
    let dir = scratch("limits");
    let mut bad = input("https://openrouter.ai/api/v1");
    bad.name = "x".repeat(61);
    assert!(add(&dir, &bad, 1).is_err());
    bad.name = "  ".into();
    assert!(add(&dir, &bad, 1).is_err());
    let mut bad = input("https://openrouter.ai/api/v1");
    bad.model = "two words".into();
    assert!(add(&dir, &bad, 1).is_err());
    bad.model = "".into();
    assert!(add(&dir, &bad, 1).is_err());
    for _ in 0..MAX_PROVIDERS {
        add(&dir, &input("https://openrouter.ai/api/v1"), 1).unwrap();
    }
    assert!(add(&dir, &input("https://openrouter.ai/api/v1"), 1).is_err(), "one past the limit");
}

#[test]
fn ids_and_key_names_have_one_strict_shape() {
    assert!(is_id("pv_0a1b2c3d") && !is_id("pv_0A1B2C3D") && !is_id("pv_0a1b2c3") && !is_id("xx_0a1b2c3d") && !is_id("pv_0a1b2c3d4"));
    assert_eq!(key_name("pv_0a1b2c3d"), format!("{}pv_0a1b2c3d", KEY_PREFIX));
    assert!(is_key_name(&key_name("pv_0a1b2c3d")) && !is_key_name("potato_relay_key_x") && !is_key_name("openai_api_key"));
}

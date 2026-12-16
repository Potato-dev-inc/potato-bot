//! No sleep: the prefs' defaults, a damaged file, the awake rule, and the awake rule (the hold test is in the lifecycle tests).

use super::no_sleep::{awake_for, load_from, Prefs};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pb-no-sleep-{}-{name}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("no-sleep.json")
}

#[test]
fn a_missing_file_gives_the_defaults() {
    let prefs = load_from(&temp("missing"));
    assert_eq!(prefs, Prefs { on: false, in_computer_mode: true });
}

#[test]
fn a_damaged_file_gives_the_defaults_and_a_partial_file_fills_the_rest() {
    let bad = temp("bad");
    std::fs::write(&bad, "{ not json").unwrap();
    assert_eq!(load_from(&bad), Prefs::default());
    let partial = temp("partial");
    std::fs::write(&partial, r#"{"on":true}"#).unwrap();
    assert_eq!(load_from(&partial), Prefs { on: true, in_computer_mode: true });
}

#[test]
fn awake_is_the_switch_or_computer_mode_with_its_pref() {
    let p = |on, in_computer_mode| Prefs { on, in_computer_mode };
    assert!(!awake_for(p(false, true), false));
    assert!(awake_for(p(true, false), false));
    assert!(awake_for(p(false, true), true));
    assert!(!awake_for(p(false, false), true));
    assert!(awake_for(p(true, true), true));
}

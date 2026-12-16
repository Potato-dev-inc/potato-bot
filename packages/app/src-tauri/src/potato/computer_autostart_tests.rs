//! Computer autostart: on by default (missing or damaged file), and the start decision.

use super::computer_autostart::{load_from, should_start, Prefs};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pb-autostart-{}-{name}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("computer-autostart.json")
}

#[test]
fn it_is_on_by_default_and_a_damaged_file_keeps_it_on() {
    assert_eq!(load_from(&temp("missing")), Prefs { on: true });
    let bad = temp("bad");
    std::fs::write(&bad, "{ not json").unwrap();
    assert_eq!(load_from(&bad), Prefs { on: true });
    let off = temp("off");
    std::fs::write(&off, r#"{"on":false}"#).unwrap();
    assert_eq!(load_from(&off), Prefs { on: false });
}

#[test]
fn it_starts_only_an_installed_sleeping_computer_when_on() {
    let on = Prefs { on: true };
    assert!(should_start(on, "stopped"));
    assert!(!should_start(on, "not_installed"), "no computer installed: nothing to start");
    for state in ["installing", "incomplete", "starting", "running", "failed"] {
        assert!(!should_start(on, state), "{state}");
    }
    assert!(!should_start(Prefs { on: false }, "stopped"), "off means off");
}

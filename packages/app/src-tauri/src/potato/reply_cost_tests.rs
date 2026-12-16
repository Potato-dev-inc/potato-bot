//! Reply costs: recorded per message id, read back, and capped at the newest KEEP.

use std::path::PathBuf;

use super::reply_cost::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-potato-reply-cost-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_recorded_cost_comes_back_by_message_id() {
    let root = temp("roundtrip");
    assert!(load(&root).is_empty());
    record(&root, "m-aaa", 20_000_000).unwrap();
    record(&root, "m-bbb", 500).unwrap();
    let costs = load(&root);
    assert_eq!(costs.get("m-aaa"), Some(&20_000_000));
    assert_eq!(costs.get("m-bbb"), Some(&500));
    assert_eq!(costs.get("m-ccc"), None);
}

#[test]
fn only_the_newest_costs_are_kept() {
    let root = temp("cap");
    // KEEP entries already on disk (a file written in one go), then three real records push the oldest out
    let seeded: Vec<String> = (0..KEEP).map(|i| format!(r#"{{"id":"m-{i}","nano":1}}"#)).collect();
    std::fs::write(path(&root), format!(r#"{{"entries":[{}]}}"#, seeded.join(","))).unwrap();
    for i in KEEP..(KEEP + 3) {
        record(&root, &format!("m-{i}"), 1).unwrap();
    }
    let costs = load(&root);
    assert_eq!(costs.len(), KEEP);
    assert!(!costs.contains_key("m-0"));
    assert!(costs.contains_key(&format!("m-{}", KEEP + 2)));
}

#[test]
fn an_old_file_without_the_timing_fields_still_loads_and_a_new_record_keeps_the_model() {
    let root = temp("timing");
    std::fs::write(path(&root), r#"{"entries":[{"id":"m-old","nano":7}]}"#).unwrap();
    assert_eq!(load(&root).get("m-old"), Some(&7));
    let detail = Detail {
        model: "glm-5.3-flash".into(),
        timing: super::protocol::ReplyTiming { first_token_ms: Some(900), total_ms: Some(4000), temperature: Some(1.0), backup_model: Some("glm-5.3-flash".into()) },
    };
    record_with(&root, "m-new", 9, &detail).unwrap();
    assert_eq!(load(&root).len(), 2);
    assert_eq!(load_backup(&root).get("m-new").map(String::as_str), Some("glm-5.3-flash"));
    assert!(load_backup(&root).get("m-old").is_none());
    assert_eq!(load_models(&root).get("m-new").map(String::as_str), Some("glm-5.3-flash"));
    assert!(load_models(&root).get("m-old").is_none());
}

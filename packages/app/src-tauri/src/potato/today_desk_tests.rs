use super::today_desk::*;
use serde_json::json;

fn card(headline: &str, row: &str, at: i64) -> serde_json::Value {
    json!({ "headline": headline, "summary": "SECRET-SUMMARY", "updatedAt": at, "dismissed": null, "rows": [{ "id": "r", "at": at, "line": row }] })
}

fn tmp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-potato-today-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn helper(id: &str, name: &str, cards: Vec<serde_json::Value>, open: u32, at: i64) -> HelperFacts {
    HelperFacts { id: id.into(), name: name.into(), cards, open_cards: open, at, ..Default::default() }
}

#[test]
fn needing_you_first_then_newest() {
    let facts = vec![helper("a", "Quiet", vec![], 0, 900), helper("b", "Old", vec![card("H1", "SECRET-ROW", 10)], 0, 10), helper("c", "New", vec![], 1, 500)];
    let names: Vec<String> = topics(&facts).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["New", "Old", "Quiet"]);
}

#[test]
fn need_counts_cards_with_rows_and_open_asks() {
    let mut dismissed = card("D", "x", 5);
    dismissed["dismissed"] = json!({ "at": 6 });
    let facts = vec![helper("a", "Mochi", vec![card("Three orders", "SECRET-ROW", 7), dismissed], 2, 7)];
    let t = &topics(&facts)[0];
    // The dismissed card is not live.
    assert_eq!((t["need"].as_u64(), t["live"].as_u64(), t["quiet"].as_bool()), (Some(3), Some(1), Some(false)));
    assert_eq!(t["line"], "Three orders");
}

#[test]
fn area_is_passed_through_and_quiet_has_no_line() {
    let mut h = helper("a", "Miso", vec![], 0, 1);
    h.area = "Money".into();
    let t = &topics(&[h])[0];
    assert_eq!((t["area"].as_str(), t["quiet"].as_bool(), t["line"].is_null()), (Some("Money"), Some(true), true));
}

#[test]
fn close_lines_use_counts_and_owner_names_only() {
    let mut h = helper("a", "Mochi", vec![card("SECRET-HEADLINE", "SECRET-ROW", 7)], 0, 7);
    h.watches = vec![WatchCount { app: "Shopee Seller".into(), woke: 12, asked: 3, dismissed: 8, ignored: 1, worked: 0 }];
    h.jobs_done = vec![("SECRET-GOAL do the thing".into(), 5)];
    h.ran = vec![("Morning check".into(), 6)];
    h.nano = 40_000_000;
    h.steps = 6;
    let lines = close_lines(&[h]);
    let text = serde_json::to_string(&lines).unwrap();
    for secret in ["SECRET-HEADLINE", "SECRET-ROW", "SECRET-GOAL", "SECRET-SUMMARY"] {
        assert!(!text.contains(secret), "{secret} leaked");
    }
    assert_eq!(lines[0], json!({ "k": "looked", "a": { "name": "Mochi", "n": 12, "app": "Shopee Seller", "asked": 3, "dropped": 9, "worked": 0 } }));
    let keys: Vec<&str> = lines.iter().map(|l| l["k"].as_str().unwrap()).collect();
    assert_eq!(keys, ["looked", "job", "ran", "spent", "wait1"]);
    assert_eq!(lines[2]["a"]["title"], "Morning check");
    assert_eq!(lines[3]["a"], json!({ "usd": "0.04", "n": 6 }));
}

#[test]
fn nothing_waiting_when_quiet() {
    assert_eq!(close_lines(&[helper("a", "Mochi", vec![], 0, 0)]), [json!({ "k": "wait0", "a": {} })]);
}

#[test]
fn done_rows_newest_first() {
    let mut h = helper("a", "Mochi", vec![], 0, 0);
    h.jobs_done = vec![("Sorted the shelf".into(), 5)];
    h.ran = vec![("Morning check".into(), 9)];
    let d = done(&[h]);
    assert_eq!((d[0]["text"].as_str(), d[1]["text"].as_str()), (Some("Morning check"), Some("Sorted the shelf")));
}

#[test]
fn file_freezes_after_seven_and_yesterday_shows_before() {
    let root = &tmp("freeze");
    assert!(load_close(root, "2026-12-12", 20 * 60).is_none());
    save_close(root, &Close { day: "2026-12-11".into(), lines: vec![json!("Old.")], ..Default::default() }).unwrap();
    save_close(root, &Close { day: "2026-12-12".into(), lines: vec![json!("Now.")], ..Default::default() }).unwrap();
    assert_eq!(load_close(root, "2026-12-12", 8 * 60).unwrap().lines, [json!("Old.")]);
    assert_eq!(load_close(root, "2026-12-12", 19 * 60).unwrap().lines, [json!("Now.")]);
    assert!(load_close(root, "2026-12-13", 19 * 60).is_none());
}

#[test]
fn keeps_the_newest_thirty_files() {
    let dir = tmp("prune");
    for d in 1..=31 {
        save_close(&dir, &Close { day: format!("2026-10-{d:02}"), ..Default::default() }).unwrap();
    }
    assert_eq!(std::fs::read_dir(dir.join("today")).unwrap().count(), 30);
    assert!(read_close(&dir, "2026-10-01").is_none() && read_close(&dir, "2026-10-31").is_some());
}

#[test]
fn every_job_finished_today_is_kept() {
    let root = tmp("jobs");
    let now = 1_800_000_000_000;
    note_job(&root, "a", "first goal", now);
    note_job(&root, "a", "second goal", now + 1000);
    let day = crate::potato::watch::local_now(now).0;
    assert_eq!(jobs_of(&root, &day).len(), 2);
    assert!(jobs_of(&root, "2001-01-01").is_empty());
}

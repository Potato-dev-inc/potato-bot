//! Tests for sending files into the computer: the names, the source checks, the progress throttle, and the per-file loop run on
//! the fake sandbox. The guest script itself (the ` (2)` rule, the size check, the symbolic-link refusal) is run for real by hand
//! and in the real sandbox, not here.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::computer_send::*;
use super::sandbox::{FakeSandbox, Sandbox, State};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-send-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn names_are_cleaned_for_the_computer() {
    assert_eq!(clean_name("plan/v2\\final.md"), "plan_v2_final.md");
    assert_eq!(clean_name("-rf.txt"), "_rf.txt");
    assert_eq!(clean_name("  spaced.txt  "), "spaced.txt");
    assert_eq!(clean_name(".."), "file");
    assert_eq!(clean_name("."), "file");
    assert_eq!(clean_name(""), "file");
    assert_eq!(clean_name("a\u{0}b\u{7}c"), "a_b_c");
    assert_eq!(clean_name("文件 名.txt"), "文件 名.txt");
    assert_eq!(clean_name(&"x".repeat(300)).len(), MAX_NAME_BYTES);
    // Three bytes a character: the cut lands on a character edge and stays at or under the limit.
    let wide = clean_name(&"字".repeat(100));
    assert!(wide.len() <= MAX_NAME_BYTES && wide.len() > MAX_NAME_BYTES - 3);
}

#[test]
fn the_guest_script_is_one_line_with_no_control_characters() {
    // The gate refuses an argument with a newline or a control character, so the script must pass as one plain argument.
    let script = crate::potato::sandbox::send_script::script();
    assert!(!script.is_empty());
    assert!(!script.chars().any(char::is_control), "the script holds a control character");
    assert_eq!(script.lines().count(), 1);
}

#[test]
fn a_file_over_4_gib_is_refused_with_a_plain_reason() {
    assert!(check_size(MAX_BYTES).is_ok());
    let reason = check_size(MAX_BYTES + 1).unwrap_err();
    assert!(reason.contains("4 GiB"), "{reason}");
}

#[test]
fn only_a_regular_file_that_exists_is_sent() {
    let dir = scratch("source");
    let folder = dir.join("folder");
    std::fs::create_dir_all(&folder).unwrap();
    let file = dir.join("hello world.txt");
    std::fs::write(&file, b"hello").unwrap();

    assert_eq!(check_source(&file), Ok(("hello world.txt".to_string(), 5)));
    assert!(check_source(&folder).unwrap_err().contains("single file"));
    assert!(check_source(&dir.join("gone.txt")).unwrap_err().contains("could not be found"));
    assert!(check_source(Path::new("relative.txt")).unwrap_err().contains("Pick a file"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn progress_is_let_through_about_ten_times_a_second() {
    let start = Instant::now();
    let mut throttle = Throttle::default();
    assert!(throttle.due(start), "the first report goes at once");
    assert!(!throttle.due(start + Duration::from_millis(50)));
    assert!(throttle.due(start + PROGRESS_EVERY));
    assert!(!throttle.due(start + PROGRESS_EVERY + Duration::from_millis(30)));
    assert!(throttle.due(start + Duration::from_millis(250)));
}

#[test]
fn files_go_in_order_and_a_refused_one_does_not_stop_the_rest() {
    let dir = scratch("order");
    let folder = dir.join("sub");
    std::fs::create_dir_all(&folder).unwrap();
    let first = dir.join("a b.txt");
    let last = dir.join("c.txt");
    std::fs::write(&first, b"aaa").unwrap();
    std::fs::write(&last, b"cc").unwrap();
    let paths = vec![text(&folder), text(&first), text(&dir.join("gone.txt")), text(&last)];

    let sandbox = FakeSandbox::new();
    sandbox.start().unwrap();
    let mut progress: Vec<Progress> = Vec::new();
    let result = send_all(&sandbox, &paths, &mut |p| progress.push(p));

    assert_eq!(
        result.sent,
        vec![
            Sent { name: "a b.txt".into(), sandbox_path: "/home/pm/Uploads/a b.txt".into(), bytes: 3 },
            Sent { name: "c.txt".into(), sandbox_path: "/home/pm/Uploads/c.txt".into(), bytes: 2 },
        ]
    );
    assert_eq!(result.failed.len(), 2);
    assert_eq!(result.failed[0].name, "sub");
    assert_eq!(result.failed[1].name, "gone.txt");
    assert!(progress.contains(&Progress { name: "a b.txt".into(), sent: 3, total: 3 }));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stopped_computer_takes_no_file_and_is_not_started() {
    let dir = scratch("stopped");
    let file = dir.join("x.txt");
    std::fs::write(&file, b"x").unwrap();
    let sandbox = FakeSandbox::new();
    let result = send_all(&sandbox, &[text(&file)], &mut |_| {});
    assert!(result.sent.is_empty());
    assert_eq!(result.failed, vec![Failed { name: "x.txt".into(), reason: "Start the bot's computer first.".into() }]);
    assert_eq!(sandbox.status().unwrap().state, State::Stopped);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_big_copy_reports_progress_a_few_times_not_per_chunk() {
    let dir = scratch("progress");
    let file = dir.join("big.bin");
    std::fs::write(&file, vec![1u8; 1024 * 1024]).unwrap();
    let sandbox = FakeSandbox::new();
    sandbox.start().unwrap();
    let mut progress: Vec<Progress> = Vec::new();
    let result = send_all(&sandbox, &[text(&file)], &mut |p| progress.push(p));
    assert_eq!(result.sent.len(), 1);
    assert!(progress.len() <= 2, "one report for the start and one for the end: {progress:?}");
    assert_eq!(progress.last(), Some(&Progress { name: "big.bin".into(), sent: 1024 * 1024, total: 1024 * 1024 }));
    let _ = std::fs::remove_dir_all(&dir);
}

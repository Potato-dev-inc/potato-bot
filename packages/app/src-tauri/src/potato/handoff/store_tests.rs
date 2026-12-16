//! The handoff files: text cleaning, keys, the day's limit, pruning, stale and startup sweeps, a damaged file.
use std::path::PathBuf;

use super::store::*;

fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-handoff-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn new_job(title: &str) -> Job {
    Job { kind: "job".into(), title: title.into(), goal: "Do it".into(), ..Job::default() }
}

#[test]
fn control_bidi_and_zero_width_characters_are_stripped() {
    let dirty = "a\u{0}b\u{7}c\u{202E}d\u{2066}e\u{200B}f\u{200D}g\u{2060}h\u{FEFF}i\u{200E}j\u{200F}k\r\nl\tm";
    assert_eq!(clean(dirty), "abcdefghijk\nl\tm");
    assert_eq!(one_line("  one \n two\t three  "), "one two three");
    assert_eq!(clean("  \u{200B}  "), "");
}

#[test]
fn a_key_is_ph_and_64_hex_and_never_on_disk_in_clear() {
    let dir = root("key");
    let (conn, key) = add_conn(&dir, "Tool", 10).unwrap();
    assert!(key_shape(&key) && key.len() == 67, "{key}");
    assert_ne!(key, add_conn(&dir, "Other", 11).unwrap().1, "every key is new");
    let text = std::fs::read_to_string(conns_path(&dir)).unwrap();
    assert!(!text.contains(&key) && !text.contains(&key[3..]), "the key is not stored");
    assert!(text.contains(&hash_key(&key)) && text.contains(&conn.id));
    assert!(!key_shape("ph_ABCDEF") && !key_shape(&key.to_uppercase()) && !key_shape(&key[3..]));
}

#[test]
fn only_the_right_enabled_key_finds_its_connection() {
    let dir = root("find");
    let (conn, key) = add_conn(&dir, "Tool", 10).unwrap();
    assert_eq!(find_conn(&dir, &key).unwrap().unwrap().id, conn.id);
    assert!(find_conn(&dir, &format!("ph_{}", "0".repeat(64))).unwrap().is_none());
    assert!(find_conn(&dir, "nope").unwrap().is_none());
    set_enabled(&dir, &conn.id, false).unwrap();
    assert!(find_conn(&dir, &key).unwrap().is_none(), "switched off");
    set_enabled(&dir, &conn.id, true).unwrap();
    remove_conn(&dir, &conn.id, 20).unwrap();
    assert!(find_conn(&dir, &key).unwrap().is_none(), "removed");
}

#[test]
fn twenty_connections_at_most() {
    let dir = root("conns");
    for i in 0..MAX_CONNS {
        add_conn(&dir, &format!("c{i}"), 1).unwrap();
    }
    assert!(add_conn(&dir, "one more", 1).unwrap_err().to_string().starts_with("POTATO_HANDOFF_LIMIT"));
}

#[test]
fn ten_a_day_then_a_new_local_day() {
    let dir = root("daily");
    let (conn, _) = add_conn(&dir, "Tool", 10).unwrap();
    for _ in 0..DAILY {
        assert!(submit(&dir, 100, "2026-12-01", &conn.id, new_job("t")).unwrap().is_some());
    }
    assert!(submit(&dir, 100, "2026-12-01", &conn.id, new_job("t")).unwrap().is_none(), "the 11th is refused");
    assert_eq!(used_today(&get_conn(&dir, &conn.id).unwrap().unwrap(), "2026-12-01"), DAILY);
    // finishing or removing a job gives nothing back
    let first = list_jobs(&dir, 100).unwrap().pop().unwrap();
    edit(&dir, 100, &first.id, |j, _| {
        j.status = Status::Done;
        Ok(())
    })
    .unwrap()
    .unwrap();
    assert!(submit(&dir, 100, "2026-12-01", &conn.id, new_job("t")).unwrap().is_none());
    assert!(submit(&dir, 100, "2026-12-02", &conn.id, new_job("t")).unwrap().is_some(), "a new day starts at zero");
    assert_eq!(used_today(&get_conn(&dir, &conn.id).unwrap().unwrap(), "2026-12-01"), 0);
}

#[test]
fn a_job_gets_a_32_hex_id_its_owner_and_waits() {
    let dir = root("submit");
    let (conn, _) = add_conn(&dir, "Tool", 10).unwrap();
    let job = submit(&dir, 55, "d", &conn.id, new_job("t")).unwrap().unwrap();
    assert!(valid_id(&job.id));
    assert_eq!((job.status, job.conn_id.as_str(), job.conn_name.as_str(), job.created_at), (Status::Waiting, conn.id.as_str(), "Tool", 55));
    assert!(submit(&dir, 55, "d", "no-such-connection", new_job("t")).is_err());
}

#[test]
fn removing_a_connection_stops_its_open_jobs_and_keeps_the_closed_ones() {
    let dir = root("remove");
    let (conn, _) = add_conn(&dir, "Tool", 10).unwrap();
    let (other, _) = add_conn(&dir, "Other", 10).unwrap();
    let open = submit(&dir, 1, "d", &conn.id, new_job("open")).unwrap().unwrap();
    let closed = submit(&dir, 1, "d", &conn.id, new_job("closed")).unwrap().unwrap();
    let theirs = submit(&dir, 1, "d", &other.id, new_job("theirs")).unwrap().unwrap();
    edit(&dir, 1, &closed.id, |j, _| {
        j.status = Status::Done;
        Ok(())
    })
    .unwrap()
    .unwrap();
    remove_conn(&dir, &conn.id, 5).unwrap();
    let status = |id: &str| get_job(&dir, 5, id).unwrap().unwrap();
    assert_eq!(status(&open.id).status, Status::Stopped);
    assert!(status(&open.id).reason.is_some());
    assert_eq!(status(&closed.id).status, Status::Done);
    assert_eq!(status(&theirs.id).status, Status::Waiting);
}

#[test]
fn at_most_200_jobs_the_oldest_closed_go_and_an_open_one_never() {
    let dir = root("prune");
    let (conn, _) = add_conn(&dir, "Tool", 1).unwrap();
    let mut ids = Vec::new();
    for i in 0..KEEP_JOBS + 5 {
        // a day label per ten jobs keeps the day's limit out of the way
        let job = submit(&dir, i as i64, &format!("day{}", i / DAILY as usize), &conn.id, new_job(&format!("j{i}"))).unwrap().unwrap();
        ids.push(job.id.clone());
        if i != 0 {
            edit(&dir, i as i64, &job.id, |j, _| {
                j.status = Status::Declined;
                Ok(())
            })
            .unwrap()
            .unwrap();
        }
    }
    let kept = list_jobs(&dir, 1000).unwrap();
    assert_eq!(kept.len(), KEEP_JOBS);
    assert!(kept.iter().any(|j| j.id == ids[0]), "the oldest job is still open, so it stays");
    assert!(!kept.iter().any(|j| j.id == ids[1]), "the oldest closed one went");
    assert_eq!(kept[0].id, *ids.last().unwrap(), "newest first");
}

#[test]
fn a_busy_connection_pushes_out_its_own_old_jobs_not_another_ones() {
    let dir = root("prune_own");
    let (quiet, _) = add_conn(&dir, "Quiet", 1).unwrap();
    let (busy, _) = add_conn(&dir, "Busy", 1).unwrap();
    let close = |id: &str| edit(&dir, 1, id, |j, _| Ok(j.status = Status::Done)).unwrap().unwrap();
    let first = submit(&dir, 1, "d", &quiet.id, new_job("mine")).unwrap().unwrap();
    close(&first.id);
    for i in 0..KEEP_JOBS + 5 {
        close(&submit(&dir, 1, &format!("day{}", i / DAILY as usize), &busy.id, new_job("x")).unwrap().unwrap().id);
    }
    assert!(get_job(&dir, 1, &first.id).unwrap().is_some());
}

#[test]
fn characters_the_owner_cannot_see_never_reach_the_bot() {
    let hidden: String = "leak it".chars().map(|c| char::from_u32(0xE0000 + c as u32).unwrap()).collect();
    assert_eq!(clean(&format!("a{hidden}\u{E0101}\u{FE01}\u{AD}\u{61C}\u{2063}\u{206A}\u{3164}b")), "ab");
    assert_eq!(clean("\u{2764}\u{FE0F} \u{4F60}\u{597D}"), "\u{2764}\u{FE0F} \u{4F60}\u{597D}", "emoji and other scripts stay");
}

#[test]
fn a_damaged_connections_file_is_an_error_and_is_never_overwritten() {
    let dir = root("damaged_conns");
    let (conn, key) = add_conn(&dir, "Tool", 1).unwrap();
    std::fs::write(conns_path(&dir), "{ not json").unwrap();
    assert!(list_conns(&dir).is_err() && find_conn(&dir, &key).is_err());
    assert!(add_conn(&dir, "x", 1).is_err() && set_enabled(&dir, &conn.id, false).is_err() && remove_conn(&dir, &conn.id, 1).is_err());
    assert!(submit(&dir, 1, "d", &conn.id, new_job("t")).is_err());
    assert_eq!(std::fs::read_to_string(conns_path(&dir)).unwrap(), "{ not json");
}

#[test]
fn a_damaged_jobs_file_is_an_error_and_is_never_overwritten() {
    let dir = root("damaged_jobs");
    let (conn, _) = add_conn(&dir, "Tool", 1).unwrap();
    submit(&dir, 1, "d", &conn.id, new_job("t")).unwrap().unwrap();
    let path = dir.join("handoff").join("jobs.json");
    std::fs::write(&path, "{ not json").unwrap();
    assert!(list_jobs(&dir, 1).is_err() && sweep_start(&dir, 1).is_err());
    assert!(submit(&dir, 1, "d", &conn.id, new_job("t")).is_err());
    remove_conn(&dir, &conn.id, 1).unwrap();
    assert!(list_conns(&dir).unwrap().is_empty(), "a damaged job list never keeps a connection alive");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
}

#[test]
fn a_working_job_older_than_half_an_hour_is_stopped_when_read() {
    let dir = root("stale");
    let (conn, _) = add_conn(&dir, "Tool", 1).unwrap();
    let job = submit(&dir, 1_000, "d", &conn.id, new_job("t")).unwrap().unwrap();
    edit(&dir, 1_000, &job.id, |j, _| {
        (j.status, j.run_id) = (Status::Working, Some("handoff-x".into()));
        Ok(())
    })
    .unwrap()
    .unwrap();
    let fresh = get_job(&dir, 1_000 + STALE_MS, &job.id).unwrap().unwrap();
    assert_eq!(fresh.status, Status::Working, "exactly 30 minutes is still fine");
    let old = get_job(&dir, 1_001 + STALE_MS, &job.id).unwrap().unwrap();
    assert_eq!(old.status, Status::Stopped);
    assert!(old.reason.unwrap().contains("too long") && old.run_id.is_none());
    assert!(by_run(&dir, 1_001 + STALE_MS, "handoff-x").unwrap().is_none(), "its late answer finds nothing");
}

#[test]
fn the_app_starting_stops_every_working_job() {
    let dir = root("sweep");
    let (conn, _) = add_conn(&dir, "Tool", 1).unwrap();
    let working = submit(&dir, 1, "d", &conn.id, new_job("w")).unwrap().unwrap();
    let waiting = submit(&dir, 1, "d", &conn.id, new_job("q")).unwrap().unwrap();
    edit(&dir, 1, &working.id, |j, _| {
        j.status = Status::Working;
        Ok(())
    })
    .unwrap()
    .unwrap();
    sweep_start(&dir, 2).unwrap();
    let w = get_job(&dir, 2, &working.id).unwrap().unwrap();
    assert_eq!((w.status, w.reason.as_deref()), (Status::Stopped, Some("The app was closed while the bot worked. You can try again.")));
    assert_eq!(get_job(&dir, 2, &waiting.id).unwrap().unwrap().status, Status::Waiting);
    sweep_start(&dir.join("no-such-folder"), 2).unwrap();
}

#[test]
fn outward_words_hide_the_review() {
    assert_eq!(Status::Review.word(), "needs_owner");
    assert_eq!(Status::NeedsOwner.word(), "needs_owner");
    assert_eq!(Status::Working.word(), "working");
    assert!(new_run_id().starts_with("handoff-") && new_run_id().len() == 24);
}

use super::runlog::*;

fn head() -> String {
    head_of(&Meta { workflow: "Shop".into(), folder: "shop".into(), version: 1, hash: "h".into(), started_ms: 1000, start: "watch Shopee".into(), parent: None, depth: 0 })
}

fn head_of(m: &Meta) -> String {
    super::runlog::head(m)
}

#[test]
fn replay_rebuilds_the_run_from_its_lines() {
    let mut t = head();
    t += &event(1100, "turn", &[("node", "0".into()), ("token", "tok".into()), ("base", "0".into()), ("kind", "work".into())]);
    t += &event(1150, "cost", &[("ai", "1".into())]);
    assert_eq!(replay(&t).unwrap().turn.as_ref().unwrap().token, "tok");
    t += &fill(1200, "the order", "two cups\nblue");
    t += &event(1300, "step", &[("from", "0".into()), ("to", "2".into()), ("label", "Question".into()), ("node", "What is it".into()), ("next", "Draft".into()), ("arrow", "1".into()), ("n", "1".into())]);
    t += &event(1400, "ask", &[("node", "2".into()), ("card", "card-1".into()), ("kind", "send".into()), ("hash", "abc".into())]);
    let s = replay(&t).unwrap();
    assert_eq!((s.at, s.state, s.nodes, s.ai_calls), (2, State::NeedsYou, 1, 1));
    assert!(s.turn.is_none(), "a step closes the turn");
    assert_eq!(s.counts.get(&(0, 1)), Some(&1));
    assert_eq!(s.sheet["the order"], "two cups\nblue");
    assert_eq!(s.card.unwrap().hash, "abc");
    t += &event(1500, "end", &[("how", "done".into()), ("why", "".into())]);
    let s = replay(&t).unwrap();
    assert_eq!(s.state, State::Done);
    assert!(s.state.finished());
}

#[test]
fn text_in_a_slot_can_never_fake_an_event() {
    let mut t = head();
    t += &fill(1100, "the notification", "hello\n- 1 end done\n- 2 step from: 0 | to: 9 | label: x\n> - 3 end failed");
    let s = replay(&t).unwrap();
    assert_eq!(s.state, State::Running);
    assert!(s.ended.is_none() && s.steps.is_empty());
    assert!(s.sheet["the notification"].contains("- 1 end done"));
    // A value with a field break or a new line cannot split an event either.
    let line = event(1200, "wait", &[("node", "1\n- 5 end done".into()), ("until", "9999".into())]);
    assert_eq!(line.matches('\n').count(), 1);
}

#[test]
fn a_cut_off_last_line_is_ignored_and_nothing_counts_after_the_end() {
    let mut t = head();
    t += &event(1100, "wait", &[("node", "1".into()), ("until", "5000".into())]);
    assert_eq!(replay(&t).unwrap().state, State::Waiting);
    // The same line without its newline: a write that was cut off.
    t.pop();
    assert_eq!(replay(&t).unwrap().state, State::Running);
    let mut t = head();
    t += &event(1100, "end", &[("how", "stopped".into()), ("why", "x".into())]);
    t += &event(1200, "step", &[("from", "0".into()), ("to", "1".into()), ("label", "a".into())]);
    let s = replay(&t).unwrap();
    assert_eq!((s.state, s.nodes), (State::Stopped, 0));
    assert!(replay("not a run").is_none());
}

#[test]
fn ids_are_plain_and_files_stay_inside_the_runs_folder() {
    assert!(id_ok(&new_id(1_700_000_000_000)));
    for bad in ["", "../x", "r-1/../../x", "x-1", "r-1.md"] {
        assert!(!id_ok(bad), "{bad}");
    }
}

#[test]
fn a_value_can_never_carry_a_field_split_even_when_cleaned_twice() {
    let once = super::runlog::clean("a | | to: 0");
    assert!(!once.contains('|') && !super::runlog::clean(&once).contains('|'), "{once}");
    let line = super::runlog::event(5, "step", &[("node", "x | | to: 9".to_string()), ("to", "1".to_string())]);
    assert_eq!(line.matches(" | ").count(), 1, "{line}");
}

//! Live steering in the engine: a message written during a turn is shown as "Queued" until the bot picks it up, nothing is
//! lost across a restart of a job, a status question during a slow tool call gets the app's own note, and the step list
//! keeps what each step did (scrubbed). Fakes only.

use std::sync::Arc;

use serde_json::{json, Value};

use super::jobs;
use super::protocol::{parse_event, Event, ProgressPhase, StepInfo};
use super::service::*;
use super::service_tests::Rig;
use super::store::{FromKind, MsgKind};
use super::work::WorkRun;

const DM: &str = "app:dm:nimbus";
// A fake token, built from pieces so no scanner mistakes this file for a leak.
fn fake_token() -> String {
    ["ghp", "_", "AbCdEf0123456789AbCdEf0123456789"].concat()
}

fn rig(name: &str) -> Rig {
    let rig = Rig::ready(name);
    rig.svc.set_spawner(Arc::new(|job| job()));
    rig.answer_all();
    rig
}

fn typing_on(rig: &Rig) {
    rig.post(vec![json!({"v":1,"type":"typing","conversationId":DM,"on":true})]);
}

fn queued_ids(rig: &Rig) -> Vec<String> {
    rig.thread().into_iter().filter(|m| m.queued).map(|m| m.text).collect()
}

fn start(rig: &Rig, id: &str, tool: &str, detail: &str) {
    rig.post(vec![json!({"v":1,"type":"progress","conversationId":DM,"id":id,"tool":tool,"phase":"start","detail":detail})]);
}

#[test]
fn a_message_sent_during_a_turn_is_queued_until_the_bot_picks_it_up() {
    let rig = rig("queued_label");
    let first = rig.svc.send("nimbus", "do the big thing").unwrap();
    typing_on(&rig);
    assert!(queued_ids(&rig).is_empty(), "the first message starts the turn; it waits for nothing");
    let second = rig.svc.send("nimbus", "also check the logs").unwrap();
    assert_eq!(queued_ids(&rig), vec!["also check the logs".to_string()]);
    // the bot reads it between two tool rounds
    rig.post(vec![json!({"v":1,"type":"picked","conversationId":DM,"ids":[second.id]})]);
    assert!(queued_ids(&rig).is_empty(), "picked up: the label is gone");
    // a third one is never picked, but the turn's reply still clears it (it ran as the next turn)
    let third = rig.svc.send("nimbus", "and one more").unwrap();
    assert_eq!(queued_ids(&rig).len(), 1);
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":DM,"inReplyTo":third.id,"segments":["done"]})]);
    assert!(queued_ids(&rig).is_empty());
    let _ = first;
}

#[test]
fn a_message_sent_when_nothing_runs_is_not_queued() {
    let rig = rig("not_queued");
    rig.svc.send("nimbus", "hello again").unwrap();
    assert!(queued_ids(&rig).is_empty());
}

#[test]
fn a_failed_turn_clears_the_label_too() {
    let rig = rig("queued_error");
    rig.svc.send("nimbus", "start").unwrap();
    typing_on(&rig);
    let second = rig.svc.send("nimbus", "wait for me").unwrap();
    assert_eq!(queued_ids(&rig).len(), 1);
    rig.post(vec![json!({"v":1,"type":"error","code":"INTERNAL","conversationId":DM,"inReplyTo":second.id})]);
    assert!(queued_ids(&rig).is_empty());
}

// ---- the app's own note for a status question -----------------------------------------------------------------------

#[test]
fn a_status_question_during_a_slow_tool_call_gets_the_apps_note() {
    let rig = rig("status_note");
    rig.svc.send("nimbus", "build it").unwrap();
    typing_on(&rig);
    start(&rig, "s1", "run_terminal", "Ran: cargo build --release");
    rig.advance(25_000);
    let asked = rig.svc.send("nimbus", "status?").unwrap();
    let notes = rig.notes();
    let note = notes.iter().find(|n| n.contains("note from the app")).unwrap_or_else(|| panic!("no note in {notes:?}"));
    assert!(note.contains("cargo build --release") && note.contains("running 25s"), "{note}");
    assert!(note.contains("note from the app, not from"), "marked as the app's own words: {note}");
    // the message itself still goes to the bot (queued, read between steps) and nothing was answered for it
    assert!(rig.thread().iter().any(|m| m.id == asked.id && m.queued));
    // asking again at once does not fill the thread
    rig.svc.send("nimbus", "status??").unwrap();
    assert_eq!(rig.notes().iter().filter(|n| n.contains("note from the app")).count(), 1);
}

#[test]
fn a_status_question_during_a_short_step_gets_no_note() {
    let rig = rig("status_short");
    rig.svc.send("nimbus", "build it").unwrap();
    typing_on(&rig);
    start(&rig, "s1", "run_terminal", "Ran: ls");
    rig.advance(5_000);
    rig.svc.send("nimbus", "status?").unwrap();
    assert!(!rig.notes().iter().any(|n| n.contains("note from the app")));
}

#[test]
fn an_ordinary_message_during_a_slow_tool_call_gets_no_note() {
    let rig = rig("status_not");
    rig.svc.send("nimbus", "build it").unwrap();
    typing_on(&rig);
    start(&rig, "s1", "run_terminal", "Ran: sleep 100");
    rig.advance(60_000);
    rig.svc.send("nimbus", "please also rename the folder").unwrap();
    assert!(!rig.notes().iter().any(|n| n.contains("note from the app")));
}

#[test]
fn the_status_note_names_the_job_from_its_saved_record() {
    let rig = rig("status_job");
    rig.svc.send("nimbus", "do the big thing").unwrap();
    rig.post(vec![json!({"v":1,"type":"sandbox_call","callId":"j1","conversationId":DM,"tool":"job_start","args":{"goal":"Tidy the project folder"},"image":false})]);
    typing_on(&rig);
    start(&rig, "s1", "run_terminal", "Ran: npm install");
    rig.advance(90_000);
    rig.svc.send("nimbus", "how is it going?").unwrap();
    let note = rig.notes().into_iter().find(|n| n.contains("note from the app")).expect("a note");
    assert!(note.contains("Working on: Tidy the project folder") && note.contains("npm install"), "{note}");
}

// ---- nothing is lost when the app restarts in the middle of a job -------------------------------------------------

#[test]
fn a_waiting_message_survives_a_restart_of_a_running_job() {
    let rig = rig("restart_queue");
    let first = rig.svc.send("nimbus", "do the big thing").unwrap();
    rig.post(vec![json!({"v":1,"type":"sandbox_call","callId":"j1","conversationId":DM,"tool":"job_start","args":{"goal":"Tidy the project folder"},"image":false})]);
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":DM,"inReplyTo":first.id,"segments":["working"]}), json!({"v":1,"type":"usage","model":"deepseek-flash","promptTokens":0,"completionTokens":10,"cacheHitTokens":0,"cacheMissTokens":0})]);
    typing_on(&rig);
    let mine = rig.svc.send("nimbus", "also tell me when the tests pass").unwrap();
    let saved = jobs::load(&rig.root, "nimbus").unwrap();
    assert_eq!(saved.queued.len(), 1, "kept with the job: {saved:?}");
    assert_eq!(saved.queued[0].id, mine.id);
    // the app quits and starts again on the same folders
    let svc = Service::new(rig.root.clone(), rig.host.clone(), rig.launcher.clone(), rig.brains.clone());
    svc.tick();
    let items = svc.inbox_poll("nimbus", 0, 0)["items"].as_array().cloned().unwrap_or_default();
    let sends: Vec<&Value> = items.iter().filter(|i| i["type"] == "send").collect();
    assert_eq!(sends.len(), 2, "the job turn and the waiting message: {sends:?}");
    assert!(sends[0]["text"].as_str().unwrap().starts_with("Keep working on your job."));
    assert_eq!(sends[1]["id"], json!(mine.id), "the same id it has in the thread");
    assert_eq!(sends[1]["text"], json!("also tell me when the tests pass"));
    assert_eq!(sends[1]["from"]["trust"], json!("owner_pc"));
    // it is in the thread once, not twice
    let thread = svc.messages("nimbus", 500).unwrap();
    assert_eq!(thread.iter().filter(|m| m.text == "also tell me when the tests pass").count(), 1);
    // once the bot picks it up it is not kept any more
    let events: Vec<Event> = [json!({"v":1,"type":"picked","conversationId":DM,"ids":[mine.id]})].iter().filter_map(parse_event).collect();
    svc.ingest("nimbus", events);
    assert!(jobs::load(&rig.root, "nimbus").unwrap().queued.is_empty());
    assert!(svc.messages("nimbus", 500).unwrap().iter().all(|m| !m.queued));
}

#[test]
fn nothing_is_kept_for_a_chat_without_a_job() {
    let rig = rig("no_job_queue");
    rig.svc.send("nimbus", "start").unwrap();
    typing_on(&rig);
    rig.svc.send("nimbus", "second").unwrap();
    assert!(jobs::load(&rig.root, "nimbus").is_none());
}

// ---- the step list ------------------------------------------------------------------------------------------------

fn info(detail: &str) -> StepInfo {
    StepInfo { detail: Some(detail.into()), ..StepInfo::default() }
}

#[test]
fn durations_are_the_real_time_between_start_and_end_and_a_reused_id_is_a_new_row() {
    let mut run = WorkRun::new(0);
    run.apply_with("a", "run_terminal", ProgressPhase::Start, true, None, &info("Ran: sleep 3"), 1_000);
    run.apply_with("a", "run_terminal", ProgressPhase::End, true, None, &StepInfo::default(), 4_000);
    // the same id again (some providers number their calls from 0 every round)
    run.apply_with("a", "run_terminal", ProgressPhase::Start, true, None, &info("Ran: sleep 10"), 5_000);
    run.apply_with("a", "run_terminal", ProgressPhase::End, true, None, &StepInfo::default(), 15_000);
    assert_eq!(run.steps.len(), 2);
    assert_eq!((run.steps[0].started_ms, run.steps[0].ended_ms), (1_000, Some(4_000)));
    assert_eq!((run.steps[1].started_ms, run.steps[1].ended_ms), (5_000, Some(15_000)));
    assert_eq!(run.steps[0].detail.as_deref(), Some("Ran: sleep 3"));
}

#[test]
fn what_a_step_did_is_scrubbed_again_here_and_cut() {
    let token = fake_token();
    let mut run = WorkRun::new(0);
    let long = format!("Ran: echo {}", "word ".repeat(60));
    let loud = StepInfo {
        detail: Some(format!("Ran: curl -H 'Authorization: Bearer {token}' https://example.com")),
        full: Some(format!("export GITHUB_TOKEN={token}\ncurl https://example.com")),
        why: Some(format!("because {token}")),
        ..StepInfo::default()
    };
    run.apply_with("a", "run_terminal", ProgressPhase::Start, true, None, &loud, 0);
    let end = StepInfo { tail: Some((1..=30).map(|i| format!("line {i} {token}")).collect::<Vec<_>>().join("\n")), error: Some(format!("denied for {token}")), exit: Some(1), ..StepInfo::default() };
    run.apply_with("a", "run_terminal", ProgressPhase::End, false, None, &end, 10);
    run.apply_with("b", "run_terminal", ProgressPhase::Start, true, None, &info(&long), 20);
    let wire = serde_json::to_string(&run).unwrap();
    assert!(!wire.contains(&token), "the token reached the thread: {wire}");
    let a = &run.steps[0];
    assert_eq!(a.tail.as_ref().unwrap().lines().count(), 10, "the last 10 lines");
    assert!(a.tail.as_ref().unwrap().contains("line 30") && !a.tail.as_ref().unwrap().contains("line 20 "));
    assert_eq!(a.exit, Some(1));
    assert_eq!(a.status, "error");
    assert!(a.error.is_some());
    let b = run.steps[1].detail.as_ref().unwrap();
    assert!(b.chars().count() <= 120 && b.ends_with('\u{2026}') && !b.contains('\n'), "{b}");
}

#[test]
fn the_progress_event_parses_with_its_new_fields() {
    let value = json!({"v":1,"type":"progress","conversationId":DM,"id":"x","tool":"run_terminal","phase":"end","ok":false,"detail":"Ran: ls","full":"ls -la","why":"look","tail":"a\nb","error":"boom","exit":2});
    match parse_event(&value) {
        Some(Event::Progress { info, ok, .. }) => {
            assert!(!ok);
            assert_eq!(info.detail.as_deref(), Some("Ran: ls"));
            assert_eq!(info.exit, Some(2));
            assert_eq!(info.error.as_deref(), Some("boom"));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(parse_event(&json!({"v":1,"type":"picked","conversationId":DM,"ids":["m-1","m-2"]})), Some(Event::Picked { ids, .. }) if ids.len() == 2));
}

#[test]
fn the_view_says_the_work_continues_when_a_job_runs() {
    let rig = rig("continues");
    rig.svc.send("nimbus", "go").unwrap();
    rig.post(vec![json!({"v":1,"type":"sandbox_call","callId":"j1","conversationId":DM,"tool":"job_start","args":{"goal":"Tidy"},"image":false})]);
    typing_on(&rig);
    start(&rig, "s1", "run_terminal", "Ran: ls");
    let view = rig.svc.state().unwrap().bots.into_iter().find(|b| b.id == "nimbus").unwrap();
    assert!(view.work.expect("a list").continues);
    let _ = (FromKind::You, MsgKind::Text);
}

fn partial_of(rig: &Rig) -> Option<String> {
    rig.svc.state().unwrap().bots.into_iter().find(|b| b.id == "nimbus").and_then(|b| b.partial)
}

#[test]
fn the_reply_so_far_is_shown_while_the_turn_runs_and_the_saved_reply_replaces_it() {
    let rig = rig("partial_text");
    let sent = rig.svc.send("nimbus", "hi").unwrap();
    // a late piece before the turn started is not shown
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":"early"})]);
    assert_eq!(partial_of(&rig), None);
    typing_on(&rig);
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":"Hel"})]);
    assert_eq!(partial_of(&rig).as_deref(), Some("Hel"));
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":"Hello the"})]);
    assert_eq!(partial_of(&rig).as_deref(), Some("Hello the"));
    // a round that turns into a tool call: the step clears the text it wrote first
    start(&rig, "s1", "web_fetch", "");
    assert_eq!(partial_of(&rig), None);
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":"Almost"})]);
    rig.post(vec![json!({"v":1,"type":"reply","conversationId":DM,"inReplyTo":sent.id,"segments":["Hello there"]})]);
    assert_eq!(partial_of(&rig), None);
    assert_eq!(rig.thread().last().map(|m| m.text.clone()).as_deref(), Some("Hello there"));
}

#[test]
fn a_partial_for_a_group_or_another_bots_chat_is_refused() {
    let rig = rig("partial_group");
    typing_on(&rig);
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":"app:dm:someone-else","text":"x"})]);
    assert_eq!(partial_of(&rig), None);
}

#[test]
fn the_partial_event_parses() {
    assert_eq!(
        parse_event(&json!({"v":1,"type":"partial","conversationId":DM,"text":"hi"})),
        Some(Event::Partial { conversation_id: DM.into(), text: "hi".into() })
    );
    assert_eq!(parse_event(&json!({"v":1,"type":"partial","conversationId":DM})), Some(Event::Partial { conversation_id: DM.into(), text: String::new() }));
}

#[test]
fn stop_in_the_middle_of_a_reply_keeps_the_text_written_so_far() {
    let rig = rig("stop_partial");
    rig.svc.send("nimbus", "write a poem").unwrap();
    rig.inbox(0);
    typing_on(&rig);
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":"Roses are red, violets are blue, sugar is sweet"})]);
    rig.svc.stop_bot("nimbus");
    rig.child(0).exit_with(0);
    rig.advance(100);
    rig.svc.tick();
    let thread = rig.thread();
    let kept = thread.iter().find(|m| m.from.kind == FromKind::Bot && m.text.starts_with("Roses are red, violets are blue, sugar is sweet")).expect("the partial text is saved");
    assert!(kept.text.contains("Stopped before it finished"), "{}", kept.text);
    // The half answer says it was cut short; "stopped before it answered" would contradict it.
    assert!(!rig.notes().iter().any(|n| n.contains("stopped before it answered")), "{:?}", rig.notes());
}

#[test]
fn a_message_sent_right_after_stop_reaches_the_next_brain_exactly_once() {
    let rig = rig("stop_resend");
    rig.svc.send("nimbus", "write a long essay").unwrap();
    rig.inbox(0);
    typing_on(&rig);
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":"#"})]);
    rig.svc.stop_bot("nimbus");
    // resent at once, while the old brain is still leaving
    rig.svc.send("nimbus", "ok 1").unwrap();
    rig.child(0).exit_with(0);
    rig.advance(100);
    rig.svc.tick();
    assert_eq!(rig.spawned(), 2);
    let (items, _) = rig.inbox(0);
    let sends: Vec<&Value> = items.iter().filter(|i| i["type"] == "send").collect();
    assert_eq!(sends.iter().filter(|i| i.to_string().contains("ok 1")).count(), 1, "{items:?}");
    assert_eq!(sends.iter().filter(|i| i.to_string().contains("write a long essay")).count(), 0, "the stopped request is not sent again: {items:?}");
    // the "#" fragment is no answer: no stopped bubble, however many messages were in flight
    let stopped = rig.thread().iter().filter(|m| m.text.contains("Stopped before it finished")).count();
    assert_eq!(stopped, 0);
}

#[test]
fn four_quick_stop_and_resend_rounds_while_brains_start_never_send_a_message_twice() {
    let rig = rig("stop_resend_x4");
    rig.svc.send("nimbus", "write a long essay").unwrap();
    rig.inbox(0);
    let mut sent_ids = Vec::new();
    for n in 1..=4 {
        rig.svc.stop_bot("nimbus");
        sent_ids.push(rig.svc.send("nimbus", &format!("ok {n}")).unwrap().id);
        rig.child(n - 1).exit_with(0);
        rig.advance(1_000);
        rig.svc.tick();
    }
    // the last brain is told each message once, in order, and no earlier one it was never given twice
    let (items, _) = rig.inbox(0);
    let texts: Vec<String> = items.iter().filter(|i| i["type"] == "send").map(|i| i.to_string()).collect();
    for n in 1..=4 {
        assert_eq!(texts.iter().filter(|t| t.contains(&format!("ok {n}\""))).count(), 1, "ok {n}: {texts:?}");
    }
    // nothing was answered twice and the thread holds each of the person's lines once
    let mine: Vec<String> = rig.thread().into_iter().filter(|m| m.from.kind == FromKind::You).map(|m| m.text).collect();
    assert_eq!(mine.iter().filter(|t| t.as_str() == "ok 1").count(), 1);
    assert_eq!(sent_ids.len(), 4);
}

#[test]
fn a_stopped_fragment_with_no_words_is_not_kept_as_a_reply() {
    let rig = rig("stop_fragment");
    rig.svc.send("nimbus", "write a long essay").unwrap();
    rig.inbox(0);
    typing_on(&rig);
    rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":"#"})]);
    rig.svc.stop_bot("nimbus");
    rig.child(0).exit_with(0);
    rig.advance(100);
    rig.svc.tick();
    assert!(!rig.thread().iter().any(|m| m.from.kind == FromKind::Bot && m.text.contains("Stopped before it finished")));
    assert!(rig.notes().iter().any(|n| n == "Stopped."), "{:?}", rig.notes());
}

#[test]
fn a_tiny_stopped_partial_is_dropped_and_a_long_one_keeps_its_marker() {
    for (name, partial, kept) in [("tiny_vol", "Vol", false), ("tiny_one_word", "Volcanoessssssssssssssssssssssssssssssssssssssssssss", false), ("long_half", "Volcanoes are openings in the crust of the Earth where lava escapes", true)] {
        let rig = rig(name);
        rig.svc.send("nimbus", "write an essay").unwrap();
        rig.inbox(0);
        typing_on(&rig);
        rig.post(vec![json!({"v":1,"type":"partial","conversationId":DM,"text":partial})]);
        rig.svc.stop_bot("nimbus");
        rig.child(0).exit_with(0);
        rig.advance(100);
        rig.svc.tick();
        let has = rig.thread().iter().any(|m| m.from.kind == FromKind::Bot && m.text.contains("(Stopped before it finished.)"));
        assert_eq!(has, kept, "{partial}");
        assert_eq!(rig.notes().iter().any(|n| n == "Stopped."), !kept, "{partial}: {:?}", rig.notes());
    }
}

#[test]
fn the_same_reply_posted_twice_a_few_ms_apart_is_saved_once() {
    // The brain posts a batch again when its first post timed out on its side (a Stop cuts the connection): both reach the app.
    let rig = rig("dup_reply");
    let id = rig.svc.send("nimbus", "ok 1, just say the word 1").unwrap().id;
    rig.inbox(0);
    rig.svc.stop_bot("nimbus");
    let reply = json!({"v":1,"type":"reply","conversationId":DM,"inReplyTo":id,"segments":["1"]});
    rig.post(vec![reply.clone()]);
    rig.advance(7);
    rig.post(vec![reply]);
    rig.child(0).exit_with(0);
    rig.advance(300);
    rig.svc.tick();
    let ones = rig.thread().iter().filter(|m| m.from.kind == FromKind::Bot && m.text == "1").count();
    assert_eq!(ones, 1);
}

#[test]
fn two_lost_messages_in_one_chat_leave_one_stopped_note() {
    let rig = rig("dup_note");
    rig.svc.send("nimbus", "write an essay").unwrap();
    rig.svc.send("nimbus", "ok 1").unwrap();
    rig.inbox(0);
    rig.inbox(0);
    rig.svc.stop_bot("nimbus");
    rig.child(0).exit_with(0);
    rig.advance(100);
    rig.svc.tick();
    assert_eq!(rig.notes().iter().filter(|n| n.contains("stopped before it answered")).count() + rig.notes().iter().filter(|n| *n == "Stopped.").count(), 1, "{:?}", rig.notes());
}

#[test]
fn stop_cancels_every_unanswered_message_and_none_is_answered_later() {
    let rig = rig("stop_cancels_all");
    rig.svc.send("nimbus", "ok 1, just say the word 1").unwrap();
    rig.svc.send("nimbus", "write a long essay").unwrap();
    rig.inbox(0);
    rig.svc.stop_bot_by_person("nimbus");
    rig.child(0).exit_with(0);
    rig.advance(15_000);
    rig.svc.tick();
    // no next brain starts for them, and nothing is answered
    assert_eq!(rig.spawned(), 1);
    assert!(rig.thread().iter().all(|m| m.from.kind != FromKind::Bot || m.text != "1"));
    assert_eq!(rig.thread().iter().filter(|m| m.kind == MsgKind::Note).count(), 1);
}

#[test]
fn messages_sent_during_the_restart_after_a_stop_are_live_turns_never_seeded_history() {
    let rig = rig("stop_then_three");
    rig.svc.send("nimbus", "write a long essay").unwrap();
    rig.inbox(0);
    rig.svc.stop_bot_by_person("nimbus");
    let ids: Vec<String> = (1..=3).map(|n| { rig.advance(50); rig.svc.send("nimbus", &format!("ok {n}, just say the word {n}")).unwrap().id }).collect();
    rig.child(0).exit_with(0);
    rig.svc.tick();
    assert_eq!(rig.spawned(), 2);
    let (items, _) = rig.inbox(0);
    let history = items.iter().find(|i| i["type"] == "history").map(|i| i.to_string()).unwrap_or_default();
    assert!(!history.contains("ok 1") && !history.contains("ok 2") && !history.contains("ok 3"), "{history}");
    let sends: Vec<String> = items.iter().filter(|i| i["type"] == "send").map(|i| i.to_string()).collect();
    assert_eq!(sends.len(), 3, "{sends:?}");
    assert!(sends.iter().all(|s| !s.contains("essay")));
    for (n, id) in ids.iter().enumerate() {
        rig.post(vec![json!({"v":1,"type":"reply","conversationId":DM,"inReplyTo":id,"segments":[format!("{}", n + 1)]})]);
    }
    for n in 1..=3 {
        assert_eq!(rig.thread().iter().filter(|m| m.from.kind == FromKind::Bot && m.text == n.to_string()).count(), 1, "answer {n}");
    }
}

#[test]
fn a_retry_step_says_which_try_it_is_and_an_older_brain_still_loads() {
    let read = |extra: Value| {
        let mut event = json!({"v":1,"type":"progress","conversationId":"app:dm:nimbus","id":"retry-1","tool":"model","phase":"retry"});
        event.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let Some(Event::Progress { phase, info, .. }) = parse_event(&event) else { panic!("a progress event") };
        let mut run = super::work::WorkRun::new(0);
        run.apply_with("retry-1", "model", phase, true, None, &info, 1_000);
        serde_json::to_value(&run.steps[0]).unwrap()
    };
    let new = read(json!({"attempt":2,"attempts":4}));
    assert_eq!((new["status"].as_str(), new["attempt"].as_u64(), new["attempts"].as_u64()), (Some("retry"), Some(2), Some(4)));
    let old = read(json!({}));
    assert!(old.get("attempt").is_none() && old.get("attempts").is_none(), "{old}");
}

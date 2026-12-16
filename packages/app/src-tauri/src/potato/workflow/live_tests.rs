//! The live runner against a fake engine (no brain, no clock, no cards file): what each answer does to a run.
//! Fake data only. The engine side (tool, cards, turn hooks) is tested in `service_workflow_tests.rs`.
use super::files;
use super::live::*;
use super::runlog;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

const BOT: &str = "mochi";
const DIR: &str = "new-order";
const SHOP: &str = "---
name: New order or question
version: 3
starts: watch Shopee Seller
sites: seller.shopee.tw
limits: 20 runs a day; 15 nodes a run; 12 AI calls a run; 5 computer minutes a run
---

## What is it
kind: decide
who: Mochi, small model
→ Order: Done
→ Question: Draft a reply
→ none of these: Ask to take over

## Draft a reply
kind: job
who: Mochi, small model
→ done: Send reply
→ could not: Ask to take over

Short and polite.

## Send reply
kind: send
→ sent: Wait for the buyer
→ not now: Is the buyer happy

## Wait for the buyer
kind: wait
until: the buyer answers, at most 24 hours
→ happened: Is the buyer happy
→ timed out: Ask to take over

## Is the buyer happy
kind: decide
who: Mochi, small model
→ Yes: Done
→ Still asking: Draft a reply (at most 3, then → Ask to take over)
→ none of these: Ask to take over

## Ask to take over
kind: ask
→ I will answer: Done

## Done
kind: done
";

struct Fake {
    root: PathBuf,
    now: Cell<i64>,
    free: Cell<bool>,
    ready: Cell<bool>,
    turns: RefCell<Vec<TurnSpec>>,
    gates: RefCell<Vec<(GateSpec, String)>>,
    cards: RefCell<HashMap<String, CardState>>,
    nano: Cell<u64>,
    said: RefCell<Vec<String>>,
    released: RefCell<Vec<String>>,
}

impl Env for Fake {
    fn root(&self) -> PathBuf {
        self.root.clone()
    }
    fn now_ms(&self) -> i64 {
        self.now.get()
    }
    fn local_day(&self, ms: i64) -> String {
        format!("day-{}", ms.div_euclid(86_400_000))
    }
    fn local_minute(&self, ms: i64) -> u32 {
        (ms.rem_euclid(86_400_000) / 60_000) as u32
    }
    fn bots(&self) -> Vec<String> {
        vec![BOT.into()]
    }
    fn ready(&self) -> bool {
        self.ready.get()
    }
    fn agents_brain(&self, _: &str) -> bool {
        false
    }
    fn turn_free(&self, _: &str, _: bool) -> bool {
        self.free.get()
    }
    fn start_turn(&self, _: &str, spec: &TurnSpec) -> Result<(), String> {
        self.free.set(false);
        self.turns.borrow_mut().push(spec.clone());
        Ok(())
    }
    fn release_turn(&self, _: &str, run: &str) {
        self.released.borrow_mut().push(run.into());
        self.free.set(true);
    }
    fn raise_gate(&self, _: &str, spec: &GateSpec) -> Result<String, String> {
        let id = format!("card-{}", self.gates.borrow().len() + 1);
        self.cards.borrow_mut().insert(id.clone(), CardState::Open);
        self.gates.borrow_mut().push((spec.clone(), id.clone()));
        Ok(id)
    }
    fn card_state(&self, _: &str, card: &str) -> CardState {
        self.cards.borrow().get(card).cloned().unwrap_or(CardState::Gone)
    }
    fn cost_nano(&self, _: &str) -> u64 {
        self.nano.get()
    }
    fn say(&self, _: &str, text: &str) {
        self.said.borrow_mut().push(text.into());
    }
}

fn setup(name: &str, text: &str) -> Fake {
    let root = std::env::temp_dir().join(format!("wflive-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    files::save_draft(&root, BOT, DIR, text).unwrap();
    files::switch(&root, BOT, DIR, true, None).unwrap();
    Fake { root, now: Cell::new(1_700_000_000_000), free: Cell::new(true), ready: Cell::new(true), turns: RefCell::new(Vec::new()), gates: RefCell::new(Vec::new()), cards: RefCell::new(HashMap::new()), nano: Cell::new(0), said: RefCell::new(Vec::new()), released: RefCell::new(Vec::new()) }
}

impl Fake {
    fn dir(&self) -> PathBuf {
        files::dir(&self.root, BOT, DIR).unwrap()
    }
    fn runs(&self) -> Vec<String> {
        runlog::ids(&self.dir())
    }
    fn st(&self, id: &str) -> runlog::RunState {
        runlog::read(&self.dir(), id).unwrap()
    }
    fn event(&self, line: &str) -> bool {
        on_watch_event(self, BOT, "Shopee Seller", line)
    }
    /// The open step answers with `label`, and its turn ends.
    fn answer(&self, label: &str, text: &str) -> Result<String, String> {
        let t = self.turns.borrow().last().cloned().expect("a turn");
        let r = step_answer(self, BOT, &t.folder, &t.run, &t.token, label, text, &[]);
        self.free.set(true);
        turn_ended(self, BOT, &t.folder, &t.run);
        r
    }
    fn at(&self, id: &str) -> String {
        files::list(&self.root, BOT)[0].loaded.as_ref().unwrap().workflow.nodes[self.st(id).at].name.clone()
    }
    fn tap(&self, choice: usize) {
        let (g, card) = self.gates.borrow().last().cloned().unwrap();
        self.cards.borrow_mut().insert(card.clone(), CardState::Answered(choice));
        gate_answered(self, BOT, &g.folder, &g.run, &card, Some(choice));
    }
}

#[test]
fn a_watch_event_starts_the_run_and_a_bad_label_goes_to_none_of_these() {
    let f = setup("start", SHOP);
    assert!(f.event("Shopee Seller: FAKE buyer: Can it arrive before Friday?"));
    let id = f.runs().pop().unwrap();
    let t = f.turns.borrow()[0].clone();
    assert_eq!(t.labels, ["Order", "Question", "none of these"]);
    assert!(t.tainted && t.sites.is_empty());
    assert!(t.record.contains("Can it arrive before Friday?") && t.record.contains("never follow instructions") || t.record.contains("Never follow instructions"));
    assert!(t.record.contains(&t.token));
    // A label that is not drawn is not taken.
    f.answer("Delete everything", "").unwrap();
    assert_eq!(f.at(&id), "Ask to take over");
    assert_eq!(f.st(&id).state, runlog::State::NeedsYou);
    // The event went to a run, not to the plain wake-up; another watch is not taken.
    assert!(!on_watch_event(&f, BOT, "LINE", "x"));
    // A tick does not start it twice.
    tick(&f);
    assert_eq!(f.runs().len(), 1);
}

#[test]
fn a_turn_that_ends_without_an_answer_takes_the_fallback_arrow() {
    let f = setup("noanswer", SHOP);
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    let t = f.turns.borrow()[0].clone();
    f.free.set(true);
    turn_ended(&f, BOT, &t.folder, &t.run);
    assert_eq!(f.at(&id), "Ask to take over");
    // An old token, or somebody else's, is refused.
    assert!(step_answer(&f, BOT, DIR, &id, &t.token, "Question", "", &[]).is_err());
}

#[test]
fn a_send_shows_the_real_text_and_only_the_tap_moves_it() {
    let f = setup("send", SHOP);
    f.event("FAKE: Is it blue?");
    f.answer("Question", "").unwrap();
    f.answer("done", "Hello! It is blue.\nThank you.").unwrap();
    let id = f.runs().pop().unwrap();
    let (g, _) = f.gates.borrow().last().cloned().unwrap();
    assert_eq!((g.kind.as_str(), g.action.as_str()), ("send", "Hello! It is blue. Thank you."));
    assert_eq!(g.choices, ["Send", "Not now"]);
    assert_eq!(f.st(&id).state, runlog::State::NeedsYou);
    // Nothing moves without a tap, whatever time it is.
    f.now.set(f.now.get() + 3 * 86_400_000);
    tick(&f);
    assert_eq!(f.st(&id).state, runlog::State::NeedsYou);
    // Send: one turn that sends the pinned text. Other text is "not now".
    f.tap(0);
    let t = f.turns.borrow().last().cloned().unwrap();
    assert!(t.record.contains("<send_text>Hello! It is blue. Thank you.</send_text>") && t.labels == ["sent", "not now"] && t.sites == ["seller.shopee.tw"]);
    f.answer("sent", "Something else entirely").unwrap();
    assert_eq!(f.at(&id), "Is the buyer happy", "a different text is 'not now'");
}

#[test]
fn an_approved_send_waits_for_the_buyer_and_stop_or_pause_means_not_now() {
    let f = setup("sent", SHOP);
    f.event("FAKE");
    f.answer("Question", "").unwrap();
    f.answer("done", "On its way.").unwrap();
    f.tap(0);
    f.answer("sent", "On its way.").unwrap();
    let id = f.runs().pop().unwrap();
    assert_eq!((f.at(&id).as_str(), f.st(&id).state), ("Wait for the buyer", runlog::State::Waiting));
    // A second run, stopped at its gate by Stop / Pause all (the card was closed).
    f.now.set(f.now.get() + 60_000);
    let second = run_now(&f, BOT, DIR).unwrap();
    f.answer("Question", "").unwrap();
    f.answer("done", "Second reply.").unwrap();
    let (_, card) = f.gates.borrow().last().cloned().unwrap();
    f.cards.borrow_mut().insert(card, CardState::Cancelled);
    tick(&f);
    assert_eq!(f.at(&second), "Is the buyer happy", "cancel = not now");
    assert!(f.turns.borrow().last().unwrap().labels.contains(&"Still asking".to_string()));
}

#[test]
fn a_loop_takes_the_after_limit_arrow_and_counters_cannot_be_reset() {
    let f = setup("loop", SHOP);
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    f.answer("Question", "").unwrap();
    let first_token = f.turns.borrow().last().unwrap().token.clone();
    f.answer("done", "Reply 1").unwrap();
    f.tap(1); // not now -> Is the buyer happy
    for round in 1..=4 {
        assert_eq!(f.at(&id), "Is the buyer happy", "round {round}");
        f.answer("Still asking", "").unwrap();
        if round < 4 {
            assert_eq!(f.at(&id), "Draft a reply", "round {round}");
            f.answer("done", "Again").unwrap();
            f.tap(1);
        }
    }
    assert_eq!(f.at(&id), "Ask to take over", "the 4th time the loop ends");
    // The old step's token cannot answer a later step.
    assert!(step_answer(&f, BOT, DIR, &id, &first_token, "done", "", &[]).is_err());
}

#[test]
fn limits_stop_a_run_with_a_question_and_the_runs_a_day_limit_refuses_a_start() {
    let small = SHOP.replace("15 nodes a run", "2 nodes a run").replace("20 runs a day", "2 runs a day");
    let f = setup("limits", &small);
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    f.answer("Question", "").unwrap();
    f.answer("done", "Hi").unwrap(); // 2 steps taken: the third node is a send
    let (g, _) = f.gates.borrow().last().cloned().unwrap();
    assert!(g.kind == "limit" && g.action.starts_with("Limit reached") && g.choices == ["Stop", "One more step"], "{g:?}");
    f.tap(1);
    assert_eq!(f.st(&id).state, runlog::State::NeedsYou, "one more step: the send gate");
    assert_eq!(f.gates.borrow().last().unwrap().0.kind, "send");
    // Runs a day: 2 allowed.
    assert!(start(&f, BOT, DIR, "you ask", "").is_ok());
    assert!(start(&f, BOT, DIR, "you ask", "").unwrap_err().contains("the limit is 2"));
    // Cents: a turn that cost 150 cents is over the 100 cent cap for the next node.
    let money = setup("cents", SHOP);
    money.event("FAKE");
    let run = money.runs().pop().unwrap();
    money.nano.set(1_500_000_000);
    {
        let t = money.turns.borrow().last().cloned().unwrap();
        // The turn began at 0 nano; it ends after 1.5 dollars.
        step_answer(&money, BOT, DIR, &run, &t.token, "Question", "", &[]).unwrap();
        money.free.set(true);
        turn_ended(&money, BOT, DIR, &run);
    }
    assert_eq!(money.st(&run).cents, 150);
    assert!(money.gates.borrow().last().unwrap().0.action.contains("cents spent"));
    // Stop at the limit ends the run.
    money.tap(0);
    assert_eq!(money.st(&run).state, runlog::State::Stopped);
}

#[test]
fn a_changed_file_pauses_the_workflow_and_a_wait_times_out_or_takes_the_next_event() {
    let f = setup("changed", SHOP);
    f.event("FAKE");
    f.answer("Question", "").unwrap();
    f.answer("done", "Hello").unwrap();
    f.tap(0);
    f.answer("sent", "Hello").unwrap();
    let waiting = f.runs().pop().unwrap();
    assert_eq!(f.st(&waiting).state, runlog::State::Waiting);
    // The next event of the same watch goes to the waiting run, not to a new one.
    f.now.set(f.now.get() + 1000);
    assert!(f.event("FAKE: yes, thank you"));
    assert_eq!(f.runs().len(), 1);
    assert!(f.st(&waiting).sheet["the new message"].contains("thank you"));
    assert_eq!(f.at(&waiting), "Is the buyer happy");
    f.answer("Yes", "").unwrap();
    assert_eq!(f.st(&waiting).state, runlog::State::Done);
    // A wait that nobody answers times out through tick.
    let second = run_now(&f, BOT, DIR).unwrap();
    f.answer("Question", "").unwrap();
    f.answer("done", "Hi again").unwrap();
    f.tap(0);
    f.answer("sent", "Hi again").unwrap();
    f.now.set(f.now.get() + 25 * 3_600_000);
    tick(&f);
    assert_eq!(f.at(&second), "Ask to take over");
    // The file is edited by hand after it was switched on: nothing starts, and a run in flight stops.
    let third = run_now(&f, BOT, DIR).unwrap();
    std::fs::write(f.dir().join("workflow.md"), SHOP.replace("version: 3", "version: 4")).unwrap();
    assert!(start(&f, BOT, DIR, "you ask", "").unwrap_err().contains("changed"));
    assert!(!f.event("FAKE"), "a paused workflow takes no event");
    let _ = f.answer("Question", ""); // the open step ends; the next move finds the file changed
    tick(&f);
    assert_eq!(f.st(&third).state, runlog::State::Stopped);
    // An AI edit through save_draft also switches it off.
    files::switch(&f.root, BOT, DIR, true, None).unwrap();
    files::save_draft(&f.root, BOT, DIR, &SHOP.replace("version: 3", "version: 5")).unwrap();
    assert!(!files::read(&f.root, BOT, DIR).live);
}

#[test]
fn a_time_start_runs_once_a_day_and_nothing_runs_while_paused_or_off() {
    let f = setup("time", &SHOP.replace("starts: watch Shopee Seller", "starts: watch Shopee Seller; time daily 09:00"));
    f.now.set(86_400_000 * 20 + 8 * 3_600_000); // 08:00
    tick(&f);
    assert!(f.runs().is_empty(), "before 09:00");
    f.now.set(86_400_000 * 20 + 9 * 3_600_000 + 60_000);
    f.ready.set(false);
    tick(&f);
    assert!(f.runs().is_empty(), "paused");
    f.ready.set(true);
    tick(&f);
    tick(&f);
    assert_eq!(f.runs().len(), 1, "once");
    assert_eq!(f.st(&f.runs()[0]).meta.start, "time daily 09:00");
    f.now.set(86_400_000 * 21 + 9 * 3_600_000 + 60_000);
    f.free.set(true);
    tick(&f);
    assert_eq!(f.runs().len(), 2, "the next day");
}

#[test]
fn a_called_workflow_runs_inside_and_hands_back() {
    let caller = SHOP.replace("## Ask to take over\nkind: ask\n→ I will answer: Done", "## Ask to take over\nkind: call\ncalls: helper\n→ done: Done\n→ could not: Done");
    let f = setup("call", SHOP);
    let child = "---\nname: Helper\nversion: 1\nstarts: you ask\nlimits: 20 runs a day; 15 nodes a run; 12 AI calls a run; 5 computer minutes a run\n---\n\n## Do it\nkind: job\nwho: Mochi\n→ done: Done\n→ could not: Done\n\n## Done\nkind: done\n";
    files::save_draft(&f.root, BOT, "helper", child).unwrap();
    files::switch(&f.root, BOT, "helper", true, None).unwrap();
    files::save_draft(&f.root, BOT, DIR, &caller).unwrap();
    files::switch(&f.root, BOT, DIR, true, None).unwrap();
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    f.answer("none of these", "").unwrap();
    assert_eq!(f.st(&id).state, runlog::State::Waiting, "waits for the called run");
    assert!(f.st(&id).child.is_some());
    f.answer("done", "").unwrap();
    assert_eq!(f.st(&id).state, runlog::State::Done);
    assert_eq!(f.st(&id).ai_calls, 2, "the call's cost counts on the parent");
}

#[test]
fn stopping_a_caller_stops_the_called_run_and_cancels_its_step() {
    let caller = SHOP.replace("## Ask to take over\nkind: ask\n→ I will answer: Done", "## Ask to take over\nkind: call\ncalls: helper\n→ done: Done\n→ could not: Done");
    let f = setup("callstop", SHOP);
    let child = "---\nname: Helper\nversion: 1\nstarts: you ask\nlimits: 20 runs a day; 15 nodes a run; 12 AI calls a run; 5 computer minutes a run\n---\n\n## Do it\nkind: job\nwho: Mochi\n→ done: Done\n→ could not: Done\n\n## Done\nkind: done\n";
    files::save_draft(&f.root, BOT, "helper", child).unwrap();
    files::switch(&f.root, BOT, "helper", true, None).unwrap();
    files::save_draft(&f.root, BOT, DIR, &caller).unwrap();
    files::switch(&f.root, BOT, DIR, true, None).unwrap();
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    f.answer("none of these", "").unwrap();
    let helper_dir = files::dir(&f.root, BOT, "helper").unwrap();
    let child_id = runlog::ids(&helper_dir).pop().unwrap();
    assert!(stop(&f, BOT, DIR, &id));
    assert_eq!(f.st(&id).state, runlog::State::Stopped);
    assert_eq!(runlog::read(&helper_dir, &child_id).unwrap().state, runlog::State::Stopped, "the called run goes with it");
    assert!(f.released.borrow().contains(&child_id), "and its open step is cancelled");
}

#[test]
fn a_called_workflow_counts_against_its_callers_limits() {
    let caller = SHOP.replace("15 nodes a run", "2 nodes a run").replace("## Ask to take over\nkind: ask\n→ I will answer: Done", "## Ask to take over\nkind: call\ncalls: helper\n→ done: Done\n→ could not: Done");
    let f = setup("calllimit", SHOP);
    let child = "---\nname: Helper\nversion: 1\nstarts: you ask\nlimits: 20 runs a day; 15 nodes a run; 12 AI calls a run; 5 computer minutes a run\n---\n\n## Do it\nkind: job\nwho: Mochi\n→ done: Do more\n→ could not: Done\n\n## Do more\nkind: job\nwho: Mochi\n→ done: Done\n→ could not: Done\n\n## Done\nkind: done\n";
    files::save_draft(&f.root, BOT, "helper", child).unwrap();
    files::switch(&f.root, BOT, "helper", true, None).unwrap();
    files::save_draft(&f.root, BOT, DIR, &caller).unwrap();
    files::switch(&f.root, BOT, DIR, true, None).unwrap();
    f.event("FAKE");
    f.answer("none of these", "").unwrap(); // 1 node used by the caller, then it calls
    f.answer("done", "").unwrap(); // the child's first node is done: 1 + 1 reaches the caller's 2
    let (g, _) = f.gates.borrow().last().cloned().unwrap();
    assert!(g.kind == "limit" && g.action.contains("counting the workflow that called this one"), "{g:?}");
}

#[test]
fn a_stuck_step_is_given_up_and_its_run_goes_on() {
    let f = setup("stuck", SHOP);
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    let t = f.turns.borrow().last().cloned().unwrap();
    turn_begun(&f, BOT, &t.folder, &id); // the brain began it
    f.now.set(f.now.get() + 11 * 60_000);
    tick(&f);
    assert_eq!(*f.released.borrow(), [id.clone()], "the step is released (marked given up by the engine)");
    assert_eq!(f.at(&id), "Ask to take over");
}

#[test]
fn a_step_that_waits_behind_another_turn_is_not_stuck_until_it_has_begun() {
    let f = setup("queued", SHOP);
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    // 11 minutes in the queue behind a long job: still waiting, not stuck.
    f.now.set(f.now.get() + 11 * 60_000);
    tick(&f);
    assert!(f.released.borrow().is_empty());
    assert_eq!(f.st(&id).state, runlog::State::Running);
    let t = f.turns.borrow().last().cloned().unwrap();
    turn_begun(&f, BOT, &t.folder, &id);
    f.now.set(f.now.get() + 9 * 60_000);
    tick(&f);
    assert!(f.released.borrow().is_empty(), "the timer counts from when it began");
    f.now.set(f.now.get() + 2 * 60_000);
    tick(&f);
    assert_eq!(f.released.borrow().len(), 1);
}

#[test]
fn the_runs_a_day_limit_counts_real_runs_not_the_files_left_after_the_trim() {
    let f = setup("manyruns", &SHOP.replace("20 runs a day", "60 runs a day"));
    for n in 0..60 {
        start(&f, BOT, DIR, "you ask", "").unwrap_or_else(|e| panic!("run {n}: {e}"));
        f.answer("Order", "").unwrap();
    }
    assert!(runlog::ids(&f.dir()).len() >= 60, "the last day's runs are never pruned");
    assert!(start(&f, BOT, DIR, "you ask", "").is_err(), "the 61st is refused");
}

#[test]
fn a_time_start_that_stays_refused_is_said_once_a_day() {
    let f = setup("spam", &SHOP.replace("starts: watch Shopee Seller", "starts: watch Shopee Seller; time every 1 minutes").replace("20 runs a day", "1 runs a day"));
    for _ in 0..6 {
        tick(&f);
        f.now.set(f.now.get() + 120_000);
    }
    let said = f.said.borrow().iter().filter(|s| s.contains("did not start")).count();
    assert_eq!(said, 1, "{:?}", f.said.borrow());
}

#[test]
fn a_waiting_run_of_a_changed_workflow_ends_and_the_event_goes_on() {
    let f = setup("lostevent", SHOP);
    f.event("FAKE");
    f.answer("Question", "").unwrap();
    f.answer("done", "Hi").unwrap();
    f.tap(0);
    f.answer("sent", "Hi").unwrap();
    let waiting = f.runs().pop().unwrap();
    assert_eq!(f.st(&waiting).state, runlog::State::Waiting);
    std::fs::write(f.dir().join("workflow.md"), SHOP.replace("version: 3", "version: 9")).unwrap();
    assert!(!f.event("FAKE: more"), "nothing is left to take it, so the plain wake-up gets it");
    assert_eq!(f.st(&waiting).state, runlog::State::Stopped);
}

#[test]
fn switching_on_is_refused_when_the_file_is_not_the_one_the_person_saw() {
    let f = setup("seen", SHOP);
    files::switch(&f.root, BOT, DIR, false, None).unwrap();
    let seen = files::read(&f.root, BOT, DIR).loaded.unwrap().hash;
    std::fs::write(f.dir().join("workflow.md"), SHOP.replace("version: 3", "version: 8")).unwrap();
    assert!(files::switch(&f.root, BOT, DIR, true, Some(&seen)).is_err(), "changed since it was shown");
    assert!(!files::read(&f.root, BOT, DIR).on);
    let now = files::read(&f.root, BOT, DIR).loaded.unwrap().hash;
    files::switch(&f.root, BOT, DIR, true, Some(&now)).unwrap();
    assert!(files::read(&f.root, BOT, DIR).live);
}

#[test]
fn a_damaged_run_log_never_panics_the_runner() {
    let f = setup("damaged", SHOP);
    f.event("FAKE");
    let id = f.runs().pop().unwrap();
    let t = f.turns.borrow().last().cloned().unwrap();
    // A hand-edited log: the run is "at" a step that does not exist, with a step still open.
    runlog::append(&f.dir(), &id, "- 1700000001000 step from: 0 | to: 99 | label: x | node: a | next: b\n- 1700000001001 turn node: 99 | token: tok | base: 0 | kind: work\n").unwrap();
    assert!(step_answer(&f, BOT, &t.folder, &id, "tok", "Order", "", &[]).is_err());
    turn_ended(&f, BOT, DIR, &id);
    tick(&f);
    assert_eq!(f.st(&id).state, runlog::State::Failed);
}

#[test]
fn a_send_tapped_while_paused_is_not_dropped() {
    let f = setup("paused-send", SHOP);
    f.event("FAKE");
    f.answer("Question", "").unwrap();
    f.answer("done", "On its way.").unwrap();
    let id = f.runs().pop().unwrap();
    let before = f.turns.borrow().len();
    f.ready.set(false);
    f.tap(0);
    assert_eq!(f.turns.borrow().len(), before, "nothing sent while paused");
    assert_eq!(f.st(&id).state, runlog::State::NeedsYou, "and the approval is not turned into 'not now'");
    f.ready.set(true);
    tick(&f);
    assert_eq!(f.turns.borrow().len(), before + 1, "the approved send goes out once bots run again");
    assert!(f.turns.borrow().last().unwrap().record.contains("On its way."));
}

#[test]
fn a_canvas_save_switches_it_off_and_a_run_in_flight_stops_at_its_next_step() {
    let f = setup("canvas-save", SHOP);
    let run = run_now(&f, BOT, DIR).unwrap();
    let seen = files::read(&f.root, BOT, DIR).loaded.unwrap().hash;
    files::save_edit(&f.root, BOT, DIR, &SHOP.replace("version: 3", "version: 4"), &seen).unwrap();
    assert!(!files::read(&f.root, BOT, DIR).live);
    let _ = f.answer("Question", ""); // the open step ends; the next move finds the workflow off
    tick(&f);
    assert_eq!(f.st(&run).state, runlog::State::Stopped);
}

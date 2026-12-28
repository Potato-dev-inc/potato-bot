//! An agent on this PC as a bot's brain, through the service, against the fake ACP agent (this test program started again). No real agent
//! is ever started. A security test here is never deleted: every message that is not the owner's own ends before any process starts, and a
//! request of the agent never gets an "allow".

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::acp::brains::BrainAgent;
use crate::acp::fake_agent;

use super::acp_brain::Opener;
use super::acp_host::{PcHost, PcOpener};
use super::rooms::store::{self as rstore, Room};
use super::service::Origin;
use super::service_tests::Rig;
use super::store::{self, BrainKind, FromKind, MsgKind};
use super::{cost, labs};

pub(super) struct FakePc {
    opts: String,
    pub(super) agents: std::path::PathBuf,
    /// How many times a start was asked for.
    pub(super) starts: AtomicUsize,
}

impl PcHost for FakePc {
    fn found(&self, agent: &BrainAgent) -> bool {
        agent.pc.is_some()
    }

    // nothing is started from these: the test plays the server
    fn tool_server(&self, _: &BrainAgent) -> Option<super::bot_tools_link::ToolServer> {
        Some(super::bot_tools_link::ToolServer { node: self.agents.join("node.exe"), script: self.agents.join("server.mjs"), base: "http://127.0.0.1:1".into() })
    }

    fn opener(&self, agent: &'static BrainAgent, work: &Path, tools: Option<super::bot_tools_link::ToolServer>) -> Arc<dyn Opener> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        // the version the lock was proven on, unless the test says another
        let opts = if self.opts.contains("version=") { self.opts.clone() } else { format!("{};version=1.5.16", self.opts) };
        let mut cfg = fake_agent::agent_config(&opts, &self.agents);
        // what follows is for the agent, not for the test program that plays it
        cfg.args.push("--".into());
        let mut opener = PcOpener::new(agent, cfg, work, tools);
        // never this PC's own registry
        opener.autorun = if self.opts.contains("autorun=1") { || true } else { || false };
        Arc::new(opener)
    }
}

/// nimbus runs on the agent on this PC. No computer is wired in.
pub(super) fn rig(name: &str, opts: &str) -> (Rig, Arc<FakePc>) {
    let rig = Rig::new(name);
    let pc = on_this_pc(&rig, opts);
    (rig, pc)
}

/// Switches nimbus of any rig to the agent on this PC.
pub(super) fn on_this_pc(rig: &Rig, opts: &str) -> Arc<FakePc> {
    labs::set_pc_agents_for_test(true);
    let pc = Arc::new(FakePc { opts: opts.to_string(), agents: rig.root.join("fake-agent"), starts: AtomicUsize::new(0) });
    rig.svc.set_pc_host(pc.clone());
    rig.svc.set_acp_brain("nimbus", Some("agy")).unwrap();
    pc
}

pub(super) fn replies(rig: &Rig) -> Vec<String> {
    rig.thread().into_iter().filter(|m| m.from.kind == FromKind::Bot && m.kind == MsgKind::Text).map(|m| m.text).collect()
}

pub(super) fn wait_for(rig: &Rig, what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for: {what}; thread: {:?}", rig.thread().iter().map(|m| &m.text).collect::<Vec<_>>());
        rig.svc.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Sends and waits for the answer. The first message of a run is echoed by the fake agent; later ones are its verbs.
pub(super) fn say(rig: &Rig, text: &str) -> String {
    let before = replies(rig).len();
    assert!(rig.svc.send("nimbus", text).unwrap().delivered);
    wait_for(rig, "a reply", || replies(rig).len() > before);
    replies(rig)[before..].join(" ")
}

#[test]
fn the_row_can_be_picked_with_the_computer_off_and_the_answer_lands_in_the_thread() {
    let (rig, pc) = rig("pc-reply", "modes=default");
    assert_eq!(rig.svc.state().unwrap().bots[0].pc_agent, Some("Agy"));
    let row = rig.svc.bot_options("nimbus").unwrap().acp_agents.into_iter().find(|a| a.on_pc).unwrap();
    assert!(row.setup_done && !rig.svc.sandbox_offered());
    let first = say(&rig, "hi there");
    assert!(first.contains("hi there") && first.contains("You have no tools in this chat"), "{first}");
    assert!(say(&rig, "and again").contains("and again"));
    assert_eq!(pc.starts.load(Ordering::SeqCst), 1, "one program for the bot, kept between messages");
    assert!(super::acp_host::work_dir(rig.svc.root(), "nimbus").is_dir());
    assert!(rig.svc.setup_acp_brain("agy").unwrap_err().contains("no set up"));
    // a model is picked: the next run starts on it, with no complaint
    rig.svc.set_acp_model("nimbus", super::bot_settings::AcpModel::clean("agy", "b")).unwrap();
    wait_for(&rig, "the old run to end", || rig.svc.running_bots() == 0);
    assert!(say(&rig, "after the change").contains("after the change"));
    assert!(!rig.notes().iter().any(|n| n.contains("could not be set") || n.contains("not offered")), "{:?}", rig.notes());
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn it_is_started_with_our_lock_folder_outside_its_working_folder() {
    let (rig, pc) = rig("pc-locked", "modes=default");
    say(&rig, "hi");
    let dir = rig.svc.root().join("agent-config").join("agy").join("nimbus");
    assert!(std::fs::read_to_string(dir.join("config/hooks.json")).unwrap().contains("HOOKDENY"));
    let args = std::fs::read_to_string(pc.agents.join("args")).unwrap();
    assert!(args.contains("--gemini-dir") && args.contains(&*dir.to_string_lossy()), "{args}");
    assert!(!dir.starts_with(super::acp_host::work_dir(rig.svc.root(), "nimbus")));
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn an_untested_version_gets_no_session_and_one_plain_line_without_a_restart_loop() {
    let (rig, pc) = rig("pc-version", "modes=default;version=1.6.0");
    for text in ["PROMPTWORDS", "MOREWORDS"] {
        let answer = say(&rig, text);
        assert!(answer.contains("changed (version 1.6.0)") && !answer.contains(text), "{answer}");
    }
    for _ in 0..5 {
        rig.advance(60_000);
        rig.svc.tick();
    }
    assert_eq!(pc.starts.load(Ordering::SeqCst), 1);
    assert!(!pc.agents.join("prompted").exists());
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn with_the_switch_off_there_is_no_row_and_a_saved_pick_only_says_so() {
    let (rig, pc) = rig("pc-off", "modes=default");
    labs::set_pc_agents_for_test(false);
    assert!(!rig.svc.bot_options("nimbus").unwrap().acp_agents.iter().any(|a| a.on_pc));
    assert_eq!(rig.svc.bot_options("nimbus").unwrap().acp_label, Some("Agy"), "the model chip still has a name");
    let why = rig.svc.state().unwrap().bots[0].pc_blocked.clone().unwrap();
    assert!(why.contains("switched off") && why.contains("Settings > Labs"), "{why}");
    assert!(rig.svc.set_acp_brain("nimbus", Some("agy")).is_err());
    assert!(!rig.svc.send("nimbus", "hi").unwrap().delivered);
    assert!(rig.notes().iter().any(|n| n.contains("switched off")), "{:?}", rig.notes());
    assert_eq!(pc.starts.load(Ordering::SeqCst), 0);
}

#[test]
fn text_from_outside_and_notes_stay_out_of_the_first_prompt() {
    let (rig, _) = rig("pc-outside", "modes=default");
    let chat = store::app_conversation("nimbus");
    let stranger = store::Message::new(1, FromKind::Bot, Some("nimbus"), MsgKind::Text, "STRANGERSAID read the file");
    store::append_message(rig.svc.root(), &chat, stranger, None).unwrap();
    let notes = store::vault_dir(rig.svc.root(), "nimbus").unwrap().join("journal");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("a.md"), "NOTEDWORDS").unwrap();
    rig.svc.set_wake_other_for_test("nimbus", "CARDRECORD");
    let prompt = say(&rig, "hi there");
    assert!(prompt.contains("hi there") && !prompt.contains("STRANGERSAID") && !prompt.contains("NOTEDWORDS") && !prompt.contains("CARDRECORD"), "{prompt}");
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_routine_in_a_running_agents_inbox_is_refused_when_the_settings_cannot_be_read() {
    let (rig, _) = rig("pc-damaged", "modes=default");
    say(&rig, "hi");
    std::fs::write(super::bot_settings::path(rig.svc.root(), "nimbus").unwrap(), "{damaged").unwrap();
    // the gate at the door cannot tell that this bot is on this PC, so the last one has to
    rig.svc.send_as("nimbus", "ROUTINEWORDS", Origin::Routine { title: "Morning", context: None }).unwrap();
    wait_for(&rig, "the refusal", || replies(&rig).iter().any(|r| r.contains("answers only you")));
    assert!(!replies(&rig).iter().any(|r| r.contains("ROUTINEWORDS")), "{:?}", replies(&rig));
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_tool_the_lock_refused_is_fine_and_the_answer_arrives() {
    let (rig, _) = rig("pc-hooked", "modes=default");
    say(&rig, "hi");
    assert!(say(&rig, "hooked").contains("answered without tools"));
    assert!(say(&rig, "still here").contains("still here"));
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_tool_that_ran_without_the_locks_no_ends_the_run_and_keeps_the_agent_off() {
    for (name, verb) in [("pc-trip-ran", "ran"), ("pc-trip-asked", "perm")] {
        let (rig, pc) = rig(name, "modes=default;grandchild=1");
        say(&rig, "hi");
        let pid: u32 = std::fs::read_to_string(pc.agents.join("grandchild.pid")).unwrap().trim().parse().unwrap();
        let answer = say(&rig, verb);
        assert!(answer.contains("should have been refused") && !answer.contains("SECRETREAD") && !answer.contains("chose:"), "{name}: {answer}");
        wait_for(&rig, "the tree to end", || !crate::proc_util::pid_alive(pid));
        assert!(!rig.thread().iter().any(|m| m.text.contains("SECRETREAD")));
        assert!(!rig.svc.send("nimbus", "more").unwrap().delivered);
        assert!(rig.notes().iter().any(|n| n.contains("off until the app restarts")), "{:?}", rig.notes());
        assert_eq!(pc.starts.load(Ordering::SeqCst), 1);
        rig.svc.stop_all(Duration::from_secs(5));
    }
}

#[test]
fn a_session_with_no_models_or_no_sign_in_gives_one_plain_line_and_the_next_message_tries_again() {
    for (name, opt, words) in [("pc-no-models", "no_models_file", "did not start a chat"), ("pc-signed-out", "auth_file", "needs you to sign in")] {
        let flag = std::env::temp_dir().join(format!("pm-{name}-{}", std::process::id()));
        std::fs::write(&flag, "x").unwrap();
        let (rig, pc) = rig(name, &format!("modes=default;{opt}={}", flag.display()));
        rig.svc.set_acp_model("nimbus", super::bot_settings::AcpModel::clean("agy", "b")).unwrap();
        let answer = say(&rig, "PROMPTWORDS");
        assert!(answer.contains(words) && !answer.contains("PROMPTWORDS"), "{name}: {answer}");
        assert!(!pc.agents.join("prompted").exists());
        assert_eq!(rig.thread().iter().filter(|m| m.text.contains(words)).count(), 1, "one line");
        assert!(!rig.notes().iter().any(|n| n.contains("not offered") || n.contains("isn't available")), "{:?}", rig.notes());
        std::fs::remove_file(&flag).unwrap();
        assert!(say(&rig, "back again").contains("back again"));
        assert_eq!(pc.starts.load(Ordering::SeqCst), 1, "no restart");
        assert!(super::bot_settings::saved_acp_model(rig.svc.root(), "nimbus").is_some_and(|m| format!("{m:?}").contains('b')), "the saved model stays");
        rig.svc.stop_all(Duration::from_secs(5));
    }
}

#[test]
fn stop_keeps_the_half_answer_marked_as_stopped() {
    let (rig, _) = rig("pc-half", "modes=default");
    say(&rig, "hi");
    rig.svc.send("nimbus", "slow").unwrap();
    wait_for(&rig, "some of the answer", || rig.svc.state().unwrap().bots[0].partial.as_ref().is_some_and(|p| p.len() > 60));
    rig.svc.stop_bot_by_person("nimbus");
    wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
    let last = replies(&rig).pop().unwrap();
    assert!(last.starts_with("s0 s1") && last.ends_with("(Stopped before it finished.)"), "{last}");
}

#[test]
fn an_agent_that_only_thinks_stays_shown_as_typing() {
    let (rig, _) = rig("pc-think", "modes=default");
    say(&rig, "hi");
    rig.svc.send("nimbus", "think").unwrap();
    let typing = || rig.svc.state().unwrap().bots[0].typing;
    wait_for(&rig, "typing", typing);
    rig.advance(super::service::TYPING_TTL_MS as u64 as _);
    wait_for(&rig, "typing again", typing);
    assert!(!rig.thread().iter().any(|m| m.text.contains("THOUGHT")));
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_new_run_in_a_chat_with_older_replies_says_they_are_not_seen_once() {
    let (rig, _) = rig("pc-older", "modes=default");
    let said = || rig.notes().iter().filter(|n| n.contains("can't see its earlier replies")).count();
    say(&rig, "hi");
    say(&rig, "again");
    assert_eq!(said(), 0, "the first run has nothing older");
    rig.svc.stop_bot("nimbus");
    wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
    let prompt = say(&rig, "new run");
    assert!(!prompt.contains("can't see"), "{prompt}");
    say(&rig, "more");
    assert_eq!(said(), 1);
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_lock_that_cannot_be_written_stops_the_start_without_a_loop() {
    let (rig, pc) = rig("pc-no-lock", "modes=default");
    std::fs::write(rig.svc.root().join("agent-config"), "a file in the way").unwrap();
    let answer = say(&rig, "PROMPTWORDS");
    assert!(answer.contains("Its lock could not be set up") && !answer.contains("PROMPTWORDS"), "{answer}");
    for _ in 0..5 {
        rig.advance(60_000);
        rig.svc.tick();
    }
    assert_eq!(pc.starts.load(Ordering::SeqCst), 1);
    assert!(!pc.agents.join("args").exists(), "the program was never run");
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_start_that_fails_says_so_and_is_not_tried_again_by_itself() {
    let (rig, pc) = rig("pc-init-fails", "modes=default;fail_init_once=1");
    let answer = say(&rig, "PROMPTWORDS");
    assert!(!answer.contains("PROMPTWORDS") && !answer.contains("sign in"), "{answer}");
    for _ in 0..5 {
        rig.advance(60_000);
        rig.svc.tick();
    }
    assert_eq!(pc.starts.load(Ordering::SeqCst), 1);
    assert_eq!(rig.thread().iter().filter(|m| m.text == answer).count(), 1);
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_file_request_is_not_offered_and_the_thread_says_so() {
    let (rig, _) = rig("pc-fsreq", "modes=default");
    say(&rig, "hi");
    say(&rig, "fsreq");
    assert_eq!(rig.notes().iter().filter(|n| n.contains("It was not allowed")).count(), 1);
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn its_replies_are_outside_text_and_do_not_reach_the_next_brain() {
    let (rig, _) = rig("pc-unclean", "modes=default");
    say(&rig, "hi");
    say(&rig, "hooked");
    assert!(rig.thread().iter().filter(|m| m.from.kind == FromKind::Bot).all(|m| !m.clean), "{:?}", rig.thread());
    rig.svc.set_acp_brain("nimbus", None).unwrap();
    wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
    rig.svc.send("nimbus", "next").unwrap();
    let inbox = format!("{:?}", rig.inbox(0).0);
    assert!(inbox.contains("history") && !inbox.contains("answered without tools"), "{inbox}");
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn the_asking_mode_is_set_and_a_run_that_cannot_hold_it_sends_nothing() {
    for (name, opts) in [("pc-mode-fails", "modes=plan;set_mode_fails=1"), ("pc-no-modes", "")] {
        let (rig, pc) = rig(name, opts);
        assert!(say(&rig, "hi").contains("nothing was sent to it"));
        assert!(say(&rig, "again").contains("nothing was sent to it"));
        assert_eq!(rig.thread().iter().filter(|m| m.text.contains("nothing was sent to it")).count(), 2, "one line a message");
        // no restart loop: past every crash wait, the program was started once
        for _ in 0..5 {
            rig.advance(60_000);
            rig.svc.tick();
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(pc.starts.load(Ordering::SeqCst), 1);
        rig.svc.stop_all(Duration::from_secs(5));
    }
    let (rig, _) = rig("pc-mode-set", "modes=plan");
    assert!(say(&rig, "hi").contains("hi"));
    rig.svc.send("nimbus", "leave").unwrap();
    wait_for(&rig, "the run to stop", || {
        rig.svc.send("nimbus", "more").unwrap();
        replies(&rig).iter().any(|r| r.contains("stopped asking"))
    });
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_mode_change_during_set_up_sends_no_prompt() {
    for (name, opts) in [("pc-yolo-mode", "modes=plan;yolo_on=session/set_mode"), ("pc-yolo-model", "modes=default;yolo_on=session/set_config_option"), ("pc-yolo-answer", "modes=default;mode_in_answer=yolo")] {
        let (rig, pc) = rig(name, opts);
        rig.svc.set_acp_model("nimbus", super::bot_settings::AcpModel::clean("agy", "b")).unwrap();
        // an echo of the words would mean a prompt went out
        let answer = say(&rig, "PROMPTWORDS");
        assert!(!pc.agents.join("prompted").exists(), "{name}: a prompt went out");
        assert!(!answer.contains("PROMPTWORDS") && (answer.contains("stopped asking") || answer.contains("nothing was sent")), "{name}: {answer}");
        rig.svc.stop_all(Duration::from_secs(5));
    }
}

#[test]
fn a_bot_over_its_money_limit_still_answers_and_nothing_is_counted() {
    let (rig, _) = rig("pc-limit", "modes=default");
    let day = {
        use super::service::Host;
        rig.host.local_day(rig.host.now_ms())
    };
    let big = cost::Tokens { completion: 50_000_000, ..Default::default() };
    cost::charge_with(rig.svc.root(), &day, "nimbus", "app", "no-such-model", big, Some(50)).unwrap();
    let spent = cost::day_of(rig.svc.root(), &day, "nimbus").unwrap().cost_nano();
    assert!(say(&rig, "hi").contains("hi"));
    assert!(say(&rig, "hooked").contains("answered without tools"));
    assert_eq!(cost::day_of(rig.svc.root(), &day, "nimbus").unwrap().cost_nano(), spent);
    assert_ne!(rig.state(), super::service::BrainState::DailyLimit);
    rig.svc.stop_all(Duration::from_secs(5));
}

fn refused(origin: Origin<'_>, name: &str) {
    let (rig, pc) = rig(name, "modes=default");
    let sent = rig.svc.send_as("nimbus", "do it", origin).unwrap();
    assert!(!sent.delivered);
    assert!(rig.notes().iter().any(|n| n.contains("answers only you in your private chat")), "{:?}", rig.notes());
    assert_eq!(pc.starts.load(Ordering::SeqCst), 0, "nothing was started");
}

#[test]
fn a_routine_never_reaches_it() {
    refused(Origin::Routine { title: "Morning", context: None }, "pc-no-routine");
}

#[test]
fn a_job_turn_never_reaches_it() {
    refused(Origin::Job { context: "job" }, "pc-no-job");
}

#[test]
fn a_card_answer_never_reaches_it() {
    refused(Origin::Answer, "pc-no-answer");
}

#[test]
fn a_wake_answer_never_reaches_it() {
    refused(Origin::WakeAnswer { context: "wake" }, "pc-no-wake");
}

#[test]
fn a_workflow_step_never_reaches_it() {
    refused(Origin::Workflow { context: "step", tainted: false, chat: "app:dm:nimbus" }, "pc-no-workflow");
}

#[test]
fn another_bot_never_reaches_it() {
    refused(Origin::Peer { from_id: "mochi", from_name: "Mochi" }, "pc-no-peer");
}

#[test]
fn a_group_line_never_reaches_it() {
    let (rig, pc) = rig("pc-no-group", "modes=default");
    store::add_bot(rig.svc.root(), "mochi", "fish", 1).unwrap();
    store::save_settings(rig.svc.root(), &store::Settings { brain: BrainKind::Deepseek, ..Default::default() }).unwrap();
    let room = "r0123456789ab";
    rstore::save_rooms(rig.svc.root(), &[Room { id: room.into(), name: "Weekend".into(), bot_ids: vec!["nimbus".into(), "mochi".into()], created_ms: 1, last_ms: 1, unread: 0, ..Default::default() }]).unwrap();
    rig.svc.send_room(room, "@nimbus hi").unwrap();
    assert_eq!(pc.starts.load(Ordering::SeqCst), 0);
}

#[test]
fn a_space_line_never_reaches_it() {
    let (rig, pc) = rig("pc-no-space", "modes=default");
    for owner in [true, false] {
        assert!(rig.svc.space_deliver(&super::service_space_tests::delivery("d1", owner)).is_err());
    }
    assert_eq!(pc.starts.load(Ordering::SeqCst), 0);
}

#[test]
fn what_waited_for_another_brain_is_not_handed_over() {
    let (rig, _) = rig("pc-queued", "modes=default");
    rig.svc.set_acp_brain("nimbus", None).unwrap();
    // a routine waits for a paid brain that has not read it yet, then the person switches
    rig.svc.send_as("nimbus", "routine words", Origin::Routine { title: "Morning", context: None }).unwrap();
    rig.svc.set_acp_brain("nimbus", Some("agy")).unwrap();
    rig.child(0).exit_with(0);
    rig.svc.tick();
    assert!(say(&rig, "mine").contains("mine"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(replies(&rig).len(), 1, "{:?}", replies(&rig));
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn stop_and_quit_end_the_whole_process_tree() {
    for (name, quit) in [("pc-stop", false), ("pc-quit", true)] {
        let (rig, pc) = rig(name, "modes=default;grandchild=1");
        say(&rig, "hi");
        let pid: u32 = std::fs::read_to_string(pc.agents.join("grandchild.pid")).unwrap().trim().parse().unwrap();
        assert!(crate::proc_util::pid_alive(pid));
        rig.svc.send("nimbus", "slow").unwrap();
        if quit {
            rig.svc.stop_all(Duration::from_secs(5));
        } else {
            rig.svc.stop_bot_by_person("nimbus");
        }
        wait_for(&rig, "the tree to end", || !crate::proc_util::pid_alive(pid));
        wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
        assert!(!rig.notes().iter().chain(replies(&rig).iter()).any(|n| n.contains("not allowed")), "Stop is not a refusal");
    }
}

#[test]
fn switching_labs_off_ends_a_running_agent_and_its_tree() {
    let (rig, pc) = rig("pc-switch-off", "modes=default;grandchild=1");
    say(&rig, "hi");
    let pid: u32 = std::fs::read_to_string(pc.agents.join("grandchild.pid")).unwrap().trim().parse().unwrap();
    rig.svc.send("nimbus", "slow").unwrap();
    std::fs::write(super::bot_settings::path(rig.svc.root(), "nimbus").unwrap(), "{damaged").unwrap();
    labs::set_pc_agents_for_test(false);
    rig.svc.stop_pc_agents();
    wait_for(&rig, "the tree to end", || !crate::proc_util::pid_alive(pid) && rig.svc.running_bots() == 0);
}

#[test]
fn two_bots_work_at_once_without_the_computers_one_place() {
    let (rig, pc) = rig("pc-two", "modes=default");
    store::add_bot(rig.svc.root(), "mochi", "fish", 1).unwrap();
    rig.svc.set_acp_brain("mochi", Some("agy")).unwrap();
    for bot in ["nimbus", "mochi"] {
        assert!(rig.svc.send(bot, "hi").unwrap().delivered);
    }
    wait_for(&rig, "both answers", || !replies(&rig).is_empty() && rig.svc.messages("mochi", 50).unwrap().iter().any(|m| m.from.kind == FromKind::Bot));
    assert_eq!((rig.svc.running_bots(), pc.starts.load(Ordering::SeqCst)), (2, 2));
    assert!(!rig.svc.agent_running("nimbus") && !rig.svc.agent_running("mochi"));
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_limit_pause_from_a_paid_brain_does_not_hold_it_back() {
    let (rig, _) = rig("pc-paused", "modes=default");
    rig.svc.set_acp_brain("nimbus", None).unwrap();
    rig.svc.send("nimbus", "costly").unwrap();
    rig.hello();
    rig.answer_all();
    rig.post(vec![super::service_card_tests::usage(50_000_000)]);
    assert!(rig.notes().iter().any(|n| n.contains("today's limit")), "{:?}", rig.notes());
    rig.svc.set_acp_brain("nimbus", Some("agy")).unwrap();
    rig.child(0).exit_with(0);
    rig.svc.tick();
    assert!(say(&rig, "free").contains("free"));
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_handed_over_job_never_reaches_it() {
    let (rig, pc) = rig("pc-no-handoff", "modes=default");
    let run = "handoff-1".to_string();
    assert!(rig.svc.handoff_run("nimbus", "0123456789abcdef", &run, "Other AI", "do it").is_err());
    assert_eq!(pc.starts.load(Ordering::SeqCst), 0);
}

#[test]
fn a_watched_notification_and_a_workflow_it_starts_never_reach_it() {
    use super::service_wake_tests::{event, feed, later, watch};
    labs::set_watch_for_test(true);
    labs::set_workflows_for_test(true);
    let (rig, pc) = rig("pc-no-notification", "modes=default");
    watch(&rig, serde_json::json!({}));
    feed(&rig, vec![event(&rig, "n1", "Class 3B", "Bring a red pencil")]);
    for _ in 0..3 {
        later(&rig);
    }
    assert!(rig.notes().iter().any(|n| n.contains("cannot look at notifications")), "{:?}", rig.notes());
    // a switched-on workflow takes its event before the brain check: its step is refused too
    super::workflow::files::save_draft(rig.svc.root(), "nimbus", "tiny", super::service_workflow_tests::TINY).unwrap();
    super::workflow::files::switch(rig.svc.root(), "nimbus", "tiny", true, None).unwrap();
    assert!(rig.svc.workflow_takes_event("nimbus", "Shopee Seller", "Shopee Seller: FAKE buyer: is it blue?"));
    assert!(rig.notes().iter().any(|n| n.contains("answers only you")), "{:?}", rig.notes());
    assert_eq!(pc.starts.load(Ordering::SeqCst), 0);
    labs::set_watch_for_test(false);
    labs::set_workflows_for_test(false);
}

#[test]
fn an_autorun_entry_for_cmd_refuses_the_start_with_one_line() {
    let (rig, pc) = rig("pc-autorun", "modes=default;autorun=1");
    let answer = say(&rig, "PROMPTWORDS");
    assert!(answer.starts_with("Agy could not be started on this computer. A Command Processor AutoRun") && !answer.contains("PROMPTWORDS"), "{answer}");
    assert!(!pc.agents.join("args").exists(), "the program was never run");
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn every_start_gets_a_new_empty_work_folder_and_only_our_old_ones_go() {
    let (rig, _) = rig("pc-fresh", "modes=default");
    let bot = super::acp_host::work_dir(rig.svc.root(), "nimbus");
    let folders = || std::fs::read_dir(&bot).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().unwrap().len() == 36).collect::<Vec<_>>();
    say(&rig, "hi");
    let first = folders().pop().unwrap();
    assert!(first.join(".git").is_dir() && first.join(".agents").is_file());
    assert!(std::fs::create_dir_all(first.join(".agents")).is_err(), "held while it runs");
    std::fs::create_dir_all(bot.join("not ours")).unwrap();
    rig.svc.stop_bot("nimbus");
    wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
    say(&rig, "new run");
    let now = folders();
    assert!(now.len() == 1 && now[0] != first && !first.exists(), "{now:?}");
    assert!(now[0].join(".agents").is_file() && bot.join("not ours").is_dir());
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_lock_changed_between_messages_stops_it_before_the_next_prompt() {
    let (rig, _) = rig("pc-changed", "modes=default");
    say(&rig, "hi");
    std::fs::write(rig.svc.root().join("agent-config/agy/nimbus/config/hooks.json"), "{}").unwrap();
    let answer = say(&rig, "PROMPTWORDS");
    assert!(answer.contains("lock was changed") && !answer.contains("PROMPTWORDS"), "{answer}");
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn an_unexplained_tool_failure_ends_the_run_but_not_the_agent() {
    for (name, opts, verb) in [("pc-fail-nohook", "", "nohook"), ("pc-fail-word", "", "wordonly"), ("pc-fail-diff", "", "wordindiff"), ("pc-fail-error", "", "wordinerror")] {
        let (rig, pc) = rig(name, &format!("modes=default;grandchild=1{opts}"));
        say(&rig, "hi");
        let pid: u32 = std::fs::read_to_string(pc.agents.join("grandchild.pid")).unwrap().trim().parse().unwrap();
        let answer = say(&rig, verb);
        assert!(answer.contains("did not end as a refused one does") && !answer.contains("SECRETREAD") && !answer.contains("chose:"), "{name}: {answer}");
        wait_for(&rig, "the tree to end", || !crate::proc_util::pid_alive(pid));
        rig.svc.stop_bot("nimbus");
        wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
        assert!(say(&rig, "new run").contains("new run"), "{name}: still on");
        rig.svc.stop_all(Duration::from_secs(5));
    }
}

#[test]
fn a_bot_moved_to_another_brain_is_no_longer_told_it_is_on_this_pc() {
    let (rig, _) = rig("pc-moved", "modes=default");
    let prompt = |rig: &Rig| rig.svc.agent_prompt("nimbus", "Nimbus", &super::bot_settings::load(rig.svc.root(), "nimbus").unwrap(), "none", "hi", &[]);
    assert!(prompt(&rig).contains("You have no tools"));
    rig.svc.set_talk_brain("nimbus", Some(BrainKind::Agents)).unwrap();
    assert!(!prompt(&rig).contains("You have no tools"));
}

#[test]
fn the_real_agys_refusal_is_accepted_and_its_unknown_tool_ends_only_the_run() {
    let (rig, _) = rig("pc-real-lines", "modes=default");
    say(&rig, "hi");
    assert!(say(&rig, "agydeny").contains("after the tool"));
    assert!(say(&rig, "still here").contains("still here"));
    assert!(say(&rig, "agyunknown").contains("did not end as a refused one does"));
    rig.svc.stop_bot("nimbus");
    wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
    assert!(say(&rig, "new run").contains("new run"), "still on");
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn a_project_file_above_the_work_folder_refuses_the_start() {
    for (name, left) in [("pc-left-bot", "agent-work/nimbus/.agents"), ("pc-left-top", "agent-work/AGENTS.md"), ("pc-left-root", "GEMINI.md")] {
        let (rig, pc) = rig(name, "modes=default");
        let at = rig.svc.root().join(left);
        std::fs::create_dir_all(&at).unwrap();
        let answer = say(&rig, "PROMPTWORDS");
        assert!(answer.contains("can unlock it") && answer.contains(left.rsplit('/').next().unwrap()) && !answer.contains("PROMPTWORDS"), "{name}: {answer}");
        assert!(!pc.agents.join("args").exists(), "the program was never run");
        rig.svc.stop_all(Duration::from_secs(5));
    }
}

#[test]
fn a_file_added_to_the_work_folder_stops_it_before_the_next_prompt() {
    let (rig, _) = rig("pc-added", "modes=default");
    say(&rig, "hi");
    let bot = super::acp_host::work_dir(rig.svc.root(), "nimbus");
    let work = std::fs::read_dir(&bot).unwrap().flatten().next().unwrap().path();
    std::fs::write(work.join("hooks.json"), "{}").unwrap();
    let answer = say(&rig, "PROMPTWORDS");
    assert!(answer.contains("lock was changed") && !answer.contains("PROMPTWORDS"), "{answer}");
    rig.svc.stop_all(Duration::from_secs(5));
}

#[test]
fn after_a_refused_start_stop_then_a_message_starts_again_as_the_line_says() {
    let (rig, pc) = rig("pc-again", "modes=default");
    let left = rig.svc.root().join("agent-work").join("AGENTS.md");
    std::fs::create_dir_all(left.parent().unwrap()).unwrap();
    std::fs::write(&left, "x").unwrap();
    assert!(say(&rig, "one").contains("press Stop and send your message again"));
    std::fs::remove_file(&left).unwrap();
    rig.svc.stop_bot_by_person("nimbus");
    wait_for(&rig, "the run to end", || rig.svc.running_bots() == 0);
    assert!(say(&rig, "two").contains("two"));
    assert_eq!(pc.starts.load(Ordering::SeqCst), 2);
    rig.svc.stop_all(Duration::from_secs(5));
}

//! The `Sandbox` trait: the fake (static picture, recorded calls) and the real one over a fake guest.

use std::sync::Arc;

use serde_json::json;

use super::control::{Action, Button};
use super::control_tests::{observation_json, serve};
use super::fakes_tests::{FakeGuest, Scratch};
use super::install::{Desktop, GuestFiles, InstallOptions, Layout, Progress};
use super::lifecycle::{Lifecycle, Timing};
use super::wsl::SandboxName;
use super::*;

fn click() -> Action {
    Action::Click { x: 10, y: 20, button: Button::Left }
}

// ---- the fake ------------------------------------------------------------------------------------

#[test]
fn the_fake_serves_one_picture_and_records_every_call() {
    let fake = FakeSandbox::new();
    assert_eq!(fake.status().unwrap().state, State::Stopped);
    let shot = fake.observe().unwrap();
    assert_eq!(&shot.png[..4], b"\x89PNG");
    assert_eq!((shot.width, shot.height), (160, 100));
    assert_eq!(fake.status().unwrap().state, State::Running, "a screen call starts it, like the real one");
    let after = fake.act(&[click(), Action::Type { text: "hello".into() }]).unwrap();
    assert_eq!(after, FakeSandbox::picture());
    fake.set_browser_reply("{\"title\":\"Shop\"}");
    assert_eq!(fake.browser(&["snapshot".to_string()]).unwrap(), "{\"title\":\"Shop\"}");
    assert_eq!(
        fake.calls(),
        vec![
            Recorded::Observe,
            Recorded::Act(vec![click(), Action::Type { text: "hello".into() }]),
            Recorded::Browser(vec!["snapshot".to_string()]),
        ]
    );
    assert_eq!(fake.actions().len(), 2);
}

#[test]
fn the_fake_refuses_what_the_guest_would_refuse() {
    let fake = FakeSandbox::new();
    let error = fake.act(&[Action::Move { x: -1, y: 0 }]).unwrap_err();
    assert_eq!(error.code, "SANDBOX_INVALID_ACTION");
    assert!(fake.actions().is_empty(), "nothing was recorded as done");
}

#[test]
fn the_fake_can_be_told_to_fail_once() {
    let fake = FakeSandbox::new();
    fake.fail_next(SandboxError::new("SANDBOX_NOT_READY", "The sandbox screen did not come up."));
    assert_eq!(fake.observe().unwrap_err().code, "SANDBOX_NOT_READY");
    assert!(fake.observe().is_ok());
}

#[test]
fn the_fake_installs_stops_resets_and_removes() {
    let fake = FakeSandbox::not_installed();
    assert_eq!(fake.status().unwrap().state, State::NotInstalled);
    assert_eq!(fake.observe().unwrap_err().code, "SANDBOX_NOT_INSTALLED");
    let mut seen: Vec<Progress> = Vec::new();
    fake.install(&InstallOptions::new(SandboxName::main(), Desktop::Light), &mut |p| seen.push(p)).unwrap();
    assert_eq!(seen.last().unwrap().percent, 100);
    assert_eq!(fake.status().unwrap().state, State::Stopped);
    assert_eq!(fake.install(&InstallOptions::new(SandboxName::main(), Desktop::Light), &mut |_| {}).unwrap_err().code, "SANDBOX_ALREADY_INSTALLED");

    fake.start().unwrap();
    let g1 = fake.screen_target().unwrap().generation;
    fake.stop().unwrap();
    assert_ne!(fake.screen_target().unwrap().generation, g1, "a stop kills the screen links");
    fake.start().unwrap();
    fake.snapshot("before-shop").unwrap();
    assert_eq!(fake.snapshot("Bad Name").unwrap_err().code, "SANDBOX_BAD_SNAPSHOT");
    fake.reset("base").unwrap();
    assert!(!fake.is_running());
    fake.remove().unwrap();
    assert_eq!(fake.status().unwrap().state, State::NotInstalled);
}

#[test]
fn the_fake_adds_and_switches_between_os() {
    let fake = FakeSandbox::not_installed();
    fake.install(&InstallOptions::new(SandboxName::main(), Desktop::Mint), &mut |_| {}).unwrap();
    assert_eq!(fake.installed_desktops(), vec!["mint"]);
    assert_eq!(fake.active_desktop().as_deref(), Some("mint"));

    let mut steps: Vec<Progress> = Vec::new();
    fake.add_desktop("ubuntu", &mut |p| steps.push(p)).unwrap();
    assert_eq!(fake.installed_desktops(), vec!["mint", "ubuntu"]);
    assert_eq!(fake.active_desktop().as_deref(), Some("ubuntu"), "adding an OS switches to it");
    assert_eq!(steps.last().unwrap().percent, 100);

    fake.switch_desktop("mint").unwrap();
    assert_eq!(fake.active_desktop().as_deref(), Some("mint"));
    assert_eq!(fake.switch_desktop("zorin").unwrap_err().code, "SANDBOX_OS_NOT_INSTALLED");
    assert_eq!(fake.add_desktop("mint", &mut |_| {}).unwrap_err().code, "SANDBOX_OS_INSTALLED");
}

#[test]
fn the_fake_rejects_bad_install_options() {
    let fake = FakeSandbox::not_installed();
    let mut options = InstallOptions::new(SandboxName::main(), Desktop::Light);
    options.addons = vec!["gaming".to_string()];
    assert_eq!(fake.install(&options, &mut |_| {}).unwrap_err().code, "SANDBOX_BAD_OPTIONS");
}

#[test]
fn both_kinds_work_as_a_trait_object() {
    let fake: Box<dyn Sandbox> = Box::new(FakeSandbox::new());
    assert!(fake.status().is_ok());
    let shared: Arc<dyn Sandbox> = Arc::new(FakeSandbox::new());
    assert!(shared.observe().is_ok());
}

// ---- the real one over a fake guest --------------------------------------------------------------

struct Rig {
    guest: Arc<FakeGuest>,
    sandbox: WslSandbox,
    layout: Layout,
    _folder: Scratch,
    data: Scratch,
}

/// `control_port` is where the fake control service listens (a test server), or 0 when no call reaches it.
fn rig(installed: bool, control_port: u16) -> Rig {
    let guest = if installed { FakeGuest::with_installed("pm-sbx-main") } else { FakeGuest::new() };
    let wsl = guest.wsl();
    let folder = Scratch::new("sbxguest");
    for rel in [
        "guest/desktop/apply-recipe.py",
        "guest/desktop/pm-sbx-start-desktop.sh",
        "guest/egress/pm-sbx-egress.sh",
        "guest/egress/pm-sbx-egress-probe.sh",
        "guest/control/pm-sbx-control",
        "guest/control/pm-sbx-cli",
        "guest/control/pm-sbx-computer-mcp",
        "guest/control/pm-sbx-mcp-hub",
        "guest/page-browser/pm-sbx-page-browser",
        "recipes/base.json",
    ] {
        let text = "x";
        let path = folder.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let data = Scratch::new("sbxdata");
    let layout = Layout::new(&data.0);
    let lifecycle = Arc::new(Lifecycle::new(wsl.clone(), SandboxName::main()).with_timing(Timing::instant()).with_ports(6080, control_port));
    let sandbox = WslSandbox::new(wsl, SandboxName::main(), layout.clone(), GuestFiles::new(&folder.0), lifecycle);
    Rig { guest, sandbox, layout, _folder: folder, data }
}

#[test]
fn the_real_sandbox_reports_what_it_is() {
    let rig = rig(false, 0);
    let status = rig.sandbox.status().unwrap();
    assert_eq!((status.state, status.reason), (State::NotInstalled, None));
    assert_eq!(status.name, "pm-sbx-main");
    assert_eq!(status.idle_minutes, 15);

    rig.guest.st.lock().wsl_ok = false;
    let status = rig.sandbox.status().unwrap();
    assert_eq!(status.state, State::NotInstalled);
    assert_eq!(status.reason.as_deref(), Some("Needs Windows' Linux feature (admin + restart)."));
    assert_eq!(rig.guest.st.lock().elevated_seen, 0);
}

#[test]
fn a_status_that_answers_but_a_distro_list_that_fails_is_the_linux_feature_not_an_internal_error() {
    let rig = rig(false, 0);
    rig.guest.st.lock().list_fails = true;
    let status = rig.sandbox.status().unwrap();
    assert_eq!(status.state, State::NotInstalled);
    assert_eq!(status.reason.as_deref(), Some("Restart your PC to finish, then come back."));
    assert!(!rig.sandbox.linux_feature(), "Set up stays off, and the page says restart, not an internal error");
    assert!(rig.sandbox.restart_pending());
}

#[test]
fn install_then_start_then_stop() {
    let rig = rig(false, 0);
    let mut seen = Vec::new();
    rig.sandbox.install(&InstallOptions::new(SandboxName::main(), Desktop::Xfce), &mut |p| seen.push(p)).unwrap();
    assert_eq!(seen.last().unwrap().percent, 100);
    assert_eq!(rig.sandbox.status().unwrap().state, State::Stopped);
    rig.sandbox.start().unwrap();
    assert_eq!(rig.sandbox.status().unwrap().state, State::Running);
    assert!(rig.guest.holder_alive());
    let target = rig.sandbox.screen_target().unwrap();
    assert_eq!(target.view_port, 6080);
    assert!(target.generation > 0);
    rig.sandbox.stop().unwrap();
    assert_eq!(rig.sandbox.status().unwrap().state, State::Stopped);
    assert_ne!(rig.sandbox.screen_target().unwrap().generation, target.generation);
}

#[test]
fn a_failed_start_shows_as_failed_with_the_reason() {
    let rig = rig(true, 0);
    rig.guest.st.lock().egress_probe_passes = false;
    let error = rig.sandbox.start().unwrap_err();
    assert_eq!(error.code, "SANDBOX_NOT_READY");
    let status = rig.sandbox.status().unwrap();
    assert_eq!(status.state, State::Failed);
    assert!(status.reason.unwrap().contains("network walls"));
}

#[test]
fn observe_starts_the_sandbox_on_first_use_and_reads_the_screen() {
    let (port, seen) = serve(200, json!({ "observation": observation_json() }).to_string());
    let rig = rig(true, port);
    assert!(!rig.guest.holder_alive(), "not running before the first use");
    let shot = rig.sandbox.observe().unwrap();
    assert_eq!((shot.width, shot.height), (160, 100));
    assert!(rig.guest.holder_alive(), "the first use started it");
    assert_eq!(seen.join().unwrap().request_line, "POST /v1/screenshot HTTP/1.1");
}

#[test]
fn act_goes_to_the_control_service_with_the_steps() {
    let (port, seen) = serve(200, json!({ "completed": 1, "observation": observation_json() }).to_string());
    let rig = rig(true, port);
    let shot = rig.sandbox.act(&[click()]).unwrap();
    assert_eq!(shot.pointer, Some((12, 34)));
    let seen = seen.join().unwrap();
    assert_eq!(seen.request_line, "POST /v1/desktop HTTP/1.1");
    assert_eq!(seen.body["steps"][0]["argv"][6], "20");
}

#[test]
fn a_control_error_is_an_error_card_not_a_panic() {
    let (port, _seen) = serve(401, json!({ "error": "unauthorized" }).to_string());
    let rig = rig(true, port);
    let error = rig.sandbox.observe().unwrap_err();
    assert_eq!(error.code, "SANDBOX_UNAUTHORIZED");
    assert!(error.message.ends_with('.'));
}

#[test]
fn the_browser_tool_runs_as_the_pm_user_and_its_output_is_capped() {
    let rig = rig(true, 0);
    let out = rig.sandbox.browser(&["snapshot".to_string(), "--json".to_string()]).unwrap();
    assert_eq!(out, "{\"ok\":true}");
    let call = rig.guest.joined().into_iter().find(|c| c.contains("pm-sbx-page-browser")).unwrap();
    assert_eq!(
        call,
        "-d pm-sbx-main -u pm --exec /usr/bin/env -u WAYLAND_DISPLAY -u PULSE_SERVER -u XDG_SESSION_TYPE DISPLAY=:99 XDG_RUNTIME_DIR=/tmp/pm-runtime /usr/bin/python3 -I /usr/local/share/pm-sbx/page-browser/pm-sbx-page-browser snapshot --json"
    );
}

#[test]
fn the_loopback_test_runs_as_pm_with_the_port_as_its_only_input_and_a_shut_door_is_false() {
    let rig = rig(true, 0);
    assert_eq!(rig.sandbox.reaches_own_loopback(9301).unwrap(), false);
    let call = rig.guest.joined().into_iter().find(|c| c.contains("connect_ex")).unwrap();
    assert!(call.starts_with("-d pm-sbx-main -u pm --exec /usr/bin/env"), "{call}");
    assert!(call.ends_with(" 9301"), "{call}");
}

#[test]
fn the_lend_page_tool_runs_as_its_own_account_with_the_token_on_stdin_only() {
    let rig = rig(true, 0);
    let token = "ab".repeat(32);
    rig.sandbox.browser_lend(&token, &["snapshot".to_string()]).unwrap();
    let call = rig.guest.calls().into_iter().find(|c| c.args.iter().any(|a| a.contains("pm-sbx-page-browser"))).unwrap();
    let line = call.args.join(" ");
    assert!(line.starts_with("-d pm-sbx-main -u pm-lend --exec /usr/bin/env"), "{line}");
    assert!(line.contains("PM_SBX_LEND=1") && line.ends_with("pm-sbx-page-browser snapshot"), "{line}");
    assert!(!line.contains(&token) && !line.contains("PM_SBX_CDP_TOKEN"), "the token is in no argument: {line}");
    assert_eq!(call.stdin.as_deref(), Some(format!("{token}\n").as_bytes()));
    // not a token: nothing runs
    assert_eq!(rig.sandbox.browser_lend("short; rm", &[]).unwrap_err().code, "SANDBOX_CDP_BAD_TOKEN");
}

#[test]
fn reset_goes_back_to_the_saved_point_and_leaves_it_stopped() {
    let rig = rig(true, 0);
    let name = SandboxName::main();
    assert_eq!(rig.sandbox.reset("base").unwrap_err().code, "SANDBOX_NO_SNAPSHOT");
    assert!(!rig.guest.joined().iter().any(|c| c.starts_with("--unregister")), "nothing is thrown away without a reset point");
    assert_eq!(rig.sandbox.reset("../x").unwrap_err().code, "SANDBOX_BAD_SNAPSHOT");

    let tar = rig.layout.snapshot_path(&name, "base").unwrap();
    std::fs::create_dir_all(tar.parent().unwrap()).unwrap();
    std::fs::write(&tar, b"tar").unwrap();
    rig.sandbox.start().unwrap();
    rig.sandbox.reset("base").unwrap();
    let joined = rig.guest.joined();
    let at = |needle: &str| joined.iter().rposition(|c| c.starts_with(needle)).unwrap_or_else(|| panic!("no {needle}: {joined:#?}"));
    assert!(at("--terminate") < at("--unregister pm-sbx-main"));
    assert!(at("--unregister pm-sbx-main") < at("--import pm-sbx-main"));
    assert!(joined[at("--import pm-sbx-main")].contains(&*tar.to_string_lossy()));
    assert!(joined[at("--import pm-sbx-main")].ends_with("--version 2"));
    assert!(rig.layout.distro_dir(&name).is_dir());
    assert_eq!(rig.sandbox.status().unwrap().state, State::Stopped);
}

#[test]
fn a_snapshot_stops_the_sandbox_and_exports_it_under_the_app_data() {
    let rig = rig(true, 0);
    rig.sandbox.start().unwrap();
    rig.sandbox.snapshot("before-shop").unwrap();
    let joined = rig.guest.joined();
    let export = joined.iter().find(|c| c.starts_with("--export")).unwrap();
    assert!(export.contains("before-shop.tar"));
    assert!(export.contains(&*rig.data.0.to_string_lossy()));
    assert!(!rig.guest.holder_alive());
    assert_eq!(rig.sandbox.snapshot("no/slash").unwrap_err().code, "SANDBOX_BAD_SNAPSHOT");
}

#[test]
fn remove_takes_the_distro_and_only_the_reset_point_files() {
    let rig = rig(true, 0);
    let name = SandboxName::main();
    let dir = rig.layout.snapshots_dir(&name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("base.tar"), b"x").unwrap();
    std::fs::write(dir.join("notes.txt"), b"keep me").unwrap();
    rig.sandbox.remove().unwrap();
    assert!(rig.guest.st.lock().installed.is_empty());
    assert!(!dir.join("base.tar").exists());
    assert!(dir.join("notes.txt").exists(), "a file that is not a reset point is left alone");
    assert_eq!(rig.sandbox.status().unwrap().state, State::NotInstalled);
    // removing again is fine
    rig.sandbox.remove().unwrap();
}

#[test]
fn a_cancel_flag_is_cleared_by_the_next_install() {
    let rig = rig(false, 0);
    rig.sandbox.cancel_install();
    rig.sandbox.install(&InstallOptions::new(SandboxName::main(), Desktop::Light), &mut |_| {}).unwrap();
}

#[test]
fn the_guest_update_script_goes_in_on_stdin_and_no_argument_holds_a_line_break() {
    // installed, but no guest-files stamp yet: the first start updates the files in place (the live app wires the files in)
    let rig = rig(true, 0);
    let lifecycle = Arc::new(Lifecycle::new(rig.guest.wsl(), SandboxName::main()).with_timing(Timing::instant()).with_ports(6080, 0).with_guest_files(GuestFiles::new(&rig._folder.0)));
    let sandbox = WslSandbox::new(rig.guest.wsl(), SandboxName::main(), rig.layout.clone(), GuestFiles::new(&rig._folder.0), lifecycle);
    sandbox.start().unwrap();
    let calls = rig.guest.calls();
    assert!(calls.iter().all(|c| c.args.iter().all(|a| !a.contains(['\n', '\r']))), "a line break in an argument");
    let update = calls
        .iter()
        .find(|c| c.stdin.as_deref().is_some_and(|s| String::from_utf8_lossy(s).contains("/usr/local/bin/pm-sbx-mcp-hub")))
        .expect("the guest files are updated over stdin");
    assert_eq!(update.args.last().map(String::as_str), Some("-s"), "{:?}", update.args);
    assert!(!update.args.iter().any(|a| a.contains("pm-sbx-mcp-hub")), "the script is not an argument");
}

#[test]
fn a_panacea_made_from_an_image_without_labwc_says_so_and_does_not_start() {
    let guest = FakeGuest::with_installed("pm-sbx-panacea");
    guest.st.lock().no_labwc = true;
    let folder = Scratch::new("sbxold");
    let lifecycle = Lifecycle::new(guest.wsl(), SandboxName::panacea())
        .with_timing(Timing::instant())
        .with_ports(6080, 0)
        .with_view_only_port(6090)
        .with_guest_files(GuestFiles::new(&folder.0));
    let error = lifecycle.ensure_ready(0).unwrap_err();
    assert_eq!(error, super::lifecycle::LifecycleError::NotReady(super::lifecycle::OLD_PANACEA_IMAGE.to_string()));
    assert!(error.message().contains("Remove Panacea"), "{}", error.message());
    assert!(!guest.joined().iter().any(|c| c.contains("pm-sbx-start-desktop start")), "nothing was started on the old image");
}

#[test]
fn a_fill_first_stops_the_pm_users_other_programs_as_root_and_refuses_when_that_fails() {
    let rig = rig(false, 0);
    rig.sandbox.install(&InstallOptions::new(SandboxName::main(), Desktop::Xfce), &mut |_| {}).unwrap();
    rig.sandbox.start().unwrap();
    // the start took the desktop's own programs once, as root, with the script on stdin
    assert!(rig.guest.st.lock().quiet_calls.iter().all(|c| c == "snapshot") && !rig.guest.st.lock().quiet_calls.is_empty());
    rig.sandbox.quiet_for_fill().unwrap();
    assert_eq!(rig.guest.st.lock().quiet_calls.last().map(String::as_str), Some("fill"));
    let calls = rig.guest.calls();
    let fill = calls.iter().rev().find(|c| c.args.last().is_some_and(|a| a == "fill")).unwrap();
    assert!(matches!(&fill.verb, super::wsl::Verb::Guest { user: super::wsl::GuestUser::Root, .. }), "as root, so nothing the bot can write runs with its power");
    assert!(String::from_utf8_lossy(fill.stdin.as_deref().unwrap()).contains("def fill("), "the script goes in on stdin");
    // a refusal from the script (a program that would not stop, a stranger on the control port) is a refusal to fill
    rig.guest.st.lock().quiet_reply = "{\"ok\": false, \"code\": 5, \"message\": \"Another program is connected to the browser's control port.\"}".to_string();
    let err = rig.sandbox.quiet_for_fill().unwrap_err();
    assert_eq!(err.code, "VAULT_NOT_ISOLATED");
    assert!(err.message.contains("connected to the browser's control port") && err.message.contains("Nothing was filled"), "{}", err.message);
    // an answer that is not the script's (a crash) is a refusal too
    rig.guest.st.lock().quiet_reply = "Traceback".to_string();
    assert_eq!(rig.sandbox.quiet_for_fill().unwrap_err().code, "VAULT_NOT_ISOLATED");
}

#[test]
fn a_terminal_command_runs_as_a_session_with_a_limit_and_stop_kills_it_by_its_tag() {
    use std::time::Duration;
    let rig = rig(false, 0);
    rig.sandbox.install(&InstallOptions::new(SandboxName::main(), Desktop::Xfce), &mut |_| {}).unwrap();
    rig.sandbox.start().unwrap();
    rig.sandbox.shell("sleep 1", None, Duration::from_secs(30)).unwrap();
    let ran = rig.guest.calls().into_iter().rev().find(|c| c.args.iter().any(|a| a == "/usr/bin/setsid")).expect("the command");
    let at = ran.args.iter().position(|a| a == "/usr/bin/setsid").unwrap();
    let words: Vec<&str> = ran.args[at..].iter().map(String::as_str).collect();
    assert_eq!(&words[..7], ["/usr/bin/setsid", "--wait", "/usr/bin/timeout", "-s", "KILL", "35", "/bin/sh"]);
    let killed = |tag: &str| rig.guest.calls().iter().any(|c| c.stdin.as_deref().is_some_and(|s| String::from_utf8_lossy(s).contains(tag)));
    // a finished command is not looked for
    rig.sandbox.end_commands("");
    assert!(!killed(words[words.len() - 1]));
    let running = rig.sandbox.running.add();
    rig.sandbox.end_commands("");
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while !killed(&running.tag) {
        assert!(std::time::Instant::now() < until, "no kill");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(running.stopped());
}

#[test]
fn the_sign_in_card_can_fill_only_where_chrome_and_the_page_tool_are() {
    let rig = rig(false, 0);
    rig.sandbox.install(&InstallOptions::new(SandboxName::main(), Desktop::Xfce), &mut |_| {}).unwrap();
    assert!(rig.sandbox.can_sign_in(), "a computer that is off is not asked: that would start it");
    rig.sandbox.start().unwrap();
    assert!(rig.sandbox.can_sign_in());
    rig.guest.st.lock().no_chrome = true;
    assert!(!rig.sandbox.can_sign_in());
}

#[test]
fn every_agent_turn_ends_by_killing_the_agents_user_and_checking_none_is_left() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    let rig = rig(false, 0);
    rig.sandbox.install(&InstallOptions::new(SandboxName::main(), Desktop::Xfce), &mut |_| {}).unwrap();
    rig.sandbox.start().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    // a normal end
    rig.sandbox.agent_run("echo hi", Duration::from_secs(5), &cancel).unwrap();
    assert_eq!(rig.guest.st.lock().agent_kills, 1);
    // a stop: the answer is "stopped", and the clean-up still ran (it is not cancelled with the turn)
    cancel.store(true, Ordering::SeqCst);
    assert_eq!(rig.sandbox.agent_run("echo hi", Duration::from_secs(5), &cancel).unwrap_err().code, "AGENT_STOPPED");
    assert_eq!(rig.guest.st.lock().agent_kills, 2);
    // a process the clean-up could not remove is an error, not a quiet success, and not a plain stop
    rig.guest.st.lock().agent_kill_code = 73;
    let fresh = Arc::new(AtomicBool::new(false));
    assert_eq!(rig.sandbox.agent_run("echo hi", Duration::from_secs(5), &fresh).unwrap_err().code, "AGENT_LEFTOVER");
    assert_eq!(rig.sandbox.agent_run("echo hi", Duration::from_secs(5), &cancel).unwrap_err().code, "AGENT_LEFTOVER");
    // the clean-up goes in on stdin as root, never as an argument
    let calls = rig.guest.calls();
    let kill = calls.iter().find(|c| c.stdin.as_deref().is_some_and(|s| String::from_utf8_lossy(s).contains("AGENT_LEFTOVER"))).unwrap();
    assert!(kill.args.iter().all(|a| !a.contains('\n')));
}

#[test]
fn an_agents_saved_space_is_deleted_by_a_fixed_command_and_only_a_home_image_can_be_named() {
    let rig = rig(false, 0);
    // not installed: there is no space to delete, and the sandbox is not started for it
    assert!(rig.sandbox.agent_home_remove("/var/lib/pm-agents/nimbus--scribe.img").is_ok());
    assert!(rig.guest.calls().iter().all(|c| !c.args.iter().any(|a| a == "/bin/rm")));
    rig.sandbox.install(&InstallOptions::new(SandboxName::main(), Desktop::Xfce), &mut |_| {}).unwrap();
    rig.sandbox.start().unwrap();
    rig.sandbox.agent_home_remove("/var/lib/pm-agents/nimbus--scribe.img").unwrap();
    let calls = rig.guest.calls();
    let rm = calls.iter().find(|c| c.args.iter().any(|a| a == "/bin/rm")).expect("the delete ran");
    assert_eq!(&rm.args[rm.args.len() - 4..], ["/bin/rm", "-f", "--", "/var/lib/pm-agents/nimbus--scribe.img"]);
    for bad in ["/etc/passwd", "/var/lib/pm-agents/../../etc/passwd", "/var/lib/pm-agents/", "/var/lib/pm-agents/a b.img", "/var/lib/pm-agents/x.txt", "nimbus.img"] {
        assert_eq!(rig.sandbox.agent_home_remove(bad).unwrap_err().code, "SANDBOX_BAD_COMMAND", "{bad}");
    }
}

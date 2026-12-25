//! The one door to wsl.exe: the name allowlist, the refused flags, the call shapes, UTF-16 decoding, the
//! list parser, and the consent for the one elevated call. No wsl.exe runs: a fake guest takes the calls.

use std::path::Path;
use std::sync::Arc;

use super::fakes_tests::{FakeGuest, Scratch};
use super::wsl::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| a.to_string()).collect()
}

fn name(n: &str) -> SandboxName {
    SandboxName::new(n).unwrap()
}

#[test]
fn only_our_names_are_valid() {
    for good in ["pm-sbx-main", "pm-sbx-e2e", "pm-sbx-a", "pm-sbx-0-9-a", &format!("pm-sbx-{}", "a".repeat(40))] {
        assert!(valid_name(good), "{good}");
    }
    let too_long = format!("pm-sbx-{}", "a".repeat(41));
    for bad in [
        "", "Ubuntu", "Ubuntu-24.04", "pm-sbx-", "pm-sbx", "pm-sbx-Main", "pm-sbx-a b", "pm-sbx-a_b", "pm-sbx-a;b", "pm-sbx-a\n",
        "pm-sbx-é", "xpm-sbx-main", " pm-sbx-main", "pm-sbx-main ", "PM-SBX-main", &too_long,
    ] {
        assert!(!valid_name(bad), "{bad:?}");
        assert!(SandboxName::new(bad).is_err());
    }
}

#[test]
fn the_gate_refuses_what_would_touch_the_persons_other_distros_or_wsl_itself() {
    let refused = [
        vec!["--shutdown"],
        vec!["--list", "--verbose", "--shutdown"],
        vec!["--shutdown", "pm-sbx-main"],
        vec!["--set-default", "pm-sbx-main"],
        vec!["-s", "pm-sbx-main"],
        vec!["--update"],
        vec!["--manage", "pm-sbx-main", "--move", "D:\\x"],
        vec!["--mount", "\\\\.\\PHYSICALDRIVE1"],
        vec!["--unregister", "Ubuntu"],
        vec!["--unregister", "pm-sbx-"],
        vec!["--terminate", "Ubuntu-24.04"],
        vec!["-t", "docker-desktop"],
        vec!["--terminate"],
        vec!["--unregister", "pm-sbx-main", "Ubuntu"],
        vec!["-d", "Ubuntu", "--exec", "/bin/true"],
        vec!["-d", "pm-sbx-main", "-u", "founder", "--exec", "/bin/true"],
        vec!["-d", "pm-sbx-main", "--exec", "bin/true"],
        vec!["-d", "pm-sbx-main", "--exec"],
        vec!["-d", "pm-sbx-main"],
        vec!["-d", "pm-sbx-main", "-u", "root", "--exec", "/bin/echo", "--shutdown"],
        vec!["-d", "pm-sbx-main", "-u", "root", "--exec", "/bin/echo", "--manage"],
        vec!["--import", "Ubuntu", "D:\\x", "D:\\y.tar"],
        vec!["--import", "pm-sbx-main", "--shutdown", "D:\\y.tar"],
        vec!["--import", "pm-sbx-main", "-x", "D:\\y.tar"],
        vec!["--import-in-place", "pm-sbx-main", "D:\\x.vhdx"],
        vec!["--export", "Ubuntu", "D:\\y.tar"],
        vec!["--install", "Debian", "--name", "pm-sbx-main", "--location", "D:\\x", "--no-launch"],
        vec!["--install", "Ubuntu-24.04", "--name", "Ubuntu", "--location", "D:\\x", "--no-launch"],
        vec!["--install", "Ubuntu-24.04"],
        vec!["--install"],
        vec!["--list", "--all"],
        vec!["--status", "--extra"],
        vec!["--unknown"],
        vec!["--distribution", "pm-sbx-main", "--system", "--exec", "/bin/true"],
        vec![],
    ];
    for case in refused {
        let call = args(&case);
        assert!(check_args(&call).is_err(), "{case:?} must be refused");
    }
}

#[test]
fn an_argument_with_a_control_character_is_refused() {
    // NUL, line breaks, escape, bell, tab and DEL: none may reach wsl.exe's argv
    for bad in ["pm-sbx-main\0", "pm\nsbx", "pm\rsbx", "\u{1b}[31mpm", "pm\u{7}", "pm\tsbx", "pm\u{7f}"] {
        let call = args(&["-d", bad, "--exec", "/bin/true"]);
        assert!(matches!(check_args(&call), Err(WslError::Refused(_))), "{bad:?} must be refused");
        let in_program = args(&["-d", "pm-sbx-main", "--exec", "/bin/echo", bad]);
        assert!(matches!(check_args(&in_program), Err(WslError::Refused(_))), "{bad:?} in the program's argv must be refused");
    }
}

#[test]
fn the_gate_accepts_the_calls_the_sandbox_makes() {
    let n = name("pm-sbx-main");
    let cases: Vec<(Vec<&str>, Verb)> = vec![
        (vec!["--list", "--verbose"], Verb::List),
        (vec!["-l", "-v"], Verb::List),
        (vec!["--list", "--running", "--quiet"], Verb::List),
        (vec!["--status"], Verb::Status),
        (vec!["--install", "--no-distribution"], Verb::EnableFeature),
        (
            vec!["--install", "Ubuntu-24.04", "--name", "pm-sbx-main", "--location", "D:\\a b\\pm-sbx-main", "--no-launch"],
            Verb::Install(n.clone()),
        ),
        (vec!["--import", "pm-sbx-main", "D:\\x", "D:\\y.tar", "--version", "2"], Verb::Import(n.clone())),
        (vec!["--export", "pm-sbx-main", "D:\\y.tar"], Verb::Export(n.clone())),
        (vec!["--unregister", "pm-sbx-main"], Verb::Unregister(n.clone())),
        (vec!["--terminate", "pm-sbx-main"], Verb::Terminate(n.clone())),
        (vec!["-t", "pm-sbx-main"], Verb::Terminate(n.clone())),
        (
            [vec!["-d", "pm-sbx-main", "-u", "pm", "--exec"], PM_ENV.to_vec(), vec!["/usr/bin/id"]].concat(),
            Verb::Guest { name: n.clone(), user: GuestUser::Pm },
        ),
        (vec!["-d", "pm-sbx-main", "--exec", "/bin/sh", "-s"], Verb::Guest { name: n.clone(), user: GuestUser::Root }),
        (
            vec!["--distribution", "pm-sbx-main", "--user", "root", "--exec", "/bin/tar", "-x", "-f", "-"],
            Verb::Guest { name: n, user: GuestUser::Root },
        ),
    ];
    for (case, verb) in cases {
        assert_eq!(check_args(&args(&case)).unwrap(), verb, "{case:?}");
    }
}

#[test]
fn a_call_as_pm_always_carries_the_sandbox_display_and_drops_the_wslg_variables() {
    // the env prefix is the contract: `wsl -u pm` injects WAYLAND_DISPLAY and PULSE_SERVER
    let joined = PM_ENV.join(" ");
    assert!(joined.contains("-u WAYLAND_DISPLAY") && joined.contains("-u PULSE_SERVER"), "{joined}");
    assert!(PM_ENV.contains(&"DISPLAY=:99") && PM_ENV.contains(&"XDG_RUNTIME_DIR=/tmp/pm-runtime"), "{joined}");
    // missing, or cut short, is refused by the gate
    for bad in [
        vec!["-d", "pm-sbx-main", "-u", "pm", "--exec", "/usr/bin/id"],
        vec!["-d", "pm-sbx-main", "-u", "pm", "--exec", "/usr/bin/env", "DISPLAY=:99", "/usr/bin/id"],
    ] {
        assert!(matches!(check_args(&args(&bad)), Err(WslError::Refused(_))), "{bad:?}");
    }
    let mut short = vec!["-d", "pm-sbx-main", "-u", "pm", "--exec"];
    short.extend_from_slice(PM_ENV);
    assert!(check_args(&args(&short)).is_err(), "the env prefix with no program behind it is not a call");
    // root calls are not wrapped
    assert!(check_args(&args(&["-d", "pm-sbx-main", "-u", "root", "--exec", "/usr/bin/id"])).is_ok());
    // Wsl::exec as pm adds the prefix by itself
    let guest = FakeGuest::with_installed("pm-sbx-main");
    let wsl = guest.wsl();
    wsl.exec(&name("pm-sbx-main"), GuestUser::Pm, &["/bin/mkdir", "-p", "/tmp/x"], None, SHORT).unwrap();
    let call = guest.joined().pop().unwrap();
    assert!(call.starts_with("-d pm-sbx-main -u pm --exec /usr/bin/env -u WAYLAND_DISPLAY -u PULSE_SERVER"), "{call}");
    assert!(call.ends_with("DISPLAY=:99 XDG_RUNTIME_DIR=/tmp/pm-runtime /bin/mkdir -p /tmp/x"), "{call}");
}

#[test]
fn a_call_as_the_lend_account_carries_the_same_prefix_and_no_other_account_exists() {
    let ok = [vec!["-d", "pm-sbx-main", "-u", "pm-lend", "--exec"], PM_ENV.to_vec(), vec!["/usr/bin/id"]].concat();
    assert_eq!(check_args(&args(&ok)).unwrap(), Verb::Guest { name: name("pm-sbx-main"), user: GuestUser::Lend });
    assert!(matches!(check_args(&args(&["-d", "pm-sbx-main", "-u", "pm-lend", "--exec", "/usr/bin/id"])), Err(WslError::Refused(_))), "no prefix, no call");
    assert!(matches!(check_args(&args(&["-d", "pm-sbx-main", "-u", "nobody", "--exec", "/usr/bin/id"])), Err(WslError::Refused(_))));
    let guest = FakeGuest::with_installed("pm-sbx-main");
    guest.wsl().exec(&name("pm-sbx-main"), GuestUser::Lend, &["/bin/mkdir", "-p", "/tmp/x"], None, SHORT).unwrap();
    assert!(guest.joined().pop().unwrap().starts_with("-d pm-sbx-main -u pm-lend --exec /usr/bin/env -u WAYLAND_DISPLAY"));
}

#[test]
fn a_refused_call_never_reaches_the_runner() {
    let guest = FakeGuest::with_installed("pm-sbx-main");
    let wsl = guest.wsl();
    assert!(matches!(run(wsl.runner(), Call::new(&["--shutdown"])), Err(WslError::Refused(_))));
    assert!(matches!(run(wsl.runner(), Call::new(&["--terminate", "Ubuntu"])), Err(WslError::Refused(_))));
    assert!(wsl.terminate(&name("pm-sbx-main")).is_ok());
    assert_eq!(guest.joined(), vec!["--terminate pm-sbx-main".to_string()], "only the allowed call arrived");
}

#[test]
fn only_a_call_into_the_distro_takes_stdin_or_stays_running() {
    let guest = FakeGuest::with_installed("pm-sbx-main");
    let runner = guest.wsl();
    let with_stdin = Call::new(&["--list", "--verbose"]).stdin(b"x".to_vec());
    assert!(matches!(run(runner.runner(), with_stdin), Err(WslError::Refused(_))));
    assert!(matches!(spawn_holder(runner.runner(), Call::new(&["--list", "--verbose"])), Err(WslError::Refused(_))));
    let huge = Call::new(&["-d", "pm-sbx-main", "--exec", "/bin/cat"]).stdin(vec![0u8; STDIN_CAP + 1]);
    assert!(matches!(run(runner.runner(), huge), Err(WslError::Refused(_))));
    assert!(guest.calls().is_empty());
}

#[test]
fn control_characters_in_an_argument_are_refused() {
    for bad in ["pm-sbx-main\n--shutdown", "pm-sbx-main\0", "pm-sbx-main\r"] {
        assert!(check_args(&args(&["--terminate", bad])).is_err());
    }
    assert!(check_args(&args(&["--import", "pm-sbx-main", "D:\\x\ny", "D:\\y.tar"])).is_err());
    assert!(check_args(&args(&["--import", "pm-sbx-main", "", "D:\\y.tar"])).is_err());
}

#[test]
fn the_feature_install_needs_the_persons_button() {
    let guest = FakeGuest::new();
    let wsl = guest.wsl();
    // Asking for it without a consent is refused and nothing runs.
    let plain = run(wsl.runner(), Call::new(&["--install", "--no-distribution"]));
    assert!(matches!(plain, Err(WslError::Refused(_))));
    assert!(guest.calls().is_empty());
    // With the consent it runs elevated, and exit 3010 means "restart Windows".
    let result = wsl.enable_windows_feature(Consent::the_person_pressed_the_button()).unwrap();
    assert!(result.restart_needed);
    assert_eq!(guest.st.lock().elevated_seen, 1);
    // No other kind of call is ever elevated.
    wsl.is_available();
    wsl.list().unwrap();
    assert_eq!(guest.st.lock().elevated_seen, 1);
}

#[test]
fn output_is_read_as_utf16_or_utf8() {
    let utf16_bom: Vec<u8> = [0xFF, 0xFE].into_iter().chain("pm-sbx-main\r\n".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
    assert_eq!(decode_text(&utf16_bom), "pm-sbx-main\n");
    let utf16_plain: Vec<u8> = "Running".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    assert_eq!(decode_text(&utf16_plain), "Running");
    assert_eq!(decode_text("hello\r\nwörld".as_bytes()), "hello\nwörld");
    assert_eq!(decode_text(b""), "");
    assert_eq!(decode_text(b"a"), "a");
    // a UTF-8 line from inside the distro that merely has a few NULs is not taken for UTF-16
    assert_eq!(decode_text(b"abcdefgh\0"), "abcdefgh\0");
}

#[test]
fn the_list_is_parsed_from_wsl_l_v() {
    let text = "  NAME            STATE           VERSION\n* Ubuntu          Running         2\n  docker-desktop  Stopped         2\n  pm-sbx-main     Running         2\n  old-one         Stopped         1\n";
    let rows = parse_list(text);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0], Distro { name: "Ubuntu".into(), state: "Running".into(), version: 2, is_default: true });
    assert_eq!(rows[2].name, "pm-sbx-main");
    assert!(!rows[2].is_default);
    assert_eq!(rows[3].version, 1);
    // the header, an empty list message and blank lines give no rows
    assert!(parse_list("Windows Subsystem for Linux has no installed distributions.\n\n").is_empty());
    assert!(parse_list("").is_empty());
    // a localized state word still parses
    assert_eq!(parse_list("  pm-sbx-main     Wird ausgeführt   2\n")[0].name, "pm-sbx-main");
}

#[test]
fn only_our_distros_are_listed_and_running_is_asked_by_name() {
    let guest = FakeGuest::with_installed("pm-sbx-main");
    guest.st.lock().installed.push("docker-desktop".to_string());
    let wsl = guest.wsl();
    let ours = wsl.list_ours().unwrap();
    assert_eq!(ours.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["pm-sbx-main"]);
    assert!(wsl.is_installed(&name("pm-sbx-main")).unwrap());
    assert!(!wsl.is_installed(&name("pm-sbx-other")).unwrap());
    assert!(!wsl.is_running(&name("pm-sbx-main")).unwrap());
    guest.st.lock().running.push("pm-sbx-main".to_string());
    assert!(wsl.is_running(&name("pm-sbx-main")).unwrap());
}

#[test]
fn the_helpers_build_the_expected_arguments() {
    let guest = FakeGuest::new();
    let wsl = guest.wsl();
    let n = name("pm-sbx-main");
    wsl.install_distro(&n, Path::new("D:\\data\\potato\\sandbox\\pm-sbx-main")).unwrap();
    wsl.export(&n, Path::new("D:\\snap\\base.tar")).unwrap();
    wsl.import(&n, Path::new("D:\\data\\d"), Path::new("D:\\snap\\base.tar")).unwrap();
    wsl.terminate(&n).unwrap();
    wsl.unregister(&n).unwrap();
    wsl.exec(&n, GuestUser::Root, &["/bin/true"], None, SHORT).unwrap();
    let joined = guest.joined();
    assert_eq!(joined[0], "--install Ubuntu-24.04 --name pm-sbx-main --location D:\\data\\potato\\sandbox\\pm-sbx-main --no-launch");
    assert_eq!(joined[1], "--export pm-sbx-main D:\\snap\\base.tar");
    assert_eq!(joined[2], "--import pm-sbx-main D:\\data\\d D:\\snap\\base.tar --version 2");
    assert_eq!(joined[3], "--terminate pm-sbx-main");
    assert_eq!(joined[4], "--unregister pm-sbx-main");
    assert_eq!(joined[5], "-d pm-sbx-main -u root --exec /bin/true");
}

#[test]
fn a_failed_call_carries_a_short_cleaned_detail() {
    let out = Output { code: Some(1), stdout: Vec::new(), stderr: b"\nsomething broke sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghij\nsecond line".to_vec() };
    match out.ok() {
        Err(WslError::Failed { code, detail }) => {
            assert_eq!(code, Some(1));
            assert!(detail.starts_with("something broke"));
            assert!(!detail.contains("sk-ant-api03-ABCDEF"));
            assert!(!detail.contains("second line"));
        }
        other => panic!("{other:?}"),
    }
    assert!(Output { code: Some(0), ..Default::default() }.ok().is_ok());
    assert!(Output { code: None, ..Default::default() }.ok().is_err());
}

#[test]
fn is_available_needs_the_status_call_and_a_usable_distro_list() {
    let guest = FakeGuest::new();
    assert!(guest.wsl().is_available());
    guest.st.lock().wsl_ok = false;
    assert!(!guest.wsl().is_available());
    // `wsl --status` exits 0 even when WSL 2 cannot start; the list is what tells them apart.
    let guest = FakeGuest::new();
    guest.st.lock().list_fails = true;
    assert!(!guest.wsl().is_available());
}

#[test]
fn the_real_runner_looks_for_wsl_exe_under_system32() {
    let scratch = Scratch::new("wslexe");
    assert!(exe_under(&scratch.0).is_none());
    std::fs::create_dir_all(scratch.0.join("System32")).unwrap();
    std::fs::write(scratch.0.join("System32").join("wsl.exe"), b"").unwrap();
    assert_eq!(exe_under(&scratch.0), Some(scratch.0.join("System32").join("wsl.exe")));
}

#[test]
fn the_holder_is_a_sleep_inside_our_distro() {
    let guest = FakeGuest::with_installed("pm-sbx-main");
    let wsl = guest.wsl();
    let mut holder = wsl.spawn_holder(&name("pm-sbx-main")).unwrap();
    assert!(holder.alive());
    assert_eq!(guest.joined(), vec!["-d pm-sbx-main -u root --exec /bin/sleep infinity".to_string()]);
    holder.stop();
    assert!(!holder.alive());
    // the dyn Runner is shareable
    let _shared: Arc<dyn Runner> = guest;
}

// ---- a clean PC: Windows' Linux feature on, no distribution installed ----------------------------------

fn failing_list(text: &str) -> Arc<FakeGuest> {
    let guest = FakeGuest::new();
    {
        let mut st = guest.st.lock();
        st.list_fails = true;
        st.list_failure_text = Some(text.to_string());
    }
    guest
}

const NO_DISTROS_EN: &str = "Windows Subsystem for Linux has no installed distributions.
Use 'wsl.exe --list --online' to list available distributions and 'wsl.exe --install <Distro>' to install.
Error code: Wsl/WSL_E_DEFAULT_DISTRO_NOT_FOUND";
const NO_DISTROS_ZH_TW: &str = "適用於 Linux 的 Windows 子系統沒有已安裝的發行版。
可以透過安裝發行版來解決此問題，方法是使用 'wsl.exe --install [Distro]'。
錯誤碼: Wsl/WSL_E_DEFAULT_DISTRO_NOT_FOUND";
const NOT_RESTARTED_ZH_TW: &str = "WSL2 不受目前電腦設定支援。請啟用「虛擬機器平台」選用元件並確認 BIOS 已啟用虛擬化。
錯誤碼: Wsl/Service/CreateInstance/CreateVm/HCS/HCS_E_HYPERV_NOT_INSTALLED";

#[test]
fn no_wsl_at_all_is_missing() {
    let guest = FakeGuest::new();
    guest.st.lock().wsl_ok = false;
    assert_eq!(guest.wsl().feature_state(), FeatureState::Missing);
    assert!(!guest.wsl().is_available());
}

#[test]
fn wsl_on_with_no_distro_and_a_failing_list_is_ready_in_english_and_zh_tw() {
    for text in [NO_DISTROS_EN, NO_DISTROS_ZH_TW] {
        let guest = failing_list(text);
        assert_eq!(guest.wsl().feature_state(), FeatureState::Ready, "{text}");
        assert!(guest.wsl().is_available());
        assert!(guest.wsl().list().unwrap().is_empty(), "no distro is an empty list, not an error");
        assert!(guest.wsl().list_ours().unwrap().is_empty());
        assert_eq!(guest.wsl().is_installed(&SandboxName::main()), Ok(false));
    }
}

#[test]
fn a_localized_sentence_alone_is_judged_by_the_codes_it_carries() {
    // Only the never-translated code is left to go on.
    let guest = failing_list("沒有已安裝的發行版 Wsl/WSL_E_DEFAULT_DISTRO_NOT_FOUND");
    assert!(guest.wsl().is_available());
}

#[test]
fn a_restart_pending_is_not_ready_whatever_the_language() {
    for text in [NOT_RESTARTED_ZH_TW, "The Windows Subsystem for Linux optional component is not enabled.", ""] {
        let guest = failing_list(text);
        assert_eq!(guest.wsl().feature_state(), FeatureState::RestartPending, "{text}");
        assert!(!guest.wsl().is_available());
        assert!(guest.wsl().list().is_err(), "a list that fails for another reason stays an error");
    }
    let guest = FakeGuest::new();
    guest.st.lock().list_fails = true;
    assert_eq!(guest.wsl().feature_state(), FeatureState::RestartPending);
}

#[test]
fn distros_present_is_ready_and_listed() {
    let guest = FakeGuest::with_installed("pm-sbx-main");
    assert_eq!(guest.wsl().feature_state(), FeatureState::Ready);
    assert_eq!(guest.wsl().is_installed(&SandboxName::main()), Ok(true));
}

// The real answers of a clean zh-TW PC (Windows build 26200) after the feature was turned on and the PC restarted.
const REAL_STATUS_ZH_TW: &str = "預設版本: 2
您目前的電腦設定不支援 WSL1。
請啟用「Windows 子系統 Linux 版」選用元件以使用 WSL1。";
const REAL_LIST_ZH_TW: &str = "Windows 子系統 Linux 版 沒有已安裝的發佈。
您可以使用下列指示安裝發佈以解決此問題:
使用 『wsl.exe --list --online' 列出可用的發佈
和 『wsl.exe --install <Distro>』 來安裝。";

#[test]
fn the_real_zh_tw_clean_pc_answers_mean_ready_with_no_distros() {
    // `--status` exits 0 (the WSL1 sentence is not an error), `--list` exits -1 with the sentence above.
    let guest = failing_list(REAL_LIST_ZH_TW);
    assert_eq!(guest.wsl().feature_state(), FeatureState::Ready);
    assert!(guest.wsl().list().unwrap().is_empty());
    assert_eq!(guest.wsl().is_installed(&SandboxName::main()), Ok(false));
    // Exit -1 read as an unsigned number is the same failure.
    let out = Output { code: Some(u32::MAX as i32), stdout: REAL_LIST_ZH_TW.as_bytes().to_vec(), stderr: Vec::new() };
    assert!(says_no_distros(&out));
    assert!(!says_no_distros(&Output { code: Some(0), ..Default::default() }));
    // Neither the status text nor a UTF-8 or UTF-16 spelling changes the answer.
    assert!(!REAL_STATUS_ZH_TW.is_empty());
    let utf16: Vec<u8> = REAL_LIST_ZH_TW.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    assert!(says_no_distros(&Output { code: Some(-1), stdout: utf16, stderr: Vec::new() }));
}

#[test]
fn a_file_goes_in_as_pm_through_the_send_script_with_its_name_as_an_argument() {
    let guest = FakeGuest::with_installed("pm-sbx-main");
    let scratch = Scratch::new("send-file");
    let src = scratch.0.join("report (final).pdf");
    std::fs::write(&src, vec![7u8; 150_000]).unwrap();
    let argv = crate::potato::sandbox::send_script::argv("report (final).pdf", 150_000);
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut sent = Vec::new();
    let out = guest.wsl().exec_file(&SandboxName::main(), GuestUser::Pm, &refs, &src, SHORT, &mut |n| sent.push(n)).unwrap();
    assert_eq!(out.code, Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "/home/pm/Uploads/report (final).pdf\n");
    assert_eq!(sent.last(), Some(&150_000));
    let call = guest.calls().pop().unwrap();
    assert!(call.stdin.is_none(), "the file is streamed, never held as stdin bytes");
    assert!(matches!(call.verb, Verb::Guest { user: GuestUser::Pm, .. }));
    assert!(call.args.windows(2).any(|w| w == ["-u", "pm"]), "runs as pm");
    // argv after `--exec`: /bin/sh -c SCRIPT sh DIR NAME SIZE
    let script = &call.args[call.args.len() - 5];
    assert!(script.contains("mktemp -p") && script.contains("mv -n --") && script.contains("stat -c %s"));
    let tail: Vec<&str> = call.args[call.args.len() - 3..].iter().map(String::as_str).collect();
    assert_eq!(tail, vec!["/home/pm/Uploads", "report (final).pdf", "150000"]);
}

// ---- the pipe reader's limits: each pipe has its own ------------------------------------------------------------------

fn lines_from(text: Vec<u8>, limits: PipeLimits) -> Vec<String> {
    let rx = line_reader(std::io::Cursor::new(text), limits);
    let mut out = Vec::new();
    while let Ok(line) = rx.recv_timeout(std::time::Duration::from_secs(10)) {
        out.push(line);
    }
    out
}

#[test]
fn the_relay_pipe_stops_at_a_line_over_256_kb_and_keeps_the_lines_before_it() {
    assert_eq!(PipeLimits::RELAY.line_max, 256 * 1024);
    let mut text = b"{\"t\":\"ready\"}\n".to_vec();
    text.extend(vec![b'a'; PipeLimits::RELAY.line_max - 1]);
    text.extend(b"\nafter\n");
    assert_eq!(lines_from(text.clone(), PipeLimits::RELAY).len(), 3, "a line that fits the limit with its newline passes");
    text.truncate(text.len() - 7);
    text.extend(vec![b'a']);
    text.extend(b"\nafter\n");
    assert_eq!(lines_from(text, PipeLimits::RELAY), vec!["{\"t\":\"ready\"}".to_string()], "one byte over ends the pipe: nothing after it is read");
}

#[test]
fn the_secret_hub_pipe_still_takes_an_answer_of_about_4_mb_on_one_line() {
    assert!(PipeLimits::HUB.line_max >= 8 * 1024 * 1024 && PipeLimits::HUB.queue < PipeLimits::RELAY.queue);
    let big = "x".repeat(4 * 1024 * 1024 + 4096);
    let mut text = big.clone().into_bytes();
    text.extend(b"\nnext\n");
    assert_eq!(lines_from(text.clone(), PipeLimits::HUB), vec![big, "next".to_string()]);
    assert_eq!(lines_from(text, PipeLimits::RELAY).len(), 0, "the relay's limit would have cut it, which is why the hub has its own");
    let too_long = vec![b'y'; PipeLimits::HUB.line_max + 1];
    assert!(lines_from(too_long, PipeLimits::HUB).is_empty(), "the hub is bounded too");
}

#[test]
fn each_pipe_is_started_with_its_own_limits() {
    let mod_rs = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/potato/sandbox/mod.rs")).unwrap().replace('\r', "");
    for (what, limit) in [("secret_hub::HUB_PATH", "PipeLimits::HUB"), ("relay_pipe::RELAY_PATH", "PipeLimits::RELAY")] {
        let line = mod_rs.lines().find(|l| l.contains("spawn_piped_root") && l.contains(what)).expect(what);
        assert!(line.contains(limit), "{line}");
    }
}

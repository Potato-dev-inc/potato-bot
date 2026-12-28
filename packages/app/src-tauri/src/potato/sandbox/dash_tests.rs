//! The file scripts run by a real dash, the guest's `/bin/sh` (on Windows the one Git ships).

use std::path::{Path, PathBuf};
use std::process::Command;

fn run(dir: &Path, script: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let dash = if cfg!(windows) {
        PathBuf::from(std::env::var_os("ProgramFiles").expect("ProgramFiles")).join(r"Git\usr\bin\dash.exe")
    } else {
        PathBuf::from("/bin/dash")
    };
    let tools = std::env::join_paths([dash.parent().unwrap(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let out = Command::new(&dash).arg("-c").arg(script).arg("sh").args(args).current_dir(dir).env("PATH", tools).output();
    let out = out.unwrap_or_else(|e| panic!("this test needs dash at {}: {e}", dash.display()));
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn the_file_scripts_run_in_dash_also_for_a_name_that_begins_with_a_dash() {
    let dir = std::env::temp_dir().join(format!("pm-dash-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.as_path();
    // the dash that runs this is as strict as the guest's
    let (code, _, err) = run(d, "test -f -- \"$1\"", &["x"]);
    assert!(code == Some(2) && err.contains("unexpected operator"), "{code:?} {err}");
    std::fs::create_dir(d.join("-folder")).unwrap();
    for name in ["note.txt", "-n", "-f", "two words.txt"] {
        std::fs::write(d.join(name), "0123456789").unwrap();
        for (script, args, want) in [
            (super::READ_SCRIPT, vec![name, "4"], "0123"),
            (super::READ_RANGE_SCRIPT, vec![name, "4", "tail", "1"], "10\n6789"),
            (super::READ_RANGE_SCRIPT, vec![name, "4", "from", "3"], "10\n2345"),
            (super::FETCH_SCRIPT, vec![name, "10"], "0123456789"),
        ] {
            let (code, out, err) = run(d, script, &args);
            assert_eq!((code, out.as_str()), (Some(0), want), "{name}: {script}: {err}");
        }
    }
    for script in [super::READ_SCRIPT, super::READ_RANGE_SCRIPT, super::FETCH_SCRIPT] {
        assert_eq!(run(d, script, &["-missing", "4", "tail", "1"]).0, Some(2), "{script}");
    }
    assert_eq!(run(d, super::FETCH_SCRIPT, &["-folder", "10"]).0, Some(3));
    assert_eq!(run(d, super::FETCH_SCRIPT, &["note.txt", "9"]).0, Some(4));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_command_with_line_breaks_runs_as_written_and_goes_to_wsl_without_a_control_character() {
    let dir = std::env::temp_dir().join(format!("pm-dash-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("a folder")).unwrap();
    let long = format!("printf %s '{}' | wc -c", "\u{4e2d}".repeat(3000 - 20));
    for (command, cwd, code, out) in [
        ("echo one\necho two", None, 0, "one\ntwo\n"),
        ("printf '%s|' 'a\tb'\t'c d'", None, 0, "a\tb|c d|"),
        ("cat <<'EOF'\n\"q\" 'q' $HOME \\\n\u{4e2d}\u{6587}\nEOF", None, 0, "\"q\" 'q' $HOME \\\n\u{4e2d}\u{6587}\n"),
        ("echo end \\", None, 0, "end \\\n"),
        ("true\nexit 7", None, 7, ""),
        ("pwd | sed 's|.*/||'\necho done", Some("a folder"), 0, "a folder\ndone\n"),
        ("echo not here", Some("missing"), 2, ""),
        (long.as_str(), None, 0, "8940\n"),
    ] {
        let line = super::guest_line(command, cwd);
        assert!(!line.chars().any(char::is_control), "{command:?}");
        // from a file: Git's dash cuts a long `-c` argument on Windows (the guest's does not; the live test covers that)
        std::fs::write(dir.join("line.sh"), &line).unwrap();
        let (got, text, err) = run(&dir, ". ./line.sh", &[]);
        assert_eq!((got, text.as_str()), (Some(code), out), "{command:?}: {err}");
    }
    // the longest the app sends still fits the 32767 characters of a Windows command line
    assert!(super::guest_line(&"\"".repeat(16 * 1024), Some(&"d".repeat(1000))).len() < 25_000);
    let _ = std::fs::remove_dir_all(&dir);
}

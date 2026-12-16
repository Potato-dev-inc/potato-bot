use super::*;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pm-cf-connect-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn the_token_comes_only_from_an_oauth_answer() {
    let ok = parse_token("{\"type\":\"oauth\",\"token\":\" abc123 \"}\n").unwrap();
    assert_eq!(ok.bearer(), "abc123");
    // A banner line before the JSON is fine.
    assert!(parse_token("some banner\n{\"type\":\"oauth\",\"token\":\"t\"}").is_ok());
    // What wrangler 4.172.1 really prints: JSON.stringify(_, null, 4).
    let real = "{\n    \"type\": \"oauth\",\n    \"token\": \"FAKE-TOKEN-123\"\n}\n";
    assert_eq!(parse_token(real).unwrap().bearer(), "FAKE-TOKEN-123");
    for bad in ["", "Not logged in", "{\"type\":\"api_key\",\"key\":\"k\",\"email\":\"e\"}", "{\"type\":\"oauth\",\"token\":\"\"}", "{\"type\":\"oauth\"}", "{broken"] {
        assert_eq!(parse_token(bad).unwrap_err(), NOT_CONNECTED);
    }
    // The error never repeats what wrangler printed.
    assert!(!parse_token("{\"type\":\"api_key\",\"key\":\"SECRETKEY\"}").unwrap_err().contains("SECRETKEY"));
}

#[test]
fn wrangler_is_started_with_the_least_scopes_and_no_extras() {
    let js = Path::new("w/bin/wrangler.js");
    let login: Vec<String> = login_args(js).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(login[1..], ["auth", "create", "potato-bot", "--scopes", "account:read", "workers_scripts:write"]);
    assert!(!login.iter().any(|a| a.contains("device") || a.contains("callback")));
    let token: Vec<String> = token_args(js).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(token[1..], ["auth", "token", "--json"]);
}

#[test]
fn the_install_runs_from_the_lock_file_with_scripts_off() {
    let a: Vec<String> = install_args(Path::new("npm-cli.js")).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(a[..2], ["npm-cli.js", "ci"]);
    assert!(a.contains(&"--ignore-scripts".to_string()));
    let lock: Value = serde_json::from_str(LOCK).unwrap();
    assert_eq!(lock["packages"]["node_modules/wrangler"]["version"], WRANGLER_VERSION);
    let pkg: Value = serde_json::from_str(&package_json()).unwrap();
    assert_eq!(pkg["dependencies"]["wrangler"], WRANGLER_VERSION);
    assert_eq!(lock["packages"][""]["dependencies"], pkg["dependencies"]);
    // Every locked package carries an integrity hash.
    for (name, p) in lock["packages"].as_object().unwrap() {
        assert!(name.is_empty() || p["integrity"].is_string() || p["link"] == true, "{name} has no integrity");
    }
}

#[test]
fn tools_are_ready_only_with_the_pinned_version_unpacked() {
    let dir = tmp("ready");
    assert!(!tools_ready(&dir));
    let w = dir.join("node_modules").join("wrangler");
    std::fs::create_dir_all(w.join("bin")).unwrap();
    std::fs::write(w.join("bin").join("wrangler.js"), "").unwrap();
    std::fs::write(w.join("package.json"), "{\"version\":\"1.0.0\"}").unwrap();
    assert!(!tools_ready(&dir));
    std::fs::write(w.join("package.json"), format!("{{\"version\":\"{WRANGLER_VERSION}\"}}")).unwrap();
    // Not before the whole install finished.
    assert!(!tools_ready(&dir));
    std::fs::write(dir.join(READY_MARK), WRANGLER_VERSION).unwrap();
    assert!(tools_ready(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_npm_tarball_is_checked_by_hash() {
    // sha512("abc"), base64.
    assert_eq!(integrity(b"abc"), "sha512-3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw==");
    assert_ne!(integrity(b"abd"), NPM_INTEGRITY);
}

#[test]
fn the_pcs_cloudflare_variables_do_not_reach_wrangler() {
    let steer = ["CLOUDFLARE_API_TOKEN", "WRANGLER_AUTH_URL", "WRANGLER_CLIENT_ID", "NODE_OPTIONS"];
    for k in steer {
        std::env::set_var(k, "should-not-pass");
    }
    let c = wrangler_command(Path::new("node"), &[], Path::new("."));
    for k in steer {
        std::env::remove_var(k);
    }
    for k in steer {
        assert!(c.get_envs().any(|(n, v)| n == k && v.is_none()), "{k} reaches wrangler");
    }
    assert!(c.get_envs().any(|(k, v)| k == "CLOUDFLARE_AUTH_PROFILE" && v.is_some_and(|v| v == "potato-bot")));
    assert!(c.get_envs().any(|(k, v)| k == "WRANGLER_SEND_METRICS" && v.is_some_and(|v| v == "false")));
}

#[cfg(windows)]
fn sleeper() -> Command {
    let mut c = crate::proc_util::hidden_command("cmd");
    c.args(["/c", "ping -n 60 127.0.0.1"]);
    c
}

// One test: RUNNING and CANCEL are shared by every run.
#[test]
fn one_connect_at_a_time_and_cancel_stops_only_a_running_one() {
    let first = Running::start().unwrap();
    assert_eq!(Running::start().err().as_deref(), Some(BUSY));
    drop(first);
    // Nothing running: cancel leaves no flag behind for the next Set up.
    cancel();
    assert!(!CANCEL.load(Ordering::SeqCst));
    #[cfg(windows)]
    {
        let running = Running::start().unwrap();
        let started = Instant::now();
        assert_eq!(run_limited(sleeper(), Duration::from_millis(400), false, LOGIN_TIMED_OUT).unwrap_err(), LOGIN_TIMED_OUT);
        assert!(started.elapsed() < Duration::from_secs(10));
        let flag = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(400));
            cancel();
        });
        assert_eq!(run_limited(sleeper(), Duration::from_secs(50), false, LOGIN_TIMED_OUT).unwrap_err(), CANCELLED);
        flag.join().unwrap();
        drop(running);
        // A cancelled connect leaves no flag for the next token fetch.
        assert!(!CANCEL.load(Ordering::SeqCst));
        let mut echo = crate::proc_util::hidden_command("cmd");
        echo.args(["/c", "echo hello"]);
        let (ok, out) = run_limited(echo, Duration::from_secs(20), true, "t").unwrap();
        assert!(ok && out.contains("hello"));
    }
    assert!(Running::start().is_ok());
}

use super::acp_open::*;

#[test]
fn only_plain_settings_cross_into_the_agent() {
    assert!(env_name_ok("ANTHROPIC_BASE_URL") && env_name_ok("A1"));
    for bad in ["", "1A", "lower", "A B", "A=B", "A\n"] {
        assert!(!env_name_ok(bad), "{bad:?}");
    }
    assert!(env_value_ok("http://127.0.0.2:47811"));
    for bad in ["", "a\nb", "a\rb", "a\0b"] {
        assert!(!env_value_ok(bad), "{bad:?}");
    }
    assert!(!env_value_ok(&"x".repeat(5000)));
}

#[test]
fn the_programs_the_pipes_run_are_fixed_paths() {
    assert!(TOOLS_BRIDGE.starts_with("/usr/local/sbin/") && LAUNCH_PATH.starts_with("/run/"));
    assert!(!BOT_TOOLS.contains(' '));
}

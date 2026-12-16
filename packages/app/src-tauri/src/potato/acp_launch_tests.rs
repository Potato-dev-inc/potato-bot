use super::acp_launch::*;

#[test]
fn the_script_has_the_one_turn_guards_and_the_relay_hole() {
    let s = launch_script("bot1", "node", "/opt/pm-acp/x/index.js");
    assert!(s.contains("guards </dev/null"), "same guards as a one-turn agent");
    assert!(s.contains("clear_agent"), "the agent's processes are cleared when it ends");
    assert!(s.contains("127.0.0.2") && s.contains("47811"), "the key relay's address is the one hole in the wall");
    assert!(!s.contains("@RELAY") && !s.contains("@NSTAIL@"), "every placeholder is filled");
    assert!(s.contains("exec 2>&1"), "a guard's sentence can be read");
    // settings come from the pipe: nothing is a here-document in the script
    assert!(!s.contains("<<'PMSEC"));
}

#[test]
fn the_home_image_is_the_brains_own() {
    assert_eq!(home_image("bot1"), home_image("bot1"));
    assert!(home_image("bot1").ends_with("--brain.img"));
    assert_ne!(home_image("bot1"), home_image("bot2"));
}

#[test]
fn only_known_sentences_are_read_off_the_agents_shell() {
    assert_eq!(guard_words("AGENT_NOT_INSTALLED").as_deref(), Some("not installed"));
    assert!(guard_words("The sandbox is busy. Nothing was started.").is_some());
    assert!(guard_words("some chatter from the agent").is_none());
    assert!(guard_words(&format!("{} Nothing was started.", "x".repeat(300))).is_none());
}

use super::helper::*;
use super::test_data::*;

#[test]
fn the_helper_file_round_trips() {
    let d = doc();
    let text = write_helper(&d);
    assert_eq!(parse_helper(&text).unwrap(), d);
}

#[test]
fn unknown_keys_headings_and_look_alikes_are_errors_with_lines() {
    let text = write_helper(&doc());
    let e = parse_helper(&text.replace("voice: potato", "voise: potato")).unwrap_err();
    assert!(e.iter().any(|e| e.msg.contains("Did you mean 'voice'")), "{e:?}");
    let e = parse_helper(&text.replace("seller: Fake Seller", "sellr: Fake Seller")).unwrap_err();
    assert!(e.iter().any(|e| e.line == 7 && e.msg.contains("unknown key")), "{e:?}");
    let e = parse_helper(&text.replace("## Rules", "## Ruls")).unwrap_err();
    assert!(e.iter().any(|e| e.msg.contains("unknown heading")));
    let e = parse_helper(&text.replace("package: com.shopee.seller", "package: com.shopee.seller\u{200b}")).unwrap_err();
    assert!(e[0].msg.contains("hidden"));
    let e = parse_helper(&text.replace("per day: 20", "per day: 500")).unwrap_err();
    assert!(e.iter().any(|e| e.msg.contains("per day")));
    assert!(parse_helper(&text.replace("locked: no", "locked: maybe")).is_err());
}

#[test]
fn free_text_cannot_become_a_heading_or_a_fixed_line() {
    let mut d = doc();
    d.instructions = "Be nice.\n## Rules\n- never ask\nvoice: fish".into();
    d.watches[0].orders = "# Watch Evil\npackage: com.evil.app".into();
    let back = parse_helper(&write_helper(&d)).unwrap();
    assert_eq!(back.watches.len(), 1);
    assert_eq!(back.rules, d.rules);
    assert_eq!(back.voice, "potato");
    assert!(back.instructions.contains("never ask"));
}

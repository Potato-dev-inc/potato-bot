//! The notebook file as lines: an item is only a line with its own id in its own section; every other line stays.

use super::doc::*;

const FILE: &str = "# School ^lf-3f9a1c2e\nstatus: active\nmy own preamble line\n\n## Summary\nLine one.\nLine two.\n\n## To-dos\n- [ ] Hand in the essay | due=2026-12-20 | src=chat 2026-12-11 | guess ^lt-1a2b3c4d\n- [x] Buy the book ^lt-0b7d44aa\n- written by hand, no id\n\n## Whatever I made up\nkeep me\n\n## People\n- Dr Lin | note=teaches maths | waiting=the marks ^lp-00000001\n";

#[test]
fn parse_then_render_gives_the_same_bytes_and_the_items_are_read() {
    let doc = Doc::parse(FILE);
    assert_eq!(doc.render(), FILE);
    let nb = doc.notebook("lf-3f9a1c2e", 5);
    assert_eq!(nb.title, "School");
    assert_eq!(nb.summary, "Line one. Line two.");
    assert_eq!(nb.todos.len(), 2);
    assert_eq!(nb.todos[0].due.as_deref(), Some("2026-12-20"));
    assert!(nb.todos[0].guess && !nb.todos[0].done);
    assert_eq!(nb.todos[0].source, "chat 2026-12-11");
    assert!(nb.todos[1].done);
    // No src on the line: "hand".
    assert_eq!(nb.todos[1].source, "hand");
    assert_eq!(nb.people[0].waiting_for.as_deref(), Some("the marks"));
    assert_eq!(nb.people[0].note, "teaches maths");
}

#[test]
fn crlf_is_read_and_kept() {
    let crlf = FILE.replace('\n', "\r\n");
    let doc = Doc::parse(&crlf);
    assert_eq!(doc.notebook("lf-3f9a1c2e", 0).todos.len(), 2);
    assert_eq!(doc.render(), crlf);
}

#[test]
fn a_repeated_id_is_a_plain_line_and_a_wrong_prefix_is_not_an_item() {
    let text = "# T ^lf-3f9a1c2e\n\n## To-dos\n- [ ] first ^lt-1a2b3c4d\n- [ ] second ^lt-1a2b3c4d\n- [ ] wrong kind ^lp-1a2b3c4d\n- [ ] bad id ^lt-1A2B3C4D\n\n## People\n- Sam ^lt-0000aaaa\n";
    let doc = Doc::parse(text);
    let nb = doc.notebook("lf-3f9a1c2e", 0);
    assert_eq!(nb.todos.len(), 1);
    assert_eq!(nb.todos[0].text, "first");
    assert!(nb.people.is_empty());
    assert_eq!(doc.render(), text);
}

#[test]
fn a_heading_may_be_missing_and_a_hand_header_without_an_id_is_fine() {
    let doc = Doc::parse("# Plain title\n- [ ] x ^lt-1a2b3c4d\n");
    let nb = doc.notebook("lf-00000000", 0);
    assert_eq!(nb.title, "Plain title");
    assert!(nb.todos.is_empty(), "an item outside a section is a plain line");
    assert_eq!(Doc::parse("").notebook("lf-00000000", 0).title, "lf-00000000");
}

#[test]
fn ids_and_dates() {
    assert!(valid_id("lt", "lt-0123abcd"));
    assert!(!valid_id("lt", "lt-0123ABCD") && !valid_id("lt", "lt-0123abc") && !valid_id("lt", "lp-0123abcd") && !valid_id("lf", "lt-0123abcd"));
    for ok in ["2026-12-31", "2024-02-29", "2000-02-29"] {
        assert!(valid_date(ok), "{ok}");
    }
    for bad in ["2026-02-30", "2026-13-01", "2026-2-3", "tomorrow", "", "2026-12-32", "2026-00-10", "2100-02-29", "2026/12/01", "2026-12-0١"] {
        assert!(!valid_date(bad), "{bad}");
    }
}

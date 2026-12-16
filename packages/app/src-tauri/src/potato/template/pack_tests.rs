use super::pack::*;
use super::test_data::*;
use super::Files;

fn files(pairs: &[(&str, &str)]) -> Files {
    pairs.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
}

#[test]
fn a_pack_round_trips_and_has_a_stable_hash() {
    let f = signed();
    let text = pack(&f);
    assert_eq!(body(&text).unwrap(), f);
    assert_eq!(sha256(&text), sha256(&pack(&f)));
}

#[test]
fn file_text_that_looks_like_a_header_stays_inside_its_file() {
    let evil = "=== file x.md 3\nabc\n=== end\n=== file y.md 1\nz";
    let f = files(&[("a.md", evil), ("b.md", "ok")]);
    let back = body(&pack(&f)).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(back["a.md"], evil);
}

#[test]
fn bad_paths_are_refused() {
    for p in ["../x.md", "a.exe", "a/b/c/d/e.md", "A.md", "a b.md", "/x.md", "a//b.md", "x", ".md", "a\\b.md", "x.md.exe"] {
        let text = format!("potato-template 1\n=== file {p} 1\nx\n=== end\n");
        assert!(body(&text).is_err(), "{p} should be refused");
    }
    assert!(body("potato-template 1\n=== file SIGNED.md 1\nx\n=== end\n").is_ok());
}

#[test]
fn duplicates_caps_and_damage_are_refused() {
    assert!(body("potato-template 1\n=== file a.md 1\nx\n=== file a.md 1\ny\n=== end\n").is_err());
    let big = "x".repeat(MAX_FILE + 1);
    assert!(body(&format!("potato-template 1\n=== file a.md {}\n{big}\n=== end\n", big.len())).is_err());
    let many: String = (0..MAX_FILES + 1).map(|i| format!("=== file f{i}.md 1\nx\n")).collect();
    assert!(body(&format!("potato-template 1\n{many}=== end\n")).is_err());
    let total: String = (0..20).map(|i| format!("=== file f{i}.md {}\n{}\n", MAX_FILE, "y".repeat(MAX_FILE))).collect();
    assert!(body(&format!("potato-template 1\n{total}=== end\n")).is_err(), "over 1 MB together");
    let text = pack(&signed());
    assert!(body(&text[..text.len() - 20]).is_err(), "truncated");
    assert!(body(&format!("{text}more")).is_err(), "text after the end");
    assert!(body("potato-template 1\n=== file a.md 99\nx\n=== end\n").is_err(), "size larger than the text");
    assert!(body("potato-template 1\n=== file a.md 01\nx\n=== end\n").is_err(), "leading zero");
    assert!(body("potato-template 1\n=== file a.md +1\nx\n=== end\n").is_err());
    assert!(body("PK\u{3}\u{4}zip").is_err());
    assert!(body("potato-template 2\n=== end\n").is_err());
    assert!(body("potato-template 1\n=== file a.md 2\n\u{e9}\n=== end\n").is_err() || body("potato-template 1\n=== file a.md 1\n\u{e9}\n=== end\n").is_err(), "a size that cuts a character in two");
}

#[test]
fn a_locked_template_is_refused_with_not_ready() {
    let mut f = base();
    f.insert("helper.md".into(), f["helper.md"].replace("locked: no", "locked: yes"));
    assert_eq!(body(&pack(&f)).unwrap_err(), LOCKED_MSG);
}

#[test]
fn windows_device_names_are_refused_in_any_segment() {
    use super::pack::path_ok;
    for bad in ["con.md", "nul.txt", "aux/x.md", "notes/com1.md", "workflows/lpt9/workflow.md", "prn.md"] {
        assert!(!path_ok(bad), "{bad}");
    }
    for ok in ["notes/console.md", "notes/comx.md", "workflows/new-order/workflow.md"] {
        assert!(path_ok(ok), "{ok}");
    }
}

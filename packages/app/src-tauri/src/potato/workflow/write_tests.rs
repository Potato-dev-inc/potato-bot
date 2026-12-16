use super::graph::{self, to_dto};
use super::write::write;
use super::*;

const SHIP: &str = include_str!("fixtures/ship-a-change.md");
const SHOP: &str = include_str!("fixtures/new-order-or-question.md");
const CHILD: &str = include_str!("fixtures/start-a-new-change.md");

/// Everything but line numbers.
fn bare(mut w: Workflow) -> Workflow {
    (w.starts_line, w.sites_line, w.limits_line) = (0, 0, 0);
    for n in &mut w.nodes {
        n.line = 0;
        n.arrows.iter_mut().for_each(|a| a.line = 0);
    }
    w
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("pm-wf-write-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn every_fixture_round_trips_and_is_canonical() {
    for (name, text) in [("ship", SHIP), ("shop", SHOP), ("child", CHILD)] {
        let wf = parse(text).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert!(validate(&wf).is_empty(), "{name}: {:?}", validate(&wf));
        let out = write(&wf).unwrap();
        assert_eq!(out, text, "{name} is not canonical");
        assert_eq!(bare(parse(&out).unwrap()), bare(wf.clone()), "{name}");
        // the graph the canvas sees gives the same file back
        assert_eq!(graph::to_text(&to_dto(&wf)).unwrap(), text, "{name} via graph");
    }
    assert!(parse(SHIP).unwrap().nodes.len() >= 20);
}

#[test]
fn every_limit_rule_and_list_is_written_back() {
    let src = "---\nname: Big one\nversion: 7\nstarts: watch A; time daily 09:00; you ask\nsites: a.example.com; b.example.com\nlimits: 1 runs a day; 2 nodes a run; 3 AI calls a run; 4 computer minutes a run; 5 cents a run\nrules: skipped check is never a pass; post once\n---\n\n## A\nkind: job\nwho: Bot, x\nreads: one; two\nfills: three\n→ done: B (at most 2, then → B2)\n\nHint line one.\n\nHint line two.\n\n## B\nkind: done\n\n## B2\nkind: done\n";
    let wf = parse(src).unwrap();
    assert_eq!(write(&wf).unwrap(), src);
    let loose = src.replace("; time daily 09:00", ",time daily 09:00").replace("rules: skipped check is never a pass; post once", "rules: post once;skipped check is never a pass");
    let w2 = parse(&loose).unwrap();
    assert_eq!(bare(parse(&write(&w2).unwrap()).unwrap()), bare(w2));
}

#[test]
fn the_writer_refuses_what_the_parser_would_read_differently() {
    let mut wf = parse(SHOP).unwrap();
    let ok = write(&wf).is_ok();
    assert!(ok);
    let try_with = |f: &dyn Fn(&mut Workflow)| {
        let mut w = wf.clone();
        f(&mut w);
        write(&w)
    };
    assert!(try_with(&|w| w.nodes[0].arrows[0].label = "a\nb".into()).is_err());
    assert!(try_with(&|w| w.nodes[0].arrows[0].label = "a: b".into()).is_err());
    assert!(try_with(&|w| w.nodes[0].arrows[0].label = "a → b".into()).is_err());
    assert!(try_with(&|w| w.nodes[0].arrows[0].label = "a -> b".into()).is_err());
    assert!(try_with(&|w| w.nodes[1].name = "Open (the) order".into()).is_err());
    assert!(try_with(&|w| w.nodes[1].name = "Two\nlines".into()).is_err());
    assert!(try_with(&|w| w.nodes[1].hint = "ok\n## Fake node".into()).is_err());
    assert!(try_with(&|w| w.nodes[1].hint = "ok\n→ x: Done".into()).is_err());
    assert!(try_with(&|w| w.nodes[1].reads = vec!["a; b".into()]).is_err());
    assert!(try_with(&|w| w.sites = vec!["a,b".into()]).is_err());
    assert!(try_with(&|w| w.nodes[0].who = Some("two\nlines".into())).is_err());
    wf.nodes[1].hint = "Plain text with: colons and (brackets) is fine.".into();
    let text = write(&wf).unwrap();
    assert_eq!(parse(&text).unwrap().nodes[1].hint, wf.nodes[1].hint);
}

#[test]
fn a_loose_file_is_not_canonical_but_reads_the_same() {
    let loose = SHOP.replace("→ Order: Open the order", "-> Order: Open the order").replace("\n\n## Open", "\n\n\n## Open");
    let wf = parse(&loose).unwrap();
    let canon = write(&wf).unwrap();
    assert_ne!(canon, loose);
    assert_eq!(canon, SHOP);
    assert_eq!(bare(parse(&canon).unwrap()), bare(wf));
}

#[test]
fn save_edit_refuses_a_stale_file_keeps_approval_and_goes_off() {
    let root = tmp("edit");
    let l = files::save_draft(&root, "bot", "shop", SHOP).unwrap();
    files::switch(&root, "bot", "shop", true, Some(&l.hash)).unwrap();
    let d = files::dir(&root, "bot", "shop").unwrap();
    let sw = std::fs::read_to_string(d.join("switch.md")).unwrap();
    std::fs::write(d.join("switch.md"), sw.replacen("---
", "---
from: store
", 1)).unwrap();
    let edited = SHOP.replace("version: 3", "version: 4");
    // stale hash
    assert!(files::save_edit(&root, "bot", "shop", &edited, "not-the-hash").is_err());
    assert_eq!(std::fs::read_to_string(d.join("workflow.md")).unwrap(), SHOP);
    // a bad graph writes nothing
    assert!(files::save_edit(&root, "bot", "shop", &SHOP.replace("→ done: Done", "→ done: Nowhere"), &l.hash).is_err());
    assert_eq!(std::fs::read_to_string(d.join("workflow.md")).unwrap(), SHOP);
    // a good one writes and switches off, keeping approval and other lines
    let saved = files::save_edit(&root, "bot", "shop", &edited, &l.hash).unwrap();
    assert_eq!(saved.hash, text_hash(&edited));
    let sw = std::fs::read_to_string(d.join("switch.md")).unwrap();
    assert!(sw.contains("on: no"), "{sw}");
    assert!(sw.contains(&format!("approved: {}", l.hash)), "{sw}");
    assert!(sw.contains("from: store"), "{sw}");
    let e = files::read(&root, "bot", "shop");
    assert!(!e.live && !e.on);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_ship_fixture_and_its_called_workflow_pass_the_whole_check() {
    let root = tmp("calls");
    files::save_draft(&root, "bot", "start-a-new-change", CHILD).unwrap();
    files::save_draft(&root, "bot", "ship", SHIP).unwrap();
    assert!(files::read(&root, "bot", "ship").errors.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_hint_cannot_smuggle_in_a_step_even_with_leading_space() {
    let wf = parse(SHOP).unwrap();
    for evil in ["  ## Evil\nkind: done", "\t## Evil\nkind: done", "\u{a0}## Evil"] {
        let mut dto = to_dto(&wf);
        dto.nodes[0].hint = evil.into();
        // refused, or (if accepted) read back as exactly this graph: never an extra step
        if let Ok(text) = graph::to_text(&dto) {
            assert_eq!(parse(&text).unwrap().nodes.len(), wf.nodes.len(), "{evil:?}");
        }
    }
    let mut w = wf.clone();
    w.nodes[0].hint = "  ## Evil".into();
    assert!(write(&w).is_err());
    w.nodes[0].hint = "\t## Evil".into();
    assert!(write(&w).is_err());
}

#[test]
fn save_edit_turns_off_every_on_line() {
    let root = tmp("two-on");
    let l = files::save_draft(&root, "bot", "shop", SHOP).unwrap();
    let d = files::dir(&root, "bot", "shop").unwrap();
    std::fs::write(d.join("switch.md"), format!("---\non: no\napproved: {}\non: yes\n---\n", l.hash)).unwrap();
    files::save_edit(&root, "bot", "shop", &SHOP.replace("version: 3", "version: 4"), &l.hash).unwrap();
    let e = files::read(&root, "bot", "shop");
    assert!(!e.on && !e.live);
    let _ = std::fs::remove_dir_all(&root);
}

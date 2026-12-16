use super::adapt::*;
use super::test_data::*;
use super::Files;

fn wf(f: &Files, from: &str, to: &str) -> Files {
    let mut g = f.clone();
    let p = "workflows/new-order/workflow.md";
    g.insert(p.into(), g[p].replacen(from, to, 1));
    g
}

#[test]
fn the_same_files_have_no_changes_and_extra_files_are_refused() {
    let f = base();
    assert!(changes(&f, &f).unwrap().is_empty());
    let mut g = f.clone();
    g.insert("notes/new.md".into(), "# New\n".into());
    assert!(changes(&f, &g).is_err());
}

#[test]
fn a_new_site_a_new_send_and_a_kind_change_need_a_yes_and_a_hint_change_is_only_listed() {
    let f = base();
    let site = changes(&f, &wf(&f, "sites: seller.shopee.tw", "sites: seller.shopee.tw, seller.ruten.com.tw")).unwrap();
    assert!(site.iter().any(|c| c.what.contains("new site seller.ruten.com.tw") && c.needs_yes));
    let kind = changes(&f, &wf(&f, "## Open the order\nkind: computer", "## Open the order\nkind: job")).unwrap();
    assert!(kind.iter().any(|c| c.what.contains("changes kind") && c.needs_yes), "{kind:?}");
    let hint = changes(&f, &wf(&f, "Never promise a date", "Never promise a day")).unwrap();
    assert_eq!(hint.len(), 1);
    assert!(!hint[0].needs_yes && hint[0].what.contains("hint") && hint[0].after.contains("a day"));
    let start = changes(&f, &wf(&f, "starts: watch Shopee Seller; watch LINE shop chat", "starts: watch Shopee Seller; watch LINE shop chat; watch Ruten")).unwrap();
    assert!(start.iter().any(|c| c.needs_yes && c.what.contains("new start")));
}

#[test]
fn raised_limits_are_refused_not_offered() {
    let f = base();
    for (from, to) in [("20 runs a day", "30 runs a day"), ("15 nodes a run", "16 nodes a run"), ("12 AI calls a run", "13 AI calls a run"), ("5 computer minutes a run", "6 computer minutes a run"), ("at most 3, then", "at most 4, then"), ("at most 24 hours", "at most 48 hours")] {
        let e = changes(&f, &wf(&f, from, to)).unwrap_err();
        assert!(e.contains("lowered, not raised"), "{from}: {e}");
    }
    assert!(changes(&f, &wf(&f, "20 runs a day", "10 runs a day")).is_ok(), "lowering is fine");
}

#[test]
fn the_adapter_cannot_change_who_made_it_or_add_a_watch_without_a_yes() {
    let f = base();
    let mut g = f.clone();
    g.insert("helper.md".into(), g["helper.md"].replace("seller: Fake Seller", "seller: Someone"));
    assert!(changes(&f, &g).is_err());
    let mut h = f.clone();
    h.insert("helper.md".into(), h["helper.md"].replace("## Rules", "## Watch Ruten\npackage: com.ruten.app\nwords: order\nper day: 5\n\nTell me.\n\n## Rules"));
    let c = changes(&f, &h).unwrap();
    assert!(c.iter().any(|c| c.what.contains("new watch on 'Ruten'") && c.needs_yes));
    let mut i = f.clone();
    i.insert("helper.md".into(), i["helper.md"].replace("package: com.shopee.seller", "package: com.ruten.app"));
    assert!(changes(&f, &i).unwrap().iter().any(|c| c.needs_yes && c.what.contains("another app")));
    let mut bad = f.clone();
    bad.insert("workflows/new-order/workflow.md".into(), "garbage".into());
    assert!(changes(&f, &bad).is_err(), "an adapted file that does not parse is refused");
}

#[test]
fn a_rename_cannot_slip_a_raised_limit_past_the_check() {
    let f = base();
    // Rename the looping step AND raise its loop limit; rename the wait step AND lengthen the wait; rename a watch AND raise per day.
    let renamed = f["workflows/new-order/workflow.md"].replace("Is the buyer happy", "Is the buyer fine");
    let mut g = f.clone();
    g.insert("workflows/new-order/workflow.md".into(), renamed.replace("at most 3, then", "at most 9, then"));
    assert!(changes(&f, &g).unwrap_err().contains("lowered, not raised"), "renamed step with a bigger loop");
    let mut w = f.clone();
    w.insert("workflows/new-order/workflow.md".into(), f["workflows/new-order/workflow.md"].replace("## Wait for the buyer", "## Wait for them").replace("→ Wait for the buyer", "→ Wait for them").replace("at most 24 hours", "at most 48 hours"));
    assert!(changes(&f, &w).is_err(), "renamed wait with a longer time");
    // The same renames with the limits kept are listed, and need a yes.
    let mut ok = f.clone();
    ok.insert("workflows/new-order/workflow.md".into(), renamed);
    let c = changes(&f, &ok).unwrap();
    assert!(c.iter().any(|c| c.what.contains("is now called") && c.needs_yes), "{c:?}");
    // A watch under a new name is a rename with the same limit: listed with a yes.
    let mut h2 = f.clone();
    h2.insert("helper.md".into(), f["helper.md"].replace("## Watch Shopee Seller", "## Watch Shop app"));
    assert!(changes(&f, &h2).unwrap().iter().any(|c| c.needs_yes && c.what.contains("is now called")));
    let mut h3 = f.clone();
    h3.insert("helper.md".into(), f["helper.md"].replace("## Watch Shopee Seller", "## Watch Shop app").replace("per day: 20", "per day: 50"));
    assert!(changes(&f, &h3).unwrap_err().contains("per day"), "a renamed watch cannot raise per day");
}

#[test]
fn removed_arrows_a_new_first_step_and_a_changed_loop_target_need_a_yes() {
    let f = base();
    let removed = changes(&f, &wf(&f, "→ Ad: Done\n", "")).unwrap();
    assert!(removed.iter().any(|c| c.what.contains("removed") && c.needs_yes), "{removed:?}");
    let then = changes(&f, &wf(&f, "(at most 3, then → Ask to take over)", "(at most 3, then → Update the card)")).unwrap();
    assert!(then.iter().any(|c| c.what.contains("arrow") && c.needs_yes), "{then:?}");
}

#[test]
fn each_changed_arrow_has_its_own_key_and_a_re_added_step_is_capped_by_the_removed_one_and_shows_its_limits() {
    let f = base();
    let two = wf(&wf(&f, "→ Ad: Done", "→ Ad: Ask to take over"), "→ none of these: Ask to take over

## Open the order", "→ none of these: Done

## Open the order");
    let c = changes(&f, &two).unwrap();
    let keys: Vec<String> = c.iter().filter(|c| c.what.contains("arrow")).map(change_key).collect();
    assert!(keys.len() >= 2 && keys.iter().collect::<std::collections::HashSet<_>>().len() == keys.len(), "{keys:?}");
    // "Is the buyer happy" (loop at most 3) comes back as "Check again" with a bigger loop: refused; with a smaller one it is listed.
    let wfp = "workflows/new-order/workflow.md";
    let swap = |max: u32| {
        let mut g = f.clone();
        g.insert(wfp.into(), f[wfp].replace("Is the buyer happy", "Check again").replace("at most 3, then", &format!("at most {max}, then")));
        g
    };
    assert!(changes(&f, &swap(9)).unwrap_err().contains("lowered, not raised"));
    let ok = changes(&f, &swap(2)).unwrap();
    assert!(ok.iter().any(|c| c.what.contains("is now called") && c.needs_yes));
    // A step that is really new shows its kind and arrows on the card, not only its words.
    let mut h = f.clone();
    h.insert(wfp.into(), f[wfp].replace("→ Ad: Done", "→ Ad: Extra").replace("## Done
kind: done", "## Extra
kind: job
who: Mochi, small model
→ done: Done

## Done
kind: done"));
    let c = changes(&f, &h).unwrap();
    let new = c.iter().find(|c| c.what.contains("new step 'Extra'")).expect("listed");
    assert!(new.needs_yes && new.after.contains("kind: job") && new.after.contains("done: Done"), "{new:?}");
}

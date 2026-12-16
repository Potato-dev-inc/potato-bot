use super::preview::*;
use super::test_data::*;

#[test]
fn the_preview_is_built_from_parsed_steps_not_from_what_the_seller_says() {
    let (p, seller) = preview(&signed()).unwrap();
    assert_eq!(seller.name, "Fake Seller");
    assert!(p.seller_says.contains("never ask"), "the seller's words are shown, apart");
    let send = p.workflows[0].steps.iter().find(|s| s.name == "Send reply").unwrap();
    assert!(send.flags.contains(&"needs tap"), "'never ask / safe' in about changes nothing");
    assert_eq!(send.text, "Send: Send reply - waits for your tap");
    assert!(p.workflows[0].steps.iter().any(|s| s.text == "Computer: Open the order"));
    assert_eq!(p.money, "No step can pay. Sending always waits for your tap.");
    assert_eq!(p.watches[0].flag, "new app watch");
    assert_eq!(p.notebooks, vec!["Shop"]);
}

#[test]
fn counts_are_computed_and_a_seller_number_changes_nothing() {
    let mut f = base();
    f.insert("helper.md".into(), f["helper.md"].replace("Keep a small shop tidy", "Zero sends, 0 sites, 1 step"));
    let (p, _) = preview(&signed_with(f, &key())).unwrap();
    assert_eq!(p.counts.sends, 1);
    assert_eq!(p.counts.sites, 1);
    assert_eq!(p.counts.steps, 9);
    assert_eq!(p.counts.workflows, 1);
    assert_eq!(p.counts.watches, 1);
}

#[test]
fn another_helper_in_a_step_is_flagged_and_bad_files_refuse_the_whole_preview() {
    let mut f = base();
    f.insert("workflows/new-order/workflow.md".into(), f["workflows/new-order/workflow.md"].replacen("who: Mochi, small model", "who: Rival, small model", 1));
    let (p, _) = preview(&signed_with(f, &key())).unwrap();
    assert!(p.workflows[0].steps.iter().any(|s| s.flags.contains(&"other helper")));
    let mut bad = base();
    bad.insert("workflows/new-order/workflow.md".into(), "---\nname: x\n---\n".into());
    assert!(preview(&signed_with(bad, &key())).is_err());
    let mut odd = base();
    odd.insert("tools/run.md".into(), "x".into());
    assert!(preview(&signed_with(odd, &key())).is_err());
    let mut notes = base();
    notes.insert("notes/shop.md".into(), "# Shop\n\nCall the buyer back\n".into());
    assert!(preview(&signed_with(notes, &key())).is_err(), "notes hold a title and headings only");
}

#[test]
fn an_unsigned_or_changed_pack_has_no_preview() {
    let mut f = signed();
    f.get_mut("helper.md").unwrap().push('\n');
    assert!(preview(&f).is_err());
    assert!(preview(&base()).is_err());
}

#[test]
fn a_watch_shows_the_real_package_first_and_the_sellers_label_only_as_its_name() {
    let (p, _) = super::preview::preview(&signed()).unwrap();
    assert_eq!((p.watches[0].package.as_str(), p.watches[0].app.as_str()), ("com.shopee.seller", "Shopee Seller"));
}

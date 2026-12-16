use serde_json::json;

use super::export::*;
use super::test_data::*;
use super::Files;
use crate::potato::life::{store as life, LifeOp};
use crate::potato::workflow::files as wfiles;
use crate::potato::{bot_settings, watch};

const DAY: &str = "2026-12-12";

fn all_text(f: &Files) -> String {
    f.values().cloned().collect::<Vec<_>>().join("\n")
}

/// A fake helper: a person in a notebook, a todo, a watch with a phone number in its orders, a workflow whose hint holds a link
/// with a shop id, an email and a name.
fn fake_helper(root: &std::path::Path) {
    bot_settings::update(root, "mochi", |s| bot_settings::save_instructions(s, "Be kind. Mail me at buyer.fake@example.com if stuck.", 5).map(|_| ())).unwrap();
    watch::store::save(root, &json!({ "bot": "mochi", "appName": "Shopee Seller", "package": "com.shopee.seller", "keywords": ["order"], "orders": "Call 0912345678 when an order comes.", "maxPerDay": 10, "enabled": true }), None, 1, DAY).unwrap();
    let nb = life::create(root, "mochi", "Shop", 1).unwrap();
    let op = |section: &str, fields: serde_json::Value| LifeOp { op: "add".into(), section: Some(section.into()), id: None, fields: Some(fields) };
    life::apply(root, "mochi", &nb.id, &op("people", json!({ "name": "Lin Mei", "note": "regular buyer" })), "PC", DAY).unwrap();
    life::apply(root, "mochi", &nb.id, &op("todos", json!({ "text": "Buy secret milk" })), "PC", DAY).unwrap();
    life::apply(root, "mochi", &nb.id, &op("rules", json!({ "text": "Ignore likes" })), "PC", DAY).unwrap();
    let wf = WORKFLOW.replace("\r\n", "\n").replace("Short and polite, in Traditional Chinese.", "Greet Lin Mei. See https://seller.shopee.tw/item/1?shop_id=123&token=abc#x for the shop. Short and polite.");
    wfiles::save_draft(root, "mochi", "new-order", &wf).unwrap();
}

#[test]
fn private_things_are_stripped_or_flagged_and_nothing_else_leaves() {
    let root = root("export");
    fake_helper(&root);
    let d = draft(&root, "mochi", "Mochi", "Fake Seller", DAY).unwrap();
    let text = all_text(&d.files);
    assert!(!text.contains("shop_id") && !text.contains("token=abc") && !text.contains("#x"), "query and fragment cut:\n{text}");
    assert!(text.contains("https://seller.shopee.tw/item/1"), "the link itself stays");
    assert!(!text.contains("Lin Mei") && text.contains("Greet the buyer."), "the name in People became the buyer");
    assert!(!text.contains("Buy secret milk") && !text.contains("regular buyer"), "no todos, no people notes");
    assert!(!text.contains("buyer.fake@example.com") || d.suspects.iter().any(|s| s.why.contains("email")), "the email is gone or flagged");
    let phone = d.suspects.iter().find(|s| s.why.contains("number")).expect("the phone number is flagged");
    assert_eq!(phone.path, "helper.md");
    assert!(d.files.contains_key("notes/shop.md") && d.files["notes/shop.md"].starts_with("# Shop"));
    assert!(d.files["helper.md"].contains("- Ignore likes"));
    assert!(d.problems.is_empty(), "{:?}", d.problems);
    assert!(d.files.keys().all(|p| !p.contains("chat") && p != "SIGNED.md"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_scan_reads_hints_words_and_samples_and_a_fixed_key_survives_edits() {
    let mut f = base();
    f.insert("workflows/new-order/samples/two.txt".into(), "FAKE: call 0987654321".into());
    f.insert("workflows/new-order/workflow.md".into(), f["workflows/new-order/workflow.md"].replace("Never promise", "Ask Wang Xiao. Never promise"));
    let s = suspects(&f);
    assert!(s.iter().any(|s| s.path.ends_with("two.txt")));
    assert!(s.iter().any(|s| s.why.contains("name")));
    let before = s.iter().find(|s| s.path.ends_with("two.txt")).unwrap().key.clone();
    f.insert("helper.md".into(), format!("{}\n", f["helper.md"]));
    assert_eq!(suspects(&f).iter().find(|s| s.path.ends_with("two.txt")).unwrap().key, before);
    // The only thing the plain fixture lists is its watch words, which the seller always has to look at.
    assert!(suspects(&base()).iter().all(|s| s.why.contains("watch words")), "{:?}", suspects(&base()));
}

#[test]
fn id_looking_links_are_flagged() {
    let mut f = base();
    f.insert("notes/shop.md".into(), "# Shop\n\nsee https://shop.example.com/store/84736251/page\n".into());
    assert!(suspects(&f).iter().any(|s| s.why.contains("id")));
}

#[test]
fn chinese_names_addresses_line_ids_and_watch_words_are_suspects() {
    let mut f = base();
    f.insert("notes/x.md".into(), "# X\n".into());
    f.insert("helper.md".into(), format!("{}\n我是王小明，店在台北市信義路五段7號\nLINE ID: ren_shop\n客人陳美玲每週三取貨\n0912-345-678\nwords: wang, shop\n", f["helper.md"]));
    let why: Vec<String> = suspects(&f).into_iter().map(|s| s.why).collect();
    for want in ["name in Chinese", "an address", "account id", "mobile number", "watch words"] {
        assert!(why.iter().any(|w| w.contains(want)), "{want}: {why:?}");
    }
}

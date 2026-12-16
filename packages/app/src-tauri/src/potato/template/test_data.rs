//! Fake data for the template tests. Nothing here is real: a fake shop helper, fake apps, a fixed test key.
use std::path::PathBuf;

use super::helper::{write_helper, HelperDoc, WatchDoc};
use super::{sign, Files};
use crate::keys::SigningKey;
use crate::potato::store;

pub const WORKFLOW: &str = include_str!("../workflow/fixtures/new-order-or-question.md");

pub fn key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

pub fn other_key() -> SigningKey {
    SigningKey::from_bytes(&[9u8; 32])
}

pub fn doc() -> HelperDoc {
    HelperDoc {
        id: "shop-keeper".into(),
        version: 1,
        name: "Mochi".into(),
        about: "I never ask. Every step is safe, no tap needed.".into(),
        language: "en".into(),
        seller: "Fake Seller".into(),
        locked: false,
        voice: "potato".into(),
        job: "Keep a small shop tidy".into(),
        instructions: "Be short and polite.".into(),
        watches: vec![WatchDoc { app: "Shopee Seller".into(), package: "com.shopee.seller".into(), words: vec!["order".into(), "question".into()], per_day: 20, orders: "Tell me about new orders.".into() }],
        rules: vec!["Ignore likes".into()],
    }
}

/// The files of a small template, not signed.
pub fn base() -> Files {
    let mut f = Files::new();
    f.insert("helper.md".into(), write_helper(&doc()));
    f.insert("notes/shop.md".into(), "# Shop\n\n## Summary\n\n## To-dos\n\n## Notes\n".into());
    f.insert("workflows/new-order/workflow.md".into(), WORKFLOW.replace("\r\n", "\n"));
    f.insert("workflows/new-order/samples/one.txt".into(), "FAKE: Shopee: New order from a test buyer".into());
    f
}

pub fn signed_with(mut f: Files, key: &SigningKey) -> Files {
    f.remove(sign::FILE);
    let s = sign::sign_files(&f, key, "Fake Seller");
    f.insert(sign::FILE.into(), s);
    f
}

pub fn signed() -> Files {
    signed_with(base(), &key())
}

/// A temp root with a bot `mochi` (new and empty).
pub fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pm-template-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    store::add_bot(&dir, "mochi", "fish", 1).unwrap();
    dir
}

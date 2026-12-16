use super::sign::*;
use super::test_data::*;
use super::Files;

#[test]
fn a_good_signature_verifies_and_names_the_seller() {
    let s = verify(&signed()).unwrap();
    assert_eq!(s.name, "Fake Seller");
    assert_eq!(s.key.len(), 43);
}

#[test]
fn a_changed_byte_an_extra_file_or_a_missing_file_is_refused() {
    let good = signed();
    let mut changed: Files = good.clone();
    changed.get_mut("notes/shop.md").unwrap().push(' ');
    assert!(verify(&changed).is_err());
    let mut extra = good.clone();
    extra.insert("notes/other.md".into(), "# Other\n".into());
    assert!(verify(&extra).is_err());
    let mut missing = good.clone();
    missing.remove("notes/shop.md");
    assert!(verify(&missing).is_err());
    let mut unsigned = good.clone();
    unsigned.remove(FILE);
    assert!(verify(&unsigned).is_err());
}

#[test]
fn the_seller_name_or_key_cannot_be_swapped_after_signing() {
    let mut f = signed();
    let s = f[FILE].replace("seller: Fake Seller", "seller: Someone Else");
    f.insert(FILE.into(), s);
    assert!(verify(&f).is_err());
    let theirs = signed_with(base(), &other_key());
    let mut f = signed();
    // the other seller's key line with this seller's signature
    let key_line = |t: &str| t.lines().nth(1).unwrap().to_string();
    let swapped = f[FILE].replace(&key_line(&f[FILE]), &key_line(&theirs[FILE]));
    f.insert(FILE.into(), swapped);
    assert!(verify(&f).is_err());
}

#[test]
fn a_pinned_id_refuses_another_key() {
    let root = root("pin_key");
    let a = verify(&signed()).unwrap();
    let b = verify(&signed_with(base(), &other_key())).unwrap();
    check_pin(&root, "shop-keeper", &a.key).unwrap();
    pin(&root, "shop-keeper", &a.key).unwrap();
    pin(&root, "shop-keeper", &a.key).unwrap();
    assert!(check_pin(&root, "shop-keeper", &b.key).is_err());
    assert!(pin(&root, "shop-keeper", &b.key).is_err());
    check_pin(&root, "another-id", &b.key).unwrap();
    assert_eq!(std::fs::read_to_string(root.join("templates").join("sellers.md")).unwrap().lines().count(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_seller_name_with_hidden_marks_or_too_long_is_refused_and_a_known_id_with_another_key_names_both_keys() {
    let long = "x".repeat(41);
    for name in [long.as_str(), "Real\u{202E}Seller", ""] {
        let mut f = base();
        let text = super::sign::sign_files(&f, &key(), name);
        f.insert(super::sign::FILE.into(), text);
        assert!(super::sign::verify(&f).is_err(), "{name:?}");
    }
    let root = root("pin");
    super::sign::pin(&root, "shop-keeper", "AAAAAAAAAAAAAAAA").unwrap();
    let e = super::sign::check_pin(&root, "shop-keeper", "BBBBBBBBBBBBBBBB").unwrap_err();
    assert!(e.contains("AAAAAAAAAA") && e.contains("BBBBBBBBBB") && e.contains("same seller"), "{e}");
    let _ = std::fs::remove_dir_all(root);
}

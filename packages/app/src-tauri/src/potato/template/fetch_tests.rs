use std::cell::RefCell;
use std::net::IpAddr;

use super::fetch::*;
use super::pack::{pack, sha256};
use super::test_data::*;

struct Fake(RefCell<Vec<String>>, Vec<u8>);
impl Get for Fake {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        self.0.borrow_mut().push(url.to_string());
        Ok(self.1.clone())
    }
}

fn ok_link() -> (String, String) {
    let text = pack(&signed());
    let h = sha256(&text);
    (format!("https://files.example.com/shop.potato-template.txt#potato-sha256={h}"), text)
}

#[test]
fn only_https_links_with_a_hash_and_a_site_name_are_accepted() {
    let (link, _) = ok_link();
    let h = link.rsplit('=').next().unwrap();
    assert!(parse_link(&link).is_ok());
    for bad in [
        format!("http://files.example.com/x#potato-sha256={h}"),
        format!("https://127.0.0.1/x#potato-sha256={h}"),
        format!("https://localhost/x#potato-sha256={h}"),
        format!("https://10.0.0.5/x#potato-sha256={h}"),
        format!("https://2130706433/x#potato-sha256={h}"),
        format!("https://[::1]/x#potato-sha256={h}"),
        format!("https://user@files.example.com/x#potato-sha256={h}"),
        format!("https://files.example.com:8080/x#potato-sha256={h}"),
        "https://files.example.com/x".to_string(),
        "https://files.example.com/x#potato-sha256=abc".to_string(),
        format!("ftp://files.example.com/x#potato-sha256={h}"),
        format!("file:///c:/x#potato-sha256={h}"),
    ] {
        assert!(parse_link(&bad).is_err(), "{bad}");
    }
}

#[test]
fn a_code_has_a_hash_and_a_name_and_no_file() {
    let (_, text) = ok_link();
    let code = share_text(None, &sha256(&text), "shop-keeper").unwrap();
    let l = parse_link(&code).unwrap();
    assert_eq!((l.url.clone(), l.name.as_deref()), (None, Some("shop-keeper")));
    assert!(fetch_with(&l, &Fake(Default::default(), vec![])).is_err());
    assert!(parse_link("potato-template:name=x").is_err());
    assert_eq!(read_file_text(&text, &l), Ok(()));
}

fn read_file_text(text: &str, l: &Link) -> Result<(), String> {
    checked_text(text.as_bytes().to_vec(), Some(&l.hash)).map(|_| ())
}

#[test]
fn the_hash_is_checked_before_the_text_is_returned() {
    let (link, text) = ok_link();
    let l = parse_link(&link).unwrap();
    let fake = Fake(Default::default(), text.clone().into_bytes());
    assert_eq!(fetch_with(&l, &fake).unwrap(), text);
    assert_eq!(fake.0.borrow().len(), 1);
    let swapped = Fake(Default::default(), format!("{text} ").into_bytes());
    assert!(fetch_with(&l, &swapped).unwrap_err().contains("not the one the seller shared"));
    assert!(fetch_with(&l, &Fake(Default::default(), vec![0xff, 0xfe])).is_err());
    assert!(checked_text(vec![b'x'; super::pack::MAX_PACK + 1], None).is_err());
}

#[test]
fn private_and_reserved_addresses_are_not_public() {
    for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "0.0.0.0", "100.64.0.1", "224.0.0.1", "255.255.255.255", "::1", "fe80::1", "fc00::1", "::ffff:127.0.0.1", "64:ff9b::7f00:1", "::"] {
        assert!(!is_public(ip.parse::<IpAddr>().unwrap()), "{ip}");
    }
    for ip in ["8.8.8.8", "93.184.216.34", "2606:4700:4700::1111"] {
        assert!(is_public(ip.parse::<IpAddr>().unwrap()), "{ip}");
    }
}

#[test]
fn a_file_is_read_as_a_plain_capped_file() {
    let (_, text) = ok_link();
    let dir = std::env::temp_dir().join(format!("pm-template-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("shop.potato-template.txt");
    std::fs::write(&p, &text).unwrap();
    assert_eq!(read_file(&p, Some(&sha256(&text))).unwrap(), text);
    assert!(read_file(&p, Some("00")).is_err());
    assert!(read_file(&dir, None).is_err(), "a folder is not a file");
    assert!(read_file(&dir.join("missing.txt"), None).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn six_to_four_is_unpacked_and_teredo_and_the_old_ranges_are_refused() {
    use super::fetch::is_public;
    let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
    assert!(!is_public(ip("2002:7f00:1::1")), "6to4 of 127.0.0.1");
    assert!(!is_public(ip("2002:c0a8:101::1")), "6to4 of 192.168.1.1");
    assert!(is_public(ip("2002:0808:0808::1")), "6to4 of 8.8.8.8 is public");
    assert!(!is_public(ip("2001:0:4136:e378:8000:63bf:3fff:fdd2")), "Teredo");
    assert!(!is_public(ip("::7f00:1")) && !is_public(ip("fec0::1")) && !is_public(ip("100::1")));
    assert!(is_public(ip("2606:4700:4700::1111")));
}

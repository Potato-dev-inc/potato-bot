//! Getting a pack from a link or a code, and reading one from a file. Everything here returns TEXT that is only data: the hash is
//! checked BEFORE `pack::body` reads it, so a swapped file never reaches the parser.
//!
//! The share text is `<https link to the pack>#potato-sha256=<hex>` (the seller hosts the file anywhere) or, with no host,
//! `potato-template:sha256=<hex>;name=<slug>` (the QR; the file comes in any chat and its hash must equal the code).
//! A link without the hash is refused. The fetch: https only, a host name (never an address), every address it resolves to must be
//! public (not loopback, private, link-local or reserved), no redirect, 20 seconds, at most `MAX_PACK` bytes.
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use super::pack::{sha256, MAX_PACK};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// None for a code: the file comes from somewhere else.
    pub url: Option<String>,
    pub hash: String,
    pub name: Option<String>,
}

fn hash_ok(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Reads what a person pasted: a link with `#potato-sha256=` or a `potato-template:` code.
pub fn parse_link(text: &str) -> Result<Link, String> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("potato-template:") {
        let mut hash = None;
        let mut name = None;
        for part in rest.split(';') {
            match part.split_once('=') {
                Some(("sha256", h)) if hash_ok(h) => hash = Some(h.to_string()),
                Some(("name", n)) if !n.is_empty() && n.len() <= 48 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') => name = Some(n.to_string()),
                _ => return Err("That code is not a template code.".into()),
            }
        }
        return Ok(Link { url: None, hash: hash.ok_or("That code has no hash, so it cannot be checked.")?, name });
    }
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) || text.len() > 2000 {
        return Err("That is not a link.".into());
    }
    let (url, frag) = text.split_once('#').ok_or("This link has no check code (#potato-sha256=...), so I cannot tell if the file is the one the seller made. Ask the seller for the full link.")?;
    let hash = frag.strip_prefix("potato-sha256=").filter(|h| hash_ok(h)).ok_or("The check code after # is not right.")?;
    let rest = url.strip_prefix("https://").ok_or("Only https:// links are opened.")?;
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    check_host(authority)?;
    Ok(Link { url: Some(url.to_string()), hash: hash.to_string(), name: None })
}

/// A host NAME on the default port: no user name, no port, no IP address, no `localhost`.
fn check_host(authority: &str) -> Result<(), String> {
    let no = |m: &str| Err(m.to_string());
    if authority.is_empty() || authority.contains(['@', ':', '[', ']']) {
        return no("That link has a user name, a port or an address in it, so it is not opened.");
    }
    let labels: Vec<&str> = authority.split('.').collect();
    let named = labels.len() >= 2 && labels.iter().all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !l.starts_with('-') && !l.ends_with('-'));
    // `1.2.3.4`, `0x7f.1` and `2130706433` are all numbers: a name needs a letter in its last label.
    if !named || !labels.last().is_some_and(|l| l.bytes().any(|b| b.is_ascii_alphabetic())) || authority.eq_ignore_ascii_case("localhost") || authority.to_ascii_lowercase().ends_with(".localhost") {
        return no("That link points at an address, not a web site name, so it is not opened.");
    }
    Ok(())
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let [x, y, z, _] = a.octets();
    !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || a.is_documentation()
        || x == 0 || x >= 240 || (x == 100 && (64..128).contains(&y)) || (x == 192 && y == 0 && z == 0) || (x == 198 && (y == 18 || y == 19)))
}

fn public_v6(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = a.segments();
    // 64:ff9b::/96 (NAT64) carries an IPv4 address in its last 32 bits.
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return public_v4(Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8));
    }
    // 6to4 (2002::/16) carries an IPv4 address in bits 16..48; Teredo (2001::/32), IPv4-compatible (::/96), site-local (fec0::/10) and discard (100::/64) are refused.
    if s[0] == 0x2002 {
        return public_v4(Ipv4Addr::new((s[1] >> 8) as u8, s[1] as u8, (s[2] >> 8) as u8, s[2] as u8));
    }
    if (s[0] == 0x2001 && s[1] == 0) || s[..6] == [0; 6] || (s[0] & 0xffc0) == 0xfec0 || (s[0] == 0x100 && s[1..4] == [0, 0, 0]) {
        return false;
    }
    !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80 || s[0] == 0x2001 && s[1] == 0x0db8)
}

/// Resolves a name for the connection and refuses when ANY address it gives is not public (the check and the connection use the
/// same answer, so the name cannot be swapped between them).
struct PublicOnly;

impl ureq::Resolver for PublicOnly {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
        let addrs: Vec<SocketAddr> = netloc.to_socket_addrs()?.collect();
        if addrs.is_empty() || addrs.iter().any(|a| !is_public(a.ip())) {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "that name points to a private address"));
        }
        Ok(addrs)
    }
}

/// How bytes are fetched. The real one is `Web`; tests give their own, so no test opens a connection.
pub trait Get {
    fn get(&self, url: &str) -> Result<Vec<u8>, String>;
}

pub struct Web;

impl Get for Web {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        let agent = ureq::AgentBuilder::new().https_only(true).redirects(0).resolver(PublicOnly).timeout(Duration::from_secs(20)).build();
        let resp = agent.get(url).call().map_err(|_| "Could not get the file from that link.".to_string())?;
        if resp.status() != 200 {
            return Err("That link did not give the file (it may have moved).".into());
        }
        let mut bytes = Vec::new();
        resp.into_reader().take(MAX_PACK as u64 + 1).read_to_end(&mut bytes).map_err(|_| "The file could not be read from that link.".to_string())?;
        Ok(bytes)
    }
}

/// The text of a pack whose hash is `hash`: too big, not text or another hash all refuse, before anything reads it.
pub fn checked_text(bytes: Vec<u8>, hash: Option<&str>) -> Result<String, String> {
    if bytes.len() > MAX_PACK {
        return Err("That file is too big to be a template.".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "That file is not text.".to_string())?;
    if hash.is_some_and(|h| sha256(&text) != h) {
        return Err("The file is not the one the seller shared (its check code is different). It was not opened.".into());
    }
    Ok(text)
}

/// A link, fetched and checked.
pub fn fetch_with(link: &Link, web: &dyn Get) -> Result<String, String> {
    let url = link.url.as_deref().ok_or("A code has no file to get. Open the file the seller sent you.")?;
    checked_text(web.get(url)?, Some(&link.hash))
}

pub fn fetch(link: &Link) -> Result<String, String> {
    fetch_with(link, &Web)
}

/// A file the person picked: a plain file (not a link), at most `MAX_PACK` bytes. `hash`: the code it must match, if one was given.
pub fn read_file(path: &Path, hash: Option<&str>) -> Result<String, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| "That file could not be opened.".to_string())?;
    if !meta.is_file() {
        return Err("That is not a file.".into());
    }
    if meta.len() > MAX_PACK as u64 {
        return Err("That file is too big to be a template.".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|_| "That file could not be opened.".to_string())?.take(MAX_PACK as u64 + 1).read_to_end(&mut bytes).map_err(|_| "That file could not be read.".to_string())?;
    checked_text(bytes, hash)
}

/// The text a seller shares: their own https link with the check code, or the code alone.
pub fn share_text(url: Option<&str>, hash: &str, name: &str) -> Result<String, String> {
    match url.map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => {
            let link = parse_link(&format!("{}#potato-sha256={hash}", u.split('#').next().unwrap_or(u)))?;
            Ok(format!("{}#potato-sha256={}", link.url.unwrap_or_default(), link.hash))
        }
        None => Ok(format!("potato-template:sha256={hash};name={name}")),
    }
}

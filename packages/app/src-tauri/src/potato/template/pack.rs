//! The one pack file of a template, and the ONE place a pack is read. `open` tells a free pack from a locked one (a locked pack is
//! `locked.md` + `body/part-NN.txt` + `SIGNED.md`: the open header, the encrypted inner pack, the seller's signature over both).
//! `body` is `open` for callers that cannot take a locked pack: it refuses one. `unlock` is the only decryption, and the frame
//! reader `parse_frame` is shared by the outer and the inner pack, so every file of either goes through the same path and cap checks.
//!
//! Text, UTF-8, named `<slug>.potato-template.txt`:
//!   `potato-template 1\n`, then per file `=== file <path> <bytes>\n` + exactly `<bytes>` bytes + `\n`, then `=== end\n`.
//! Length-framed: a file's own text can never fake a header, because the reader skips exactly `<bytes>` bytes.
//! Anything else (a bad path, a duplicate, a cap, text after the end, a link or an archive) refuses the whole pack: nothing is
//! kept. The sha256 of the whole pack text is its identity (the link and the QR carry it).
use super::{sign, Files};

pub const MAX_FILES: usize = 200;
pub const MAX_FILE: usize = 64 * 1024;
pub const MAX_TOTAL: usize = 1024 * 1024;
/// The parts of a locked pack together (base64 of the inner pack: 4/3 of its largest size, plus the nonce and tag).
pub const MAX_LOCKED_TOTAL: usize = 1_450_000;
/// One `body/part-NN.txt`.
pub const MAX_PART: usize = 60_000;
pub const MAX_PARTS: usize = 24;
/// The inner pack of a locked template holds `locked: yes` (one byte longer than `no`) and its own signature, so it may be this much
/// longer than a free pack: any template a free pack takes can be locked.
const INNER_MARGIN: usize = 1024;
/// The most bytes of a pack that is read at all (a free pack, or the outer file of a locked one).
pub const MAX_PACK: usize = 1_536_000;
/// The most text a free pack (or the inner pack of a locked one) may have: its files plus their header lines.
pub const MAX_FREE_PACK: usize = MAX_TOTAL + MAX_FILES * 128 + 64;
const HEAD: &str = "potato-template 1\n";
/// A free pack that says `locked: yes` is not a real locked pack: it is refused.
pub const LOCKED_MSG: &str = "This pack says it is locked, but it is not a locked pack. It was not opened.";
#[cfg(test)]
pub const NEEDS_KEY: &str = "This template is locked. Enter the key from the seller.";

/// sha256 (hex) of a text.
pub fn sha256(text: &str) -> String {
    crate::potato::workflow::text_hash(text)
}

/// `a`, `a/b.md`, `workflows/new-order/samples/one.txt`: 1 to 4 segments of `[a-z0-9_-]`, the last ends `.md` or `.txt`, nothing else.
/// `SIGNED.md` is the one name with capitals.
pub fn path_ok(p: &str) -> bool {
    if p == "SIGNED.md" {
        return true;
    }
    let segs: Vec<&str> = p.split('/').collect();
    let word = |s: &str| !s.is_empty() && s.len() <= 48 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    let Some((last, dirs)) = segs.split_last() else { return false };
    if segs.len() > 4 || !dirs.iter().all(|d| word(d)) {
        return false;
    }
    // Windows device names (`con.md`, `aux/x.md`, `com1.txt`) are refused in any segment.
    let device = |s: &str| matches!(s, "con" | "prn" | "aux" | "nul") || ((s.starts_with("com") || s.starts_with("lpt")) && s.len() == 4 && s.as_bytes()[3].is_ascii_digit());
    last.rsplit_once('.').is_some_and(|(stem, ext)| word(stem) && !device(stem) && matches!(ext, "md" | "txt")) && !dirs.iter().any(|d| device(d))
}

/// Files to the pack text. Only for files made by this app (the caps are checked again by `body`).
pub fn pack(files: &Files) -> String {
    let mut out = String::from(HEAD);
    for (path, text) in files {
        out.push_str(&format!("=== file {path} {}\n{text}\n", text.len()));
    }
    out.push_str("=== end\n");
    out
}

fn refuse(why: &str) -> String {
    format!("This is not a template file I can open: {why}. Nothing was made.")
}

/// The text of a pack to its files (frame only: paths, sizes, duplicates). `max_total` and `max_text` are the caps of the kind of pack.
fn parse_frame(text: &str, max_total: usize, max_text: usize) -> Result<Files, String> {
    if text.len() > max_text {
        return Err(refuse("it is too big"));
    }
    let mut rest = text.strip_prefix(HEAD).ok_or_else(|| refuse("it does not start with 'potato-template 1'"))?;
    let mut files = Files::new();
    let mut total = 0usize;
    loop {
        let (line, after) = rest.split_once('\n').ok_or_else(|| refuse("it ends too early"))?;
        if line == "=== end" {
            if !after.is_empty() {
                return Err(refuse("there is more text after the end"));
            }
            break;
        }
        let head = line.strip_prefix("=== file ").ok_or_else(|| refuse("a file header is damaged"))?;
        let (path, n) = head.rsplit_once(' ').ok_or_else(|| refuse("a file header is damaged"))?;
        // A plain decimal only: no sign, no spaces, no leading zeros.
        let n: usize = (!n.is_empty() && n.len() <= 7 && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0')))
            .then(|| n.parse().ok())
            .flatten()
            .ok_or_else(|| refuse("a file size is not a number"))?;
        if !path_ok(path) {
            return Err(refuse(&format!("'{}' is not an allowed file name (only .md and .txt, inside the template)", path.chars().take(60).collect::<String>())));
        }
        if files.contains_key(path) {
            return Err(refuse("a file name is there twice"));
        }
        if files.len() >= MAX_FILES {
            return Err(refuse("it has more than 200 files"));
        }
        if n > MAX_FILE {
            return Err(refuse("a file is longer than 64 KB"));
        }
        total += n;
        if total > max_total {
            return Err(refuse("the files are longer than 1 MB together"));
        }
        if after.len() < n + 1 || !after.is_char_boundary(n) || after.as_bytes()[n] != b'\n' {
            return Err(refuse("a file is shorter or longer than its header says"));
        }
        files.insert(path.to_string(), after[..n].to_string());
        rest = &after[n + 1..];
    }
    Ok(files)
}

/// The open header of a locked pack: what the buyer may read before a key is asked for.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LockHead {
    pub id: String,
    pub version: u32,
    pub name: String,
    pub about: String,
    pub language: String,
    pub seller: String,
}

/// A locked pack that passed the outer checks: its signature is good and `key` is the seller key that signed it.
#[derive(Clone, Debug)]
pub struct LockedPack {
    /// `locked.md`, `SIGNED.md` and the parts, as read.
    pub files: Files,
    pub head: LockHead,
    /// base64url of the seller's public key (from the verified `SIGNED.md`).
    pub key: String,
}

pub enum Opened {
    Free(Files),
    Locked(LockedPack),
}

const LOCKED_FILE: &str = "locked.md";
const HEAD_KEYS: [&str; 6] = ["id", "version", "name", "about", "language", "seller"];

fn part_name(n: usize) -> String {
    format!("body/part-{n:02}.txt")
}

/// Runs of white space are one space: the header is one line per field, so this is the form that is bound and compared.
fn one(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn head_text(h: &LockHead) -> String {
    format!("---\nid: {}\nversion: {}\nname: {}\nabout: {}\nlanguage: {}\nseller: {}\n---\n", h.id, h.version, one(&h.name), one(&h.about), one(&h.language), one(&h.seller))
}

/// Strict: exactly these six lines in this order, the same limits as `helper.md`'s header, no hidden characters.
fn parse_head(text: &str) -> Result<LockHead, String> {
    let bad = |why: &str| refuse(&format!("the lock header is not right ({why})"));
    if super::helper::hidden(text) {
        return Err(bad("hidden characters"));
    }
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() != 8 || lines[0] != "---" || lines[7] != "---" {
        return Err(bad("wrong shape"));
    }
    let mut v: Vec<&str> = Vec::new();
    for (i, k) in HEAD_KEYS.iter().enumerate() {
        v.push(lines[i + 1].strip_prefix(&format!("{k}: ")).ok_or_else(|| bad(&format!("missing {k}")))?);
    }
    let h = LockHead { id: v[0].into(), version: v[1].parse().unwrap_or(0), name: v[2].into(), about: v[3].into(), language: v[4].into(), seller: v[5].into() };
    let lang_ok = !h.language.is_empty() && h.language.len() <= 16 && h.language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !super::helper::id_ok(&h.id) || !(1..=9999).contains(&h.version) || h.version.to_string() != v[1] || h.name.is_empty() || h.name.chars().count() > crate::potato::bot_settings::MAX_NAME_CHARS || h.seller.is_empty() || h.seller.chars().count() > super::helper::MAX_SELLER || h.about.chars().count() > super::helper::MAX_ABOUT || !lang_ok {
        return Err(bad("a value is not allowed"));
    }
    Ok(h)
}

/// A pack text to a free pack or a locked one (checked as far as it can be without the key). The ONE reader.
pub fn open(text: &str) -> Result<Opened, String> {
    let files = parse_frame(text, MAX_LOCKED_TOTAL, MAX_PACK)?;
    if !files.contains_key(LOCKED_FILE) {
        if text.len() > MAX_FREE_PACK || files.values().map(String::len).sum::<usize>() > MAX_TOTAL {
            return Err(refuse("the files are longer than 1 MB together"));
        }
        // A free pack that claims to be locked is refused (the lock is real only in a locked pack).
        if let Some(h) = files.get("helper.md") {
            let front: Vec<&str> = h.lines().skip(1).take_while(|l| l.trim() != "---").collect();
            if front.iter().any(|l| l.split_once(':').is_some_and(|(k, v)| k.trim() == "locked" && v.trim() != "no")) {
                return Err(LOCKED_MSG.to_string());
            }
        }
        return Ok(Opened::Free(files));
    }
    // A locked pack holds exactly: the header, the signature and parts 01..N in order.
    let parts = files.len().saturating_sub(2);
    let names_ok = (1..=MAX_PARTS).contains(&parts) && files.contains_key(sign::FILE) && (1..=parts).all(|n| files.get(&part_name(n)).is_some_and(|p| !p.is_empty() && p.len() <= MAX_PART));
    if !names_ok {
        return Err(refuse("the locked file is not made right"));
    }
    let head = parse_head(&files[LOCKED_FILE])?;
    let seller = sign::verify(&files)?;
    if seller.name != head.seller {
        return Err(refuse("the seller name in the lock header is not the signed one"));
    }
    Ok(Opened::Locked(LockedPack { files, head, key: seller.key }))
}

/// The pack text to its files, or a refusal. A locked pack is refused: it needs `unlock`. Reads nothing from the file's text as a header.
#[cfg(test)]
pub fn body(text: &str) -> Result<Files, String> {
    match open(text)? {
        Opened::Free(f) => Ok(f),
        Opened::Locked(_) => Err(NEEDS_KEY.to_string()),
    }
}

fn aad(id: &str, version: u32, key: &str) -> Vec<u8> {
    format!("pm/potato-template-lock/v1\n{id}\n{version}\n{key}").into_bytes()
}

/// The inner files with their own header checked against the outer one: the same id and version, the same name, about, language and
/// seller, `locked: yes`, and the inner `SIGNED.md` signed by the same seller key.
fn check_inner(inner: Files, outer: &LockedPack) -> Result<Files, String> {
    let bad = |why: &str| refuse(&format!("the unlocked template does not match its lock header ({why})"));
    let helper = super::helper::parse_helper(inner.get("helper.md").ok_or_else(|| bad("no helper.md"))?).map_err(|e| bad(&e[0].to_string()))?;
    let h = &outer.head;
    if (&helper.id, helper.version, one(&helper.name), one(&helper.about), one(&helper.language), &helper.seller) != (&h.id, h.version, one(&h.name), one(&h.about), one(&h.language), &h.seller) {
        return Err(bad("the header was changed"));
    }
    if !helper.locked {
        return Err(bad("the helper does not say it is locked"));
    }
    if sign::verify(&inner)?.key != outer.key {
        return Err(bad("another seller key"));
    }
    Ok(inner)
}

/// Opens a locked pack with its content key. Any changed part, a wrong key, or a header that does not match is a refusal.
pub fn unlock(lp: &LockedPack, key: &[u8; 32]) -> Result<Files, String> {
    let bad = || refuse("the key does not open this template, or the file was changed");
    let parts = lp.files.len() - 2;
    let joined: String = (1..=parts).map(|n| lp.files[&part_name(n)].as_str()).collect();
    let raw = crate::keys::crypto::unb64(&joined).filter(|r| r.len() > 24 + 16).ok_or_else(bad)?;
    let plain = crate::secure_core::crypto::open_unpadded(key, &raw[..24], &aad(&lp.head.id, lp.head.version, &lp.key), &raw[24..]).map_err(|_| bad())?;
    let text = String::from_utf8(plain).map_err(|_| bad())?;
    let inner = parse_frame(&text, MAX_TOTAL + INNER_MARGIN, MAX_FREE_PACK + INNER_MARGIN)?;
    check_inner(inner, lp)
}

/// For sellers: the free files (reviewed, not yet signed) to a locked pack text. `helper.md` is changed to `locked: yes`, the inner
/// pack is signed, sealed with `key` and cut into parts, and the outer header and signature are made. `signer` is the seller key.
pub fn lock(files: &Files, key: &[u8; 32], signer: &crate::keys::SigningKey) -> Result<String, String> {
    let mut inner = files.clone();
    inner.remove(sign::FILE);
    let helper = inner.get("helper.md").ok_or("There is no helper.md.")?;
    if !helper.contains("\nlocked: no\n") {
        return Err("helper.md must say 'locked: no' before it is locked.".into());
    }
    inner.insert("helper.md".into(), helper.replacen("\nlocked: no\n", "\nlocked: yes\n", 1));
    let doc = super::helper::parse_helper(&inner["helper.md"]).map_err(|e| e[0].to_string())?;
    let signed = sign::sign_files(&inner, signer, &doc.seller);
    inner.insert(sign::FILE.into(), signed);
    let inner_text = pack(&inner);
    if inner_text.len() > MAX_FREE_PACK + INNER_MARGIN || inner.values().map(String::len).sum::<usize>() > MAX_TOTAL + INNER_MARGIN {
        return Err("This template is too big to lock.".into());
    }
    let seller_key = crate::keys::crypto::b64(&crate::secure_core::sign::public_of(signer));
    let (nonce, ct) = crate::secure_core::crypto::seal_unpadded(key, &aad(&doc.id, doc.version, &seller_key), inner_text.as_bytes()).map_err(|e| e.0.to_string())?;
    let encoded = crate::keys::crypto::b64(&[nonce.as_slice(), ct.as_slice()].concat());
    let mut outer = Files::new();
    let mut n = 0;
    for chunk in encoded.as_bytes().chunks(MAX_PART) {
        n += 1;
        outer.insert(part_name(n), String::from_utf8_lossy(chunk).into_owned());
    }
    if n > MAX_PARTS {
        return Err("This template is too big to lock.".into());
    }
    let head = LockHead { id: doc.id, version: doc.version, name: doc.name, about: doc.about, language: doc.language, seller: doc.seller.clone() };
    outer.insert(LOCKED_FILE.into(), head_text(&head));
    let signed = sign::sign_files(&outer, signer, &doc.seller);
    outer.insert(sign::FILE.into(), signed);
    let text = pack(&outer);
    // What was just made must open as a locked pack (a seller can never ship a file the app itself refuses).
    match open(&text)? {
        // The whole way back, with the content key: a seller never publishes a version no buyer can unlock.
        Opened::Locked(lp) => unlock(&lp, key).map(|_| text),
        Opened::Free(_) => Err("The locked file was not made right.".into()),
    }
}

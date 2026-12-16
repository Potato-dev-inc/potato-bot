//! Handoff files: `<potato folder>/handoff/connections.json` (one entry per outside connection, the key only as a hash)
//! and `<potato folder>/handoff/jobs.json`. Every function takes the folder and the time, so tests need no app. A read
//! and the write after it happen under the one `files_lock`; a damaged file is an error and is never written over.

use std::path::{Path, PathBuf};

use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::potato::store::{self as pstore, files_lock, StoreError, StoreResult};

pub const MAX_TOTAL: usize = 20_000;
pub const MAX_TITLE: usize = 200;
pub const MAX_DEADLINE: usize = 100;
pub const MAX_TO: usize = 80;
pub const MAX_LINKS: usize = 10;
pub const MAX_LINK: usize = 500;
pub const MAX_GROUP: usize = 60;
pub const MAX_ROLES: usize = 10;
pub const MAX_ROLE: usize = 200;
pub const MAX_ANSWER: usize = 4000;
pub const MAX_NAME: usize = 60;
/// Accepted requests a connection may make in one local day.
pub const DAILY: u32 = 10;
pub const MAX_CONNS: usize = 20;
/// Answers (the other AI's and the owner's) one job takes before a further question stops it.
pub const MAX_ANSWERS: u32 = 5;
pub const KEEP_JOBS: usize = 200;
/// A job that says `working` for longer than this has lost its run.
pub const STALE_MS: i64 = 30 * 60 * 1000;
const REASON_STALE: &str = "The bot took too long without an answer. You can try again.";
const REASON_CLOSED: &str = "The app was closed while the bot worked. You can try again.";
const REASON_REMOVED: &str = "The connection was removed.";
const TOUCH_MS: i64 = 60_000;

// ---- text -----------------------------------------------------------------------------------------------------

pub fn banned(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(c, '\u{AD}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0D}' | '\u{FEFF}' | '\u{FFA0}' | '\u{E0000}'..='\u{E0FFF}')
}

/// Outside text without control, direction and invisible characters (a newline and a tab stay), trimmed: what the bot reads is
/// what the owner sees on the card. U+FE0E/FE0F stay (they pick the look of an emoji).
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !banned(*c)).collect::<String>().trim().to_string()
}

/// The same, as one line.
pub fn one_line(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- keys -----------------------------------------------------------------------------------------------------

/// `ph_` and 64 lowercase hex digits (32 random bytes).
pub fn mint_key() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("ph_{}", hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_key(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes()))
}

pub fn key_shape(key: &str) -> bool {
    key.strip_prefix("ph_").is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// A fresh 32-hex id (jobs, connections) or a run id.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex(&bytes)
}

/// `handoff-` and 16 hex digits: the id of one run (the service tells these from a Space's deliveries by the prefix).
pub fn new_run_id() -> String {
    format!("handoff-{}", &new_id()[..16])
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// ---- types ----------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Conn {
    pub id: String,
    pub name: String,
    pub key_hash: String,
    pub enabled: bool,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub day: String,
    pub day_count: u32,
    /// The owner has let a first text out for this connection.
    pub share_ok: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Waiting,
    Working,
    Question,
    NeedsOwner,
    Review,
    Done,
    Declined,
    Stopped,
}

impl Status {
    pub fn open(self) -> bool {
        !matches!(self, Status::Done | Status::Declined | Status::Stopped)
    }
    /// The word the outside AI sees (`review` is the owner's side of `needs_owner`).
    pub fn word(self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Working => "working",
            Status::Question => "question",
            Status::NeedsOwner | Status::Review => "needs_owner",
            Status::Done => "done",
            Status::Declined => "declined",
            Status::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Talk {
    /// `bot`, `other` or `owner`.
    pub who: String,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Outgoing {
    /// `result` or `question`.
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub id: String,
    pub conn_id: String,
    pub conn_name: String,
    /// `job` or `group`.
    pub kind: String,
    pub title: String,
    /// The title as the other AI sent it, once the owner changed it: the only one that goes back out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_title: Option<String>,
    pub goal: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_so_far: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
    pub links: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_name: Option<String>,
    pub roles: Vec<String>,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Only in the owner's view: the bot (or first bot of the group) `to` names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_bot: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub talk: Vec<Talk>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outgoing: Option<Outgoing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The run whose answer counts (a late answer of an older run is ignored).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// Answers so far, the other AI's and the owner's.
    pub answers: u32,
    /// The owner typed something in this job (a change or an answer): what the bot says next waits for review.
    pub owner_spoke: bool,
    /// The owner is done with this stopped job: it asks for nothing more on the card.
    pub closed: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ConnFile {
    v: u32,
    items: Vec<Conn>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct JobFile {
    v: u32,
    items: Vec<Job>,
}

fn dir(root: &Path) -> PathBuf {
    root.join("handoff")
}

pub fn conns_path(root: &Path) -> PathBuf {
    dir(root).join("connections.json")
}

fn jobs_path(root: &Path) -> PathBuf {
    dir(root).join("jobs.json")
}

fn read_conns(root: &Path) -> StoreResult<ConnFile> {
    Ok(pstore::read_json(&conns_path(root), "connections.json")?.unwrap_or_default())
}

fn save_conns(root: &Path, mut file: ConnFile) -> StoreResult<()> {
    file.v = 1;
    pstore::write_json(&conns_path(root), &file, "connections.json")
}

fn read_jobs(root: &Path) -> StoreResult<JobFile> {
    Ok(pstore::read_json(&jobs_path(root), "jobs.json")?.unwrap_or_default())
}

fn save_jobs(root: &Path, mut file: JobFile) -> StoreResult<()> {
    file.v = 1;
    pstore::write_json(&jobs_path(root), &file, "jobs.json")
}

pub fn stop(job: &mut Job, now: i64, reason: &str) {
    job.status = Status::Stopped;
    job.reason = Some(reason.to_string());
    job.updated_at = now;
    job.run_id = None;
}

// ---- connections ----------------------------------------------------------------------------------------------

pub fn list_conns(root: &Path) -> StoreResult<Vec<Conn>> {
    Ok(read_conns(root)?.items)
}

/// A new connection and its key (the only time the key exists in clear).
pub fn add_conn(root: &Path, name: &str, now: i64) -> StoreResult<(Conn, String)> {
    let _files = files_lock();
    let mut file = read_conns(root)?;
    if file.items.len() >= MAX_CONNS {
        return Err(StoreError::new("POTATO_HANDOFF_LIMIT", "There are already 20 connections. Remove one first."));
    }
    let key = mint_key();
    let conn = Conn { id: new_id(), name: name.to_string(), key_hash: hash_key(&key), enabled: true, created_at: now, ..Conn::default() };
    file.items.push(conn.clone());
    save_conns(root, file)?;
    Ok((conn, key))
}

pub fn set_enabled(root: &Path, id: &str, on: bool) -> StoreResult<()> {
    let _files = files_lock();
    let mut file = read_conns(root)?;
    let Some(conn) = file.items.iter_mut().find(|c| c.id == id) else { return Err(StoreError::new("POTATO_HANDOFF_NOT_FOUND", "No such connection.")) };
    conn.enabled = on;
    save_conns(root, file)
}

/// The connection goes; its open jobs become `stopped`, the closed ones stay for the owner.
pub fn remove_conn(root: &Path, id: &str, now: i64) -> StoreResult<()> {
    let _files = files_lock();
    let mut file = read_conns(root)?;
    let before = file.items.len();
    file.items.retain(|c| c.id != id);
    if file.items.len() == before {
        return Err(StoreError::new("POTATO_HANDOFF_NOT_FOUND", "No such connection."));
    }
    // The key goes first: a damaged job list must never keep a connection alive.
    save_conns(root, file)?;
    let Ok(mut jobs) = read_jobs(root) else { return Ok(()) };
    for job in jobs.items.iter_mut().filter(|j| j.conn_id == id && j.status.open()) {
        stop(job, now, REASON_REMOVED);
        job.closed = true;
    }
    save_jobs(root, jobs)
}

/// The enabled connection a key belongs to. Every hash is compared, in constant time, whatever the answer.
pub fn find_conn(root: &Path, key: &str) -> StoreResult<Option<Conn>> {
    if !key_shape(key) {
        return Ok(None);
    }
    let want = hash_key(key);
    let mut found = None;
    for conn in read_conns(root)?.items {
        if bool::from(conn.key_hash.as_bytes().ct_eq(want.as_bytes())) {
            found = Some(conn);
        }
    }
    Ok(found.filter(|c| c.enabled))
}

#[cfg(test)]
pub fn get_conn(root: &Path, id: &str) -> StoreResult<Option<Conn>> {
    Ok(read_conns(root)?.items.into_iter().find(|c| c.id == id))
}

/// Notes a use (at most one write a minute).
pub fn touch(root: &Path, id: &str, now: i64) -> StoreResult<()> {
    let _files = files_lock();
    let mut file = read_conns(root)?;
    let Some(conn) = file.items.iter_mut().find(|c| c.id == id) else { return Ok(()) };
    if conn.last_used_at.is_some_and(|t| now - t < TOUCH_MS && now >= t) {
        return Ok(());
    }
    conn.last_used_at = Some(now);
    save_conns(root, file)
}

/// Accepted requests of today (`day` is the local date).
pub fn used_today(conn: &Conn, day: &str) -> u32 {
    if conn.day == day { conn.day_count } else { 0 }
}

// ---- jobs -----------------------------------------------------------------------------------------------------

/// The jobs, with every `working` one older than half an hour made `stopped` (and saved so).
fn load_jobs(root: &Path, now: i64) -> StoreResult<JobFile> {
    let mut file = read_jobs(root)?;
    let mut changed = false;
    for job in file.items.iter_mut().filter(|j| j.status == Status::Working && now - j.updated_at > STALE_MS) {
        stop(job, now, REASON_STALE);
        changed = true;
    }
    if changed {
        save_jobs(root, JobFile { v: 1, items: file.items.clone() })?;
    }
    Ok(file)
}

/// Newest first.
pub fn list_jobs(root: &Path, now: i64) -> StoreResult<Vec<Job>> {
    let _files = files_lock();
    let mut items = load_jobs(root, now)?.items;
    items.reverse();
    Ok(items)
}

pub fn get_job(root: &Path, now: i64, id: &str) -> StoreResult<Option<Job>> {
    Ok(list_jobs(root, now)?.into_iter().find(|j| j.id == id))
}

pub fn by_run(root: &Path, now: i64, run_id: &str) -> StoreResult<Option<Job>> {
    Ok(list_jobs(root, now)?.into_iter().find(|j| j.run_id.as_deref() == Some(run_id)))
}

/// Takes one of the connection's requests of the day and stores the job. `None`: the day's limit is used up.
/// `job` has the cleaned fields; the id, owner and times are set here.
pub fn submit(root: &Path, now: i64, day: &str, conn_id: &str, mut job: Job) -> StoreResult<Option<Job>> {
    let _files = files_lock();
    let mut jobs = load_jobs(root, now)?;
    let mut file = read_conns(root)?;
    let Some(conn) = file.items.iter_mut().find(|c| c.id == conn_id) else { return Err(StoreError::new("POTATO_HANDOFF_NOT_FOUND", "No such connection.")) };
    if conn.day != day {
        conn.day = day.to_string();
        conn.day_count = 0;
    }
    if conn.day_count >= DAILY {
        return Ok(None);
    }
    conn.day_count += 1;
    job.conn_name = conn.name.clone();
    save_conns(root, file)?;
    job.id = new_id();
    job.conn_id = conn_id.to_string();
    job.status = Status::Waiting;
    job.created_at = now;
    job.updated_at = now;
    jobs.items.push(job.clone());
    while jobs.items.len() > KEEP_JOBS {
        // its own oldest closed job first, so one connection does not push out another's results
        let own = jobs.items.iter().position(|j| !j.status.open() && j.conn_id == conn_id);
        let Some(i) = own.or_else(|| jobs.items.iter().position(|j| !j.status.open())) else { break };
        jobs.items.remove(i);
    }
    save_jobs(root, jobs)?;
    Ok(Some(job))
}

/// One read-modify-write of a job (and of its connection, when `f` changes it). `f` answers `Err(sentence)` to
/// change nothing. The outer error is the store's, the inner one is `f`'s or "no such job".
pub fn edit(root: &Path, now: i64, id: &str, f: impl FnOnce(&mut Job, Option<&mut Conn>) -> Result<(), String>) -> StoreResult<Result<Job, String>> {
    let _files = files_lock();
    let mut jobs = load_jobs(root, now)?;
    let Some(i) = jobs.items.iter().position(|j| j.id == id) else { return Ok(Err("That job was not found.".to_string())) };
    let mut conns = read_conns(root)?;
    let at = conns.items.iter().position(|c| c.id == jobs.items[i].conn_id);
    let before = at.map(|p| conns.items[p].clone());
    if let Err(why) = f(&mut jobs.items[i], at.map(|p| &mut conns.items[p])) {
        return Ok(Err(why));
    }
    jobs.items[i].updated_at = now;
    let job = jobs.items[i].clone();
    if at.is_some_and(|p| Some(&conns.items[p]) != before.as_ref()) {
        save_conns(root, conns)?;
    }
    save_jobs(root, jobs)?;
    Ok(Ok(job))
}

/// The app started: no run survives it, so every `working` job is `stopped`.
pub fn sweep_start(root: &Path, now: i64) -> StoreResult<()> {
    let _files = files_lock();
    let mut file = read_jobs(root)?;
    let mut changed = false;
    for job in file.items.iter_mut().filter(|j| j.status == Status::Working) {
        stop(job, now, REASON_CLOSED);
        changed = true;
    }
    if changed { save_jobs(root, file) } else { Ok(()) }
}

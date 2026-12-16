//! The owner's side of a job, as plain changes of the job file: Accept, a reply, Share, Keep, No, what a bot's answer
//! turns into, and the text a bot is given. Nothing here starts a run or touches a bot; the service does (`service/handoff_flow.rs`).

use serde::Deserialize;

use super::store::{self as hs, Conn, Job, Outgoing, Status, Talk, MAX_ANSWER, MAX_ANSWERS, MAX_TITLE, MAX_TOTAL};
use crate::potato::store::StoreResult;

type Edit = StoreResult<Result<Job, String>>;

const STATE: &str = "POTATO_HANDOFF_STATE: That is not possible for this job now.";
const GONE: &str = "POTATO_HANDOFF_GONE: That connection was removed or switched off.";
const EMPTY: &str = "The bot gave no answer. You can try again.";
const TOO_MANY: &str = "This went back and forth too many times. Start a new job if it is still needed.";

/// What the owner changed before accepting.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    pub title: String,
    pub goal: String,
    #[serde(default)]
    pub done_so_far: Option<String>,
    #[serde(default)]
    pub left: Option<String>,
}

fn opt(text: Option<String>) -> Option<String> {
    text.map(|t| hs::clean(&t)).filter(|t| !t.is_empty())
}

impl Changes {
    /// The same limits and cleaning as incoming text.
    pub fn cleaned(self) -> Result<Changes, String> {
        let bad = |what: &str| format!("POTATO_HANDOFF_BAD: {what}");
        let title = hs::one_line(&self.title);
        let goal = hs::clean(&self.goal);
        if title.is_empty() || goal.is_empty() {
            return Err(bad("A job needs a title and a goal."));
        }
        let (done_so_far, left) = (opt(self.done_so_far), opt(self.left));
        let total = title.chars().count() + goal.chars().count() + done_so_far.iter().chain(left.iter()).map(|t| t.chars().count()).sum::<usize>();
        if title.chars().count() > MAX_TITLE || total > MAX_TOTAL {
            return Err("POTATO_HANDOFF_TOO_LONG: That text is too long.".to_string());
        }
        Ok(Changes { title, goal, done_so_far, left })
    }
}

fn in_state(job: &Job, states: &[Status]) -> Result<(), String> {
    if states.contains(&job.status) { Ok(()) } else { Err(STATE.to_string()) }
}

/// Waiting or stopped -> working, under the lock, so two quick Accepts start one run.
pub fn begin(root: &std::path::Path, now: i64, id: &str, bot: &str, bot_name: &str, changes: Option<Changes>, run: &str) -> Edit {
    hs::edit(root, now, id, |job, conn| {
        in_state(job, &[Status::Waiting, Status::Stopped])?;
        if !conn.is_some_and(|c| c.enabled) {
            return Err(GONE.to_string());
        }
        if job.closed {
            return Err(STATE.to_string());
        }
        if let Some(c) = changes {
            job.sent_title.get_or_insert_with(|| job.title.clone());
            (job.title, job.goal, job.done_so_far, job.left, job.owner_spoke) = (c.title, c.goal, c.done_so_far, c.left, true);
        }
        job.status = Status::Working;
        job.run_id = Some(run.to_string());
        job.bot_id = Some(bot.to_string());
        job.bot_name = Some(bot_name.to_string());
        (job.reason, job.outgoing, job.result) = (None, None, None);
        Ok(())
    })
}

pub fn set_room(root: &std::path::Path, now: i64, id: &str, room: &str) -> Edit {
    hs::edit(root, now, id, |job, _| {
        job.room_id = Some(room.to_string());
        Ok(())
    })
}

/// The owner answers the bot's question: back to working.
pub fn reply(root: &std::path::Path, now: i64, id: &str, text: &str, run: &str) -> Edit {
    hs::edit(root, now, id, |job, _| {
        in_state(job, &[Status::NeedsOwner])?;
        let text = hs::clean(text);
        if text.is_empty() || text.chars().count() > MAX_ANSWER {
            return Err("POTATO_HANDOFF_BAD: An answer needs 1 to 4000 characters.".to_string());
        }
        job.talk.push(Talk { who: "owner".into(), text, at: now });
        (job.answers, job.owner_spoke, job.status, job.run_id) = (job.answers + 1, true, Status::Working, Some(run.to_string()));
        Ok(())
    })
}

/// The other AI answers the bot's question (already cleaned and limited): back to working.
pub fn other_answer(root: &std::path::Path, now: i64, id: &str, text: &str, run: &str) -> Edit {
    hs::edit(root, now, id, |job, _| {
        in_state(job, &[Status::Question])?;
        job.talk.push(Talk { who: "other".into(), text: text.to_string(), at: now });
        (job.answers, job.status, job.outgoing, job.run_id) = (job.answers + 1, Status::Working, None, Some(run.to_string()));
        Ok(())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decide {
    Share,
    Keep,
    No,
}

pub fn decide(root: &std::path::Path, now: i64, id: &str, what: Decide) -> Edit {
    hs::edit(root, now, id, |job, conn| {
        match what {
            Decide::Share => {
                in_state(job, &[Status::Review])?;
                let out = job.outgoing.clone().ok_or(STATE)?;
                if out.kind == "result" {
                    (job.status, job.result, job.outgoing) = (Status::Done, Some(out.text), None);
                } else {
                    job.status = Status::Question;
                }
                if let Some(c) = conn {
                    c.share_ok = true;
                }
            }
            Decide::Keep => {
                in_state(job, &[Status::Review])?;
                hs::stop(job, now, "You kept it. Nothing was sent.");
                (job.outgoing, job.closed) = (None, true);
            }
            Decide::No if job.status == Status::Waiting => job.status = Status::Declined,
            Decide::No if job.status.open() => {
                hs::stop(job, now, "You stopped this job.");
                (job.outgoing, job.closed) = (None, true);
            }
            Decide::No if job.status == Status::Stopped => job.closed = true,
            Decide::No => return Err(STATE.to_string()),
        }
        Ok(())
    })
}

/// A run ended without an answer: its job stops (a run that is no longer the job's current one changes nothing).
pub fn run_ended(root: &std::path::Path, now: i64, run: &str, reason: &str) -> StoreResult<Option<Job>> {
    let Some(found) = hs::by_run(root, now, run)? else { return Ok(None) };
    Ok(hs::edit(root, now, &found.id, |job, _| {
        if job.status != Status::Working || job.run_id.as_deref() != Some(run) {
            return Err(String::new());
        }
        hs::stop(job, now, reason);
        Ok(())
    })?
    .ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Result,
    Question,
    Owner,
}

/// `QUESTION:` or `OWNER:` on the first line (any case) marks a question; the rest of the text is the question.
fn parse(text: &str) -> (Kind, String) {
    let text = text.trim();
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    for (prefix, kind) in [("question:", Kind::Question), ("owner:", Kind::Owner)] {
        if first.get(..prefix.len()).is_some_and(|h| h.eq_ignore_ascii_case(prefix)) {
            return (kind, format!("{}\n{rest}", first[prefix.len()..].trim()).trim().to_string());
        }
    }
    (Kind::Result, text.to_string())
}

/// The bot's answer to run `run`. `None`: not the job's current run (or no such run), so it is ignored.
pub fn answered(root: &std::path::Path, now: i64, run: &str, text: &str, home: Option<&str>) -> StoreResult<Option<Job>> {
    let Some(found) = hs::by_run(root, now, run)? else { return Ok(None) };
    let (kind, body) = parse(&hs::clean(&crate::redact::text(&crate::companion::view::scrub(text, home)).into_inner()));
    Ok(hs::edit(root, now, &found.id, |job, conn| {
        if job.status != Status::Working || job.run_id.as_deref() != Some(run) {
            return Err(String::new());
        }
        job.run_id = None;
        if body.is_empty() {
            hs::stop(job, now, EMPTY);
            return Ok(());
        }
        // The first text of a connection waits for the owner, and so does anything after the owner typed.
        let review = !conn.is_some_and(|c: &mut Conn| c.share_ok) || job.owner_spoke;
        job.talk.push(Talk { who: "bot".into(), text: body.clone(), at: now });
        match kind {
            Kind::Owner | Kind::Question if job.answers >= MAX_ANSWERS => hs::stop(job, now, TOO_MANY),
            Kind::Owner => job.status = Status::NeedsOwner,
            Kind::Question => {
                job.outgoing = Some(Outgoing { kind: "question".into(), text: body });
                job.status = if review { Status::Review } else { Status::Question };
            }
            Kind::Result if review => {
                job.outgoing = Some(Outgoing { kind: "result".into(), text: body });
                job.status = Status::Review;
            }
            Kind::Result => (job.status, job.result) = (Status::Done, Some(body)),
        }
        Ok(())
    })?
    .ok())
}

/// What the bot is given: a plain labelled list, then the talk so far. No instructions; the brain adds the fence and the rules.
/// Every further line of a value is indented, so a value cannot pass for one of the labels ("The owner said").
pub fn compose(job: &Job) -> String {
    let inner = |text: &str| text.replace('\n', "\n    ");
    let mut out = format!("Title: {}\nGoal: {}\n", job.title, inner(&job.goal));
    for (label, value) in [("Done so far", &job.done_so_far), ("Left to do", &job.left), ("Deadline", &job.deadline)] {
        if let Some(v) = value {
            out.push_str(&format!("{label}: {}\n", inner(v)));
        }
    }
    if !job.links.is_empty() {
        out.push_str(&format!("Links: {}\n", job.links.join(" ")));
    }
    if job.kind == "group" {
        out.push_str(&format!("Group name: {}\nRoles: {}\n", job.group_name.as_deref().unwrap_or_default(), job.roles.join("; ")));
    }
    if !job.talk.is_empty() {
        out.push_str("\nTalk so far:\n");
        for t in &job.talk {
            let who = match t.who.as_str() {
                "bot" => "You said",
                "owner" => "The owner said",
                _ => "The other AI said",
            };
            out.push_str(&format!("{who}: {}\n", inner(&t.text)));
        }
    }
    out
}

/// What the owner decides about a job (`potato_handoff_answer`).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Answer {
    #[serde(rename_all = "camelCase")]
    Accept { bot: String, #[serde(default)] bots: Option<Vec<String>>, #[serde(default)] group_name: Option<String>, #[serde(default)] changes: Option<Changes> },
    No,
    Reply { text: String },
    Share,
    Keep,
}

//! Jobs handed over by other AIs, the service's half. A run is a Space GUEST turn (`space_flow.rs`): no tool, no memory, no
//! trust, and nothing of it is written to a thread, a group or the inbox history. The delivery has an all-zero channel and an id
//! that starts with `handoff-`; that is how its answer finds the job files instead of a Space, and how its tool calls are refused.
//!
//! - one run at a time per job: a job is `working` with one `runId`; an answer for any other run id is ignored.
//! - the app closed or a run lost: the job is `stopped`, never left `working` for ever (`handoff/store.rs`).
//! - `HandoffPort::ended` runs while the service's lock is held (a brain left), so it only touches files and tells the windows.

use super::*;
use crate::potato::handoff::owner::{self, Answer, Decide};
use crate::potato::handoff::store::{self as hs, Job, Status};
use crate::potato::rooms::store as rstore;
use crate::spaces::bot_bridge::{Delivery, Line, Refusal};
use crate::spaces::ids::{BotId, ChannelId, SpaceId};

/// The start of a run's delivery id.
pub const PREFIX: &str = "handoff-";
/// The tools a handoff turn may call: none.
pub const HANDOFF_TOOLS: [&str; 0] = [];
const NO_CHANNEL: &str = "0000000000000000";
const NAME: &str = "Job handoff";
const LOST: &str = "The bot stopped without an answer. You can try again.";
const GROUPS_OFF: &str = "POTATO_GROUPS_OFF: Turn on Bot groups in Labs first.";

pub struct HandoffPort(Weak<Service>);

impl SpacePort for HandoffPort {
    fn reply(&self, _bot: &str, delivery: &str, _conversation: &str, text: &str) {
        if let Some(service) = self.0.upgrade() {
            service.handoff_reply(delivery, text);
        }
    }
    fn ended(&self, _bot: &str, delivery: &str) {
        if let Some(service) = self.0.upgrade() {
            service.handoff_ended(delivery);
        }
    }
}

fn flat(r: std::result::Result<std::result::Result<Job, String>, StoreError>) -> std::result::Result<Job, String> {
    r.map_err(|e| e.to_string())?
}

fn why(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Unavailable => "The bot is off, paused or not ready.",
        Refusal::Limit => "The bot reached its daily limit.",
        Refusal::Busy => "The bot is busy. Try again in a moment.",
        Refusal::NotAllowed => "This bot cannot take jobs from outside.",
    }
}

impl Service {
    pub fn set_handoff_port(&self, port: Option<Arc<dyn SpacePort>>) {
        *self.handoff_port.lock() = port;
    }

    /// Wires the answers of handoff runs to the job files, and stops the jobs a closed app left `working`.
    pub fn install_handoff(self: &Arc<Self>) {
        self.set_handoff_port(Some(Arc::new(HandoffPort(Arc::downgrade(self)))));
        if let Err(e) = hs::sweep_start(&self.root, self.host.now_ms()) {
            tracing::debug!(code = e.code, "handoff sweep");
        }
    }

    /// Where the answer to a delivery goes: handoff runs to the job files, everything else to the Spaces.
    pub(super) fn port_for(&self, delivery: &str) -> Option<Arc<dyn SpacePort>> {
        if delivery.starts_with(PREFIX) { self.handoff_port.lock().clone() } else { self.space_port.lock().clone() }
    }

    pub fn handoff_changed(&self) {
        self.host.handoff_changed();
    }

    /// Hands one job to one bot as a guest turn. The line is the job; the brain fences it and adds the rules.
    pub fn handoff_run(&self, bot: &str, job_id: &str, run_id: &str, conn_name: &str, text: &str) -> std::result::Result<(), Refusal> {
        let space = SpaceId::from_hex(job_id).ok_or(Refusal::Unavailable)?;
        if !run_id.starts_with(PREFIX) {
            return Err(Refusal::Unavailable);
        }
        let line = Line { id: hs::new_id(), from_kind: "person", from_id: "handoff".into(), from_name: conn_name.to_string(), text: text.to_string(), at: self.host.now_ms().max(0) as u64, in_reply_to: None };
        let d = Delivery {
            id: run_id.to_string(),
            bot_local: bot.to_string(),
            bot: BotId([0; 8]),
            bot_name: self.name_of(bot),
            space,
            space_name: NAME.into(),
            channel: ChannelId([0; 8]),
            channel_name: NAME.into(),
            line,
            recent: Vec::new(),
            owner_turn: false,
            memory: false,
        };
        self.space_deliver_with(&d, true)
    }

    /// Starts the run of a `working` job; a refusal stops the job with a plain reason. Answers the job as it is then.
    fn handoff_launch(&self, job: Job) -> Job {
        let (Some(bot), Some(run)) = (job.bot_id.clone(), job.run_id.clone()) else { return job };
        let Err(refusal) = self.handoff_run(&bot, &job.id, &run, &job.conn_name, &owner::compose(&job)) else { return job };
        owner::run_ended(&self.root, self.host.now_ms(), &run, why(refusal)).ok().flatten().unwrap_or(job)
    }

    /// The other AI answered a question: its job (already `working`) gets its next run.
    pub fn handoff_continue(&self, job_id: &str) {
        if let Ok(Some(job)) = hs::get_job(&self.root, self.host.now_ms(), job_id) {
            if job.status == Status::Working {
                self.handoff_launch(job);
            }
        }
        self.handoff_changed();
    }

    /// A job reached its end or a new state: a finished group job leaves a short note in its group, then the windows are told.
    fn handoff_after(&self, job: &Job) {
        if let (Status::Done, Some(room), Some(bot)) = (job.status, &job.room_id, &job.bot_id) {
            let title: String = job.title.chars().take(80).collect();
            self.room_note(room, bot, self.host.now_ms(), &format!("Job finished: {title}"));
        }
        self.handoff_changed();
    }

    fn handoff_reply(&self, run: &str, text: &str) {
        let now = self.host.now_ms();
        let home = hs::by_run(&self.root, now, run).ok().flatten().and_then(|j| j.bot_id).and_then(|b| self.home_of(&b));
        match owner::answered(&self.root, now, run, text, home.as_deref()) {
            Ok(Some(job)) => self.handoff_after(&job),
            Ok(None) => {}
            Err(e) => tracing::debug!(code = e.code, "handoff answer"),
        }
    }

    fn handoff_ended(&self, run: &str) {
        if let Ok(Some(_)) = owner::run_ended(&self.root, self.host.now_ms(), run, LOST) {
            self.handoff_changed();
        }
    }

    /// The jobs for the owner, newest first, with the bot (or the first bot of a group) a job's `to` names.
    pub fn handoff_jobs(&self) -> std::result::Result<Vec<Job>, String> {
        let mut jobs = hs::list_jobs(&self.root, self.host.now_ms()).map_err(|e| e.to_string())?;
        let bots: Vec<(String, String)> = store::load_bots(&self.root).map(|b| b.into_iter().map(|b| (b.id.clone(), self.name_of(&b.id).to_lowercase())).collect()).unwrap_or_default();
        let rooms = rstore::load_rooms(&self.root).unwrap_or_default();
        for job in jobs.iter_mut().filter(|j| matches!(j.status, Status::Waiting | Status::Stopped)) {
            let Some(want) = job.to.as_deref().map(str::to_lowercase) else { continue };
            job.suggested_bot = bots.iter().find(|(_, n)| *n == want).map(|(id, _)| id.clone()).or_else(|| rooms.iter().find(|r| r.name.to_lowercase() == want).and_then(|r| r.bot_ids.first().cloned()));
        }
        Ok(jobs)
    }

    /// The owner's decision about a job. `groups_on`: the Labs switch of bot groups.
    pub fn handoff_answer(&self, id: &str, answer: Answer, groups_on: bool) -> std::result::Result<Job, String> {
        let now = self.host.now_ms();
        let job = match answer {
            Answer::Accept { bot, bots, group_name, changes } => return self.handoff_accept(id, &bot, bots, group_name, changes, groups_on),
            Answer::No => flat(owner::decide(&self.root, now, id, Decide::No))?,
            Answer::Keep => flat(owner::decide(&self.root, now, id, Decide::Keep))?,
            Answer::Share => flat(owner::decide(&self.root, now, id, Decide::Share))?,
            Answer::Reply { text } => {
                let job = flat(owner::reply(&self.root, now, id, &text, &hs::new_run_id()))?;
                self.handoff_changed();
                return Ok(self.handoff_launch(job));
            }
        };
        self.handoff_after(&job);
        Ok(job)
    }

    fn handoff_accept(&self, id: &str, bot: &str, bots: Option<Vec<String>>, group_name: Option<String>, changes: Option<owner::Changes>, groups_on: bool) -> std::result::Result<Job, String> {
        let now = self.host.now_ms();
        let found = hs::get_job(&self.root, now, id).map_err(|e| e.to_string())?.ok_or("POTATO_HANDOFF_NOT_FOUND: That job was not found.")?;
        self.require_bot(bot).map_err(|_| "POTATO_BOT_NOT_FOUND: No bot has that name.".to_string())?;
        let changes = changes.map(owner::Changes::cleaned).transpose()?;
        let group = found.kind == "group";
        let members = bots.unwrap_or_default();
        // Try again: the group was made the first time.
        if group && found.room_id.is_none() {
            if !groups_on {
                return Err(GROUPS_OFF.to_string());
            }
            if !members.iter().any(|m| m == bot) {
                return Err("POTATO_HANDOFF_BAD: The bot that does the job must be one of the group's bots.".to_string());
            }
        }
        // Under the file lock the job becomes `working`: a second Accept finds it so and starts nothing.
        let run = hs::new_run_id();
        let mut job = flat(owner::begin(&self.root, now, id, bot, &self.name_of(bot), changes, &run))?;
        if group && job.room_id.is_none() {
            // The asked roles are outside text: the group gets no standing instructions from them.
            let name = group_name.map(|n| hs::one_line(&n)).filter(|n| !n.is_empty()).or_else(|| found.group_name.clone()).unwrap_or_default();
            let made = crate::commands::create_room(self, &self.root, &name, &members);
            match made.and_then(|room| flat(owner::set_room(&self.root, now, id, &room.id))) {
                Ok(with_room) => job = with_room,
                Err(e) => {
                    let _ = owner::run_ended(&self.root, now, &run, "The group could not be made. You can try again.");
                    self.handoff_changed();
                    return Err(e);
                }
            }
        }
        self.handoff_changed();
        Ok(self.handoff_launch(job))
    }

    /// A handoff conversation (the all-zero channel) has no tool at all, whoever the turn belongs to.
    pub(super) fn handoff_tool_refusal(&self, ctx: &sandbox_calls::Context, call_id: &str, tool: &str) -> Option<Value> {
        let (_, channel) = store::app_space_of(&ctx.conversation)?;
        (channel == NO_CHANNEL && !HANDOFF_TOOLS.contains(&tool)).then(|| protocol::sandbox_result_err(call_id, "TOOL_NOT_ALLOWED", "A job from another AI has no tools.", false))
    }
}

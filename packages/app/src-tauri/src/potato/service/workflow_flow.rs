//! Live workflows in the engine (`workflow/live.rs` has the rules; this is the part that needs the engine):
//!
//! - `impl live::Env for Service`: the runner's hands. A step's brain turn is `Origin::Workflow` (a turn like a routine's: no
//!   routines, waits, settings or `workflow_save`), tainted when the run came from a notification, in the owner's private chat but
//!   not written into it. One step turn at a time per bot (`BotRt::workflow_turn`).
//! - `workflow_step`: the only way a step answers. It works only for the open step's run and token.
//! - `workflow_save`: the owner's private chat only. The text is parsed and checked (`files::save_draft`) and saved OFF.
//! - Cards raised by a run are answered only by the person's tap (`card_flow::answer_card` hands the answer to the runner).
//!
//! Nothing here switches a workflow on: only the person's own command does.

use super::*;
use crate::potato::cards::{self, Kind as CardKind, WfGate};
use crate::potato::workflow::live::{self, CardState, Env, GateSpec, TurnSpec};
use crate::potato::workflow::{self as wf, files, runlog, view};
use crate::potato::{labs, store as pstore};
use serde_json::json;

/// Failed saves of one folder in one turn after which the bot is refused (the first try plus two fixes).
const MAX_SAVE_TRIES: u32 = 3;

/// The only computer tools of a workflow step (the brain has the same list): look and click on the screen and in the browser.
const WF_COMPUTER_TOOLS: [&str; 5] = ["computer_observe", "computer_act", "browser_navigate", "browser_snapshot", "browser_act"];

#[derive(Clone, Debug)]
pub(super) struct WfTurn {
    folder: String,
    run: String,
    send_id: Option<String>,
    /// Without the computer: its chat is `app:wake:<bot>:<token>`; otherwise `app:wf:<bot>:<token>`. Never the owner's chat.
    wake: bool,
    /// The step's own chat id (one per step).
    chat: String,
    /// The step was given up (stuck or Stop) but the brain still has its turn: nothing it does counts, and no new step starts
    /// for this bot until it ends (or `ABANDONED_MS` passes). The time it was given up.
    abandoned_at: Option<i64>,
    /// An adapt turn of a template (`template_flow.rs`) holds the one step slot: `workflow_step` answers it with the files.
    pub(super) adapt: Option<super::template_flow::AdaptTurn>,
}

/// A given-up step whose turn never reports back stops blocking the bot's workflows after this long.
const ABANDONED_MS: i64 = 30 * 60_000;

impl Env for Service {
    fn root(&self) -> PathBuf {
        self.root.clone()
    }
    fn now_ms(&self) -> i64 {
        self.host.now_ms()
    }
    fn local_day(&self, ms: i64) -> String {
        self.host.local_day(ms)
    }
    fn local_minute(&self, ms: i64) -> u32 {
        self.host.local_minute(ms)
    }
    fn bots(&self) -> Vec<String> {
        store::load_bots(&self.root).map(|b| b.into_iter().map(|b| b.id).collect()).unwrap_or_default()
    }
    fn ready(&self) -> bool {
        labs::workflows_on() && self.brains.enabled() && !hold::is_held(&self.root)
    }
    fn agents_brain(&self, bot: &str) -> bool {
        store::load_settings(&self.root).map(|s| self.settings_for(bot, &s).brain == BrainKind::Agents).unwrap_or(false)
    }
    fn turn_free(&self, bot: &str, wake: bool) -> bool {
        self.inner.lock().bots.get(bot).is_none_or(|rt| rt.workflow_turn.is_none() && (!wake || rt.wake.is_none()))
    }
    fn start_turn(&self, bot: &str, spec: &TurnSpec) -> std::result::Result<(), String> {
        self.start_turn_for(bot, spec, None)
    }
    fn release_turn(&self, bot: &str, run: &str) {
        // The brain has no way to cancel one turn, and stopping the bot would end the owner's and a job's turns too. So the step
        // is only marked given up: its tool calls are refused from now on and its answer is ignored.
        let now = self.host.now_ms();
        let mine = self.inner.lock().bots.get_mut(bot).and_then(|rt| rt.workflow_turn.as_mut()).filter(|t| t.run == run).map(|t| t.abandoned_at = Some(now)).is_some();
        if mine {
            // Only while this run's turn is the open one (a stale log must not cut off a live step's sites).
            self.calls.set_turn_sites(bot, Some(Vec::new()));
            self.calls.set_turn_send(bot, false);
        }
    }
    fn raise_gate(&self, bot: &str, spec: &GateSpec) -> std::result::Result<String, String> {
        let new = cards::New {
            kind: CardKind::Question,
            action: spec.action.clone(),
            why: spec.why.clone(),
            choices: spec.choices.clone(),
            conversation: store::app_conversation(bot),
            command_hash: None,
            classes: Vec::new(),
            keep_going: None,
            connector: None,
            login: None,
            mcp_add: None,
            vault: None,
            speaker: self.name_of(bot),
            home: self.home_of(bot),
        };
        let gate = WfGate { folder: spec.folder.clone(), run: spec.run.clone(), node: spec.node, kind: spec.kind.clone(), text_hash: spec.text_hash.clone().unwrap_or_default() };
        let raised = cards::raise_workflow(&self.root, bot, new, gate, self.host.now_ms()).map_err(|e| e.message)?;
        self.host.changed(bot);
        Ok(raised.card.id)
    }
    fn card_state(&self, bot: &str, card: &str) -> CardState {
        match cards::find(&self.root, bot, card) {
            None => CardState::Gone,
            Some(c) => match c.state {
                cards::State::Open => CardState::Open,
                cards::State::Cancelled => CardState::Cancelled,
                cards::State::Answered => match c.answer.as_deref().and_then(cards::Answer::from_wire) {
                    Some(cards::Answer::Choice(n)) => CardState::Answered(n),
                    _ => CardState::Cancelled,
                },
            },
        }
    }
    fn cost_nano(&self, bot: &str) -> u64 {
        cost::day_of(&self.root, &self.host.local_day(self.host.now_ms()), bot).map(|d| d.cost_nano()).unwrap_or(0)
    }
    fn say(&self, bot: &str, text: &str) {
        self.note(bot, text);
        self.host.changed(bot);
    }
}

impl Service {
    pub(super) fn start_turn_for(&self, bot: &str, spec: &TurnSpec, adapt: Option<super::template_flow::AdaptTurn>) -> std::result::Result<(), String> {
        let chat = store::app_workflow_chat(spec.wake, bot, &spec.token);
        {
            let mut g = self.inner.lock();
            let rt = g.bots.entry(bot.to_string()).or_insert_with(BotRt::new);
            if rt.workflow_turn.is_some() || (spec.wake && rt.wake.is_some()) {
                return Err("another step is running".into());
            }
            rt.workflow_turn = Some(WfTurn { folder: spec.folder.clone(), run: spec.run.clone(), send_id: None, wake: spec.wake, chat: chat.clone(), abandoned_at: None, adapt });
        }
        // A step with the computer may open only the workflow's own sites (none when it lists none). A step in the notification
        // chat has no computer at all.
        if !spec.wake {
            self.calls.set_turn_sites(bot, Some(spec.sites.clone()));
            self.calls.set_turn_send(bot, spec.send);
        }
        let undo = |me: &Service| {
            me.calls.set_turn_sites(bot, None);
            me.calls.set_turn_send(bot, false);
            if let Some(rt) = me.inner.lock().bots.get_mut(bot) {
                rt.workflow_turn = None;
            }
        };
        match self.send_as(bot, &spec.text, Origin::Workflow { context: &spec.record, tainted: spec.tainted, chat: &chat }) {
            Ok(out) if out.delivered => {
                if let Some(t) = self.inner.lock().bots.get_mut(bot).and_then(|rt| rt.workflow_turn.as_mut()) {
                    t.send_id = Some(out.id);
                }
                Ok(())
            }
            Ok(_) => {
                undo(self);
                Err("the bot could not take the step now".into())
            }
            Err(e) => {
                undo(self);
                Err(e.message)
            }
        }
    }

    /// A step's brain turn ended (a reply or an error). True when it was a workflow step's: nothing is written to the chat.
    pub(super) fn workflow_turn_ended(&self, bot: &str, in_reply_to: &str) -> bool {
        let taken = {
            let mut g = self.inner.lock();
            let Some(rt) = g.bots.get_mut(bot) else { return false };
            // The one open step of the bot owns the next reply of its chat; a reply that comes before the id is stored counts too.
            // (A given-up step stays here until its own reply, so a late reply can never close a newer step.)
            if !rt.workflow_turn.as_ref().is_some_and(|t| t.send_id.as_deref().is_none_or(|s| s == in_reply_to)) {
                return false;
            }
            rt.workflow_turn.take()
        };
        let Some(t) = taken else { return false };
        self.calls.set_turn_sites(bot, None);
        self.calls.set_turn_send(bot, false);
        if let Some(a) = &t.adapt {
            self.adapt_ended(bot, a);
            return true;
        }
        if t.abandoned_at.is_none() {
            live::turn_ended(self, bot, &t.folder, &t.run);
        }
        if t.wake {
            self.watch_wake_soon(); // notifications that waited for the notification chat look again
        }
        true
    }

    /// A phone event of the watch `app`: a workflow may take it. True when one did (the plain wake-up then does not look at it).
    /// Is `conversation` the chat of the bot's open step (one that was not given up)?
    pub(in crate::potato) fn workflow_owns_chat(&self, bot: &str, conversation: &str) -> bool {
        self.inner.lock().bots.get(bot).and_then(|rt| rt.workflow_turn.as_ref()).is_some_and(|t| t.chat == conversation && t.abandoned_at.is_none())
    }

    /// The chat of the step that the message `send_id` started.
    pub(in crate::potato) fn workflow_chat_of_send(&self, bot: &str, send_id: &str) -> Option<String> {
        self.inner.lock().bots.get(bot)?.workflow_turn.as_ref().filter(|t| t.send_id.as_deref() == Some(send_id)).map(|t| t.chat.clone())
    }

    /// Test only: the step's message id is not stored yet (a fast reply must still close the step).
    #[cfg(test)]
    pub(in crate::potato) fn forget_send_id_for_test(&self, bot: &str) {
        if let Some(t) = self.inner.lock().bots.get_mut(bot).and_then(|rt| rt.workflow_turn.as_mut()) {
            t.send_id = None;
        }
    }

    /// An event of one of the workflow chats: the brain began the step, or the step's turn ended. Nothing is shown.
    pub(super) fn workflow_chat_event(&self, bot: &str, conversation: &str, event: &Event) -> bool {
        let mine = {
            let g = self.inner.lock();
            g.bots.get(bot).and_then(|rt| rt.workflow_turn.clone()).filter(|t| t.chat == conversation)
        };
        let Some(t) = mine else { return false };
        match event {
            Event::Reply { in_reply_to, note: false, .. } | Event::Pass { in_reply_to, .. } => self.workflow_turn_ended(bot, in_reply_to),
            Event::Error { in_reply_to: Some(id), .. } => self.workflow_turn_ended(bot, id),
            Event::Typing { .. } | Event::Partial { .. } | Event::Progress { .. } | Event::Picked { .. } => {
                if t.abandoned_at.is_none() && t.adapt.is_none() {
                    live::turn_begun(self, bot, &t.folder, &t.run);
                }
                false
            }
            _ => false,
        }
    }

    /// The tools of a workflow chat: `workflow_step`, and the screen and browser tools of a step that has the computer. Nothing else,
    /// and nothing at all for a step that was given up.
    pub(super) fn workflow_chat_tool(&self, ctx: &sandbox_calls::Context, call_id: &str, tool: &str, args: &Value) -> Value {
        let refuse = |message: &str| protocol::sandbox_result_err(call_id, "TOOL_NOT_ALLOWED", message, false);
        if !labs::workflows_on() {
            return protocol::sandbox_result_err(call_id, "POTATO_OFF", "Workflows are switched off. Turn them on in Settings > General > Labs.", false);
        }
        let open = self.inner.lock().bots.get(&ctx.bot).and_then(|rt| rt.workflow_turn.clone()).filter(|t| t.chat == ctx.conversation && t.abandoned_at.is_none());
        let Some(open) = open else {
            return refuse("There is no workflow step open for you.");
        };
        if tool == "workflow_step" {
            return self.workflow_tool_item(ctx, call_id, tool, args);
        }
        if open.wake {
            return refuse("This workflow step has no computer. Answer with workflow_step.");
        }
        if !WF_COMPUTER_TOOLS.contains(&tool) {
            return refuse("A workflow step may only look at the screen and the browser, and answer with workflow_step.");
        }
        if args.get("app").and_then(Value::as_str).is_some_and(|a| !a.trim().is_empty()) {
            return refuse("A workflow step cannot use a lent app.");
        }
        if !bot_settings::sandbox_tool_on(&bot_settings::load(&self.root, &ctx.bot).unwrap_or_default().tools, tool) {
            return protocol::sandbox_result_err(call_id, "TOOL_OFF", "This tool is off for this bot.", false);
        }
        let gates = sandbox_calls::Gates { bot_on: self.brains.enabled(), sandbox_on: self.sandbox_on.load(Ordering::SeqCst) };
        let port = self.port.lock().clone();
        match self.calls.execute(port.as_ref(), gates, ctx, tool, args) {
            Ok(result) => protocol::sandbox_result_ok(call_id, result),
            Err(e) => protocol::sandbox_result_err(call_id, e.code, &e.message, e.needs_you),
        }
    }

    pub(in crate::potato) fn workflow_takes_event(&self, bot: &str, app: &str, record: &str) -> bool {
        labs::workflows_on() && live::on_watch_event(self, bot, app, record)
    }

    /// Every 30 seconds: time starts, wait timeouts, stuck steps, closed cards.
    pub fn workflow_tick(&self) {
        // A given-up step whose turn never reported back stops blocking the bot after a while.
        let now = self.host.now_ms();
        let mut expired = Vec::new();
        for (bot, rt) in self.inner.lock().bots.iter_mut() {
            if rt.workflow_turn.as_ref().and_then(|t| t.adapt.as_ref()).is_some_and(|a| now - a.started_ms > super::template_flow::ADAPT_MS) {
                if let Some(a) = rt.workflow_turn.as_ref().and_then(|t| t.adapt.as_ref()) {
                    super::template_flow::adapt_expired(&self.root, a.incoming);
                }
                rt.workflow_turn = None; // the brain never answered: the slot is free again (the person sees "did not finish")
            }
            if rt.workflow_turn.as_ref().and_then(|t| t.abandoned_at).is_some_and(|at| now - at > ABANDONED_MS) {
                rt.workflow_turn = None;
                expired.push(bot.clone());
            }
        }
        for bot in expired {
            // The owner's chat must not be left without web access.
            self.calls.set_turn_sites(&bot, None);
            self.calls.set_turn_send(&bot, false);
        }
        if labs::workflows_on() {
            live::tick(self);
            self.template_lease_tick();
        }
    }

    /// The person answered a workflow card. True when the card was a workflow's (nothing else must happen).
    pub(super) fn workflow_gate_answered(&self, bot: &str, done: &cards::Answered) -> bool {
        let Some(g) = done.card.workflow.as_ref() else { return false };
        let choice = match done.answer {
            cards::Answer::Choice(n) => Some(n),
            _ => None,
        };
        live::gate_answered(self, bot, &g.folder, &g.run, &done.card.id, choice);
        self.host.changed(bot);
        true
    }

    // ---- the brain's tools -------------------------------------------------------------------------------------------

    pub(super) fn workflow_tool_item(&self, ctx: &sandbox_calls::Context, call_id: &str, tool: &str, args: &Value) -> Value {
        let refuse = |message: &str| protocol::sandbox_result_err(call_id, "TOOL_NOT_ALLOWED", message, false);
        if !labs::workflows_on() {
            return protocol::sandbox_result_err(call_id, "POTATO_OFF", "Workflows are switched off. Turn them on in Settings > General > Labs.", false);
        }
        let own_chat = self.workflow_owns_chat(&ctx.bot, &ctx.conversation);
        if ctx.conversation != store::app_conversation(&ctx.bot) && !(own_chat && tool == "workflow_step") {
            return refuse("Workflows are only in the private chat with the owner.");
        }
        let (in_step, from_routine) = {
            let g = self.inner.lock();
            let rt = g.bots.get(&ctx.bot);
            (rt.and_then(|rt| rt.workflow_turn.clone()), rt.is_some_and(|rt| rt.turn_routine.contains(&ctx.conversation)))
        };
        if tool == "workflow_step" {
            // The step's own chat: the notification chat for a step without the computer, else the workflow chat.
            let Some(t) = in_step.filter(|t| t.abandoned_at.is_none() && t.chat == ctx.conversation) else { return refuse("There is no workflow step open for you. This tool only works inside one.") };
            if let Some(a) = &t.adapt {
                return self.adapt_answer(&ctx.bot, a, call_id, args);
            }
            let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("");
            if text("run") != t.run {
                return refuse("That is not the run you are working on.");
            }
            let fills: Vec<(String, String)> = args
                .get("fills")
                .and_then(Value::as_object)
                .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
                .unwrap_or_default();
            return match live::step_answer(self, &ctx.bot, &t.folder, &t.run, text("token"), text("answer"), text("text"), &fills) {
                Ok(note) => protocol::sandbox_result_ok(call_id, json!({ "noted": true, "note": note })),
                Err(e) => refuse(&e),
            };
        }
        // workflow_save: the owner's own message turn, never a step, a routine or a stranger.
        if !ctx.trust.is_owner() || from_routine || in_step.is_some() {
            return refuse("Only the owner can ask a bot to save a workflow, in the private chat.");
        }
        let tainted = self.inner.lock().bots.get(&ctx.bot).is_some_and(|rt| rt.turn_tainted.contains(&ctx.conversation));
        if tainted {
            return self.confirm_card_for_save(ctx, call_id, args);
        }
        let (folder, text) = (args.get("folder").and_then(Value::as_str).unwrap_or("").trim().to_string(), args.get("text").and_then(Value::as_str).unwrap_or(""));
        let tries = self.inner.lock().bots.get(&ctx.bot).and_then(|rt| rt.wf_save_fails.get(&folder).copied()).unwrap_or(0);
        if tries >= MAX_SAVE_TRIES {
            return refuse("The workflow did not pass the check three times. Stop and tell the owner what is wrong instead of trying again.");
        }
        // A folder that already holds a workflow is never overwritten: a new one is saved beside it.
        let asked = folder.clone();
        let Some(folder) = files::free_folder(&self.root, &ctx.bot, &folder) else {
            self.note(&ctx.bot, &format!("{} could not save a workflow: \"{asked}\" already holds one and there was no free name beside it. Pick another name.", self.name_of(&ctx.bot)));
            self.host.changed(&ctx.bot);
            return refuse("A workflow with that folder name already exists and no other name was free. It was not saved. Tell the owner and ask for another folder name.");
        };
        match files::save_draft(&self.root, &ctx.bot, &folder, text) {
            Ok(l) => {
                let s = files::summary(&l.workflow);
                let sends = if s.sends == 1 { "1 Send (needs your tap)".to_string() } else { format!("{} Sends (each needs your tap)", s.sends) };
                let sites = if s.sites.is_empty() { "no sites".to_string() } else { format!("sites: {}", s.sites.join(", ")) };
                let beside = if folder == asked { String::new() } else { format!(" There already was a workflow in \"{asked}\", so this one is saved as \"{folder}\" and the first is untouched.") };
                self.inside_note(&ctx.bot, &format!("Saved workflow \"{}\": {} steps, {sends}, {sites}. It is off.{beside} Switch it on in Routines when you are ready.", l.workflow.name, s.nodes));
                self.host.changed(&ctx.bot);
                protocol::sandbox_result_ok(call_id, json!({ "saved": true, "folder": folder, "note": format!("Saved as folder \"{folder}\", and it is OFF. Only the owner can switch it on. Tell them where to find it (Routines).") }))
            }
            Err(errors) => {
                let n = {
                    let mut g = self.inner.lock();
                    let rt = g.bots.entry(ctx.bot.clone()).or_insert_with(BotRt::new);
                    let n = rt.wf_save_fails.entry(folder.clone()).or_insert(0);
                    *n += 1;
                    *n
                };
                let lines: Vec<String> = errors.iter().take(8).map(ToString::to_string).collect();
                if n >= MAX_SAVE_TRIES {
                    self.note(&ctx.bot, &format!("{} could not save the workflow \"{folder}\" after {n} tries. What is wrong: {}", self.name_of(&ctx.bot), lines.join("; ")));
                    self.host.changed(&ctx.bot);
                }
                protocol::sandbox_result_err(call_id, "POTATO_WORKFLOW_INVALID", &format!("The workflow was not saved. Fix these and save again: {}", lines.join(" | ")), false)
            }
        }
    }

    /// This turn read text that did not come from the owner, so nothing is saved by it. The owner gets a "Save this workflow?" card with
    /// the whole text, and only his tap on Save writes it (off, as always). Nothing else about the save checks is loosened.
    fn confirm_card_for_save(&self, ctx: &sandbox_calls::Context, call_id: &str, args: &Value) -> Value {
        let (folder, text) = (args.get("folder").and_then(Value::as_str).unwrap_or("").trim().to_string(), args.get("text").and_then(Value::as_str).unwrap_or("").to_string());
        let loaded = match files::check_text(&self.root, &ctx.bot, &folder, &text) {
            Ok(w) => w,
            Err(errors) => {
                let lines: Vec<String> = errors.iter().take(8).map(ToString::to_string).collect();
                return protocol::sandbox_result_err(call_id, "POTATO_WORKFLOW_INVALID", &format!("The workflow was not saved. Fix these and save again: {}", lines.join(" | ")), false);
            }
        };
        let s = files::summary(&loaded);
        let headline = save_headline(&loaded.name, &s);
        let open = cards::open_cards(&self.root, &ctx.bot).into_iter().find(|c| c.wf_save.as_ref().is_some_and(|w| w.text == text));
        let card_id = match open {
            Some(c) => c.id,
            None => {
                let new = cards::New {
                    kind: CardKind::Question,
                    action: headline,
                    why: "It stays off until you switch it on in Routines. The full text is below.".to_string(),
                    choices: vec!["Save".to_string(), "Not now".to_string()],
                    conversation: ctx.conversation.clone(),
                    command_hash: None,
                    classes: Vec::new(),
                    keep_going: None,
                    connector: None,
                    login: None,
                    mcp_add: None,
                    vault: None,
                    speaker: self.name_of(&ctx.bot),
                    home: self.home_of(&ctx.bot),
                };
                match cards::raise_wf_save(&self.root, &ctx.bot, new, cards::WfSave { folder, text }, self.host.now_ms()) {
                    Ok(r) => r.card.id,
                    Err(e) => return protocol::sandbox_result_err(call_id, e.code, &e.message, false),
                }
            }
        };
        self.host.changed(&ctx.bot);
        protocol::sandbox_result_err(
            call_id,
            "TOOL_NOT_ALLOWED",
            &format!("Waiting for the owner to confirm. This turn read text that did not come from the owner, so nothing was saved; a \"Save this workflow?\" card ({card_id}) is in the chat with the full text. Do not save again. Tell the owner to check the card; the workflow is saved only if they tap Save, and it stays off."),
            false,
        )
    }

    /// The owner tapped Save on a "Save this workflow?" card: the same save as the tool's, off, in a free folder.
    pub(super) fn save_confirmed_workflow(&self, bot: &str, save: &cards::WfSave) -> String {
        let asked = save.folder.clone();
        let Some(folder) = files::free_folder(&self.root, bot, &asked) else {
            return "Your owner chose Save, but no folder name was free beside the existing ones, so nothing was saved. Ask for another folder name.".to_string();
        };
        match files::save_draft(&self.root, bot, &folder, &save.text) {
            Ok(l) => {
                let s = files::summary(&l.workflow);
                self.inside_note(bot, &format!("Saved workflow \"{}\": {} steps. It is off. Switch it on in Routines when you are ready.", l.workflow.name, s.nodes));
                self.host.changed(bot);
                format!("Your owner tapped Save: the workflow is saved as folder \"{folder}\" and it is OFF. Tell them where to find it (Routines).")
            }
            Err(errors) => format!("Your owner tapped Save, but the workflow did not pass the check: {}. Nothing was saved.", errors.iter().take(4).map(ToString::to_string).collect::<Vec<_>>().join("; ")),
        }
    }

    // ---- the app commands --------------------------------------------------------------------------------------------

    fn wf_on(&self) -> Result<()> {
        if labs::workflows_on() { Ok(()) } else { Err(StoreError::new("POTATO_WORKFLOWS_OFF", "Turn on Workflows in Labs first.")) }
    }

    pub fn workflows_list(&self, bot: &str) -> Result<Vec<Value>> {
        self.wf_on()?;
        self.require_bot(bot)?;
        Ok(view::list_view(&self.root, bot))
    }

    /// Delete from the Routines row (the owner's confirm is in the app): a switched-on workflow must be switched off first. The folder
    /// goes to Recently deleted, so it can be brought back. There is no bot tool for this.
    pub fn workflow_delete(&self, bot: &str, folder: &str) -> Result<()> {
        self.wf_on()?;
        self.require_bot(bot)?;
        let e = files::read(&self.root, bot, folder);
        if e.on {
            return Err(StoreError::new("POTATO_WORKFLOW_ON", "Switch this workflow off first, then delete it."));
        }
        let title = view::list_view(&self.root, bot).iter().find(|r| r.get("folder").and_then(Value::as_str) == Some(folder)).and_then(|r| r.get("name").and_then(Value::as_str).map(str::to_string)).unwrap_or_else(|| folder.to_string());
        super::super::trash::trash_workflow(&self.root, bot, folder, &title, self.host.now_ms())?;
        self.host.changed(bot);
        Ok(())
    }

    /// The file's text and what the check says, for the Routines row.
    pub fn workflow_read(&self, bot: &str, folder: &str) -> Result<Value> {
        self.wf_on()?;
        self.require_bot(bot)?;
        let e = files::read(&self.root, bot, folder);
        let text = files::dir(&self.root, bot, folder).and_then(|d| std::fs::read_to_string(d.join("workflow.md")).ok()).unwrap_or_default();
        Ok(json!({ "folder": folder, "text": text, "errors": e.errors.iter().map(ToString::to_string).collect::<Vec<_>>(), "on": e.on, "live": e.live }))
    }

    /// The canvas's picture of one workflow: the parsed graph (None when the file does not parse: the canvas then shows the text
    /// and the line errors), what the check says per node, and the folders its `calls:` open.
    pub fn workflow_graph(&self, bot: &str, folder: &str) -> Result<Value> {
        self.wf_on()?;
        self.require_bot(bot)?;
        let e = files::read(&self.root, bot, folder);
        let text = files::dir(&self.root, bot, folder).and_then(|d| std::fs::read_to_string(d.join("workflow.md")).ok()).ok_or_else(|| StoreError::new("POTATO_WORKFLOW_INVALID", "There is no such workflow."))?;
        if text.len() > files::MAX_TEXT {
            return Err(StoreError::new("POTATO_WORKFLOW_INVALID", "That workflow is longer than 64 KB, so it cannot be drawn."));
        }
        let (graph, canonical, errors) = match wf::parse(&text) {
            Ok(w) => {
                let errs = files::check_text(&self.root, bot, folder, &text).err().unwrap_or_default();
                (Some(wf::graph::to_dto(&w)), wf::write::write(&w).is_ok_and(|t| t == text), wf::graph::attach(&text, &errs))
            }
            Err(errs) => (None, false, wf::graph::attach(&text, &errs)),
        };
        let has = |needle: &str| errors.iter().any(|x| x.msg.contains(needle));
        let children: Vec<String> = graph.as_ref().map(|g| g.nodes.iter().filter_map(|n| n.calls.clone()).filter(|c| files::dir(&self.root, bot, c).is_some_and(|d| d.join("workflow.md").exists())).collect()).unwrap_or_default();
        let running = files::dir(&self.root, bot, folder).map_or(0, |d| runlog::ids(&d).iter().filter(|id| runlog::read(&d, id).is_some_and(|r| !r.state.finished())).count());
        let sum = e.loaded.as_ref().map(|l| files::summary(&l.workflow));
        Ok(json!({
            "folder": folder,
            "hash": wf::text_hash(&text),
            "text": text,
            "canonical": canonical,
            "graph": graph,
            "errors": errors,
            "on": e.on,
            "live": e.live,
            "running": running,
            "children": children,
            "summary": { "nodes": graph.as_ref().map(|g| g.nodes.len()), "sends": sum.as_ref().map(|s| s.sends), "sites": sum.as_ref().map(|s| s.sites.len()),
                "noEndlessLoops": graph.is_some() && !has("closes a loop"), "everyPathEnds": graph.is_some() && !has("path to a done node") && !has("never be reached") },
        }))
    }

    fn graph_text(graph: &Value) -> Result<String> {
        let bad = |m: String| StoreError::new("POTATO_WORKFLOW_INVALID", m);
        let dto: wf::graph::GraphDto = serde_json::from_value(graph.clone()).map_err(|_| bad("That drawing could not be read.".into()))?;
        wf::graph::to_text(&dto).map_err(|e| bad(e.iter().map(|x| x.msg.clone()).collect::<Vec<_>>().join("; ")))
    }

    /// Dry run of an edited graph: the errors with their node names. Writes nothing.
    pub fn workflow_check_graph(&self, bot: &str, folder: &str, graph: &Value) -> Result<Vec<wf::graph::GraphError>> {
        self.wf_on()?;
        self.require_bot(bot)?;
        let text = match Self::graph_text(graph) {
            Ok(t) => t,
            Err(e) => return Ok(vec![wf::graph::GraphError { line: 0, node: None, msg: e.message }]),
        };
        Ok(files::check_text(&self.root, bot, folder, &text).err().map(|e| wf::graph::attach(&text, &e)).unwrap_or_default())
    }

    /// The person's Save: the graph becomes text, is checked again, and replaces workflow.md only if the file is still the one
    /// they opened (`seen`). The workflow goes off. Returns the new hash and how many runs were open (they end at their next step).
    pub fn workflow_save_graph(&self, bot: &str, folder: &str, graph: &Value, seen: &str) -> Result<Value> {
        self.wf_on()?;
        self.require_bot(bot)?;
        let text = Self::graph_text(graph)?;
        let running = files::dir(&self.root, bot, folder).map_or(0, |d| runlog::ids(&d).iter().filter(|id| runlog::read(&d, id).is_some_and(|r| !r.state.finished())).count());
        let l = files::save_edit(&self.root, bot, folder, &text, seen).map_err(|e| StoreError::new("POTATO_WORKFLOW_INVALID", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?;
        self.host.changed(bot);
        Ok(json!({ "hash": l.hash, "running": running }))
    }

    /// A practice run with the fake samples of the folder (or one fake line). Nothing is sent and no site is opened.
    pub fn workflow_practice(&self, bot: &str, folder: &str) -> Result<Value> {
        self.wf_on()?;
        self.require_bot(bot)?;
        let bad = |m: String| StoreError::new("POTATO_WORKFLOW_INVALID", m);
        let d = files::dir(&self.root, bot, folder).ok_or_else(|| bad("not a workflow folder".into()))?;
        let l = wf::load_workflow_dir(&d).map_err(|e| bad(e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?;
        let samples: Vec<String> = if l.samples.is_empty() { vec!["FAKE: a test notification".into()] } else { l.samples.iter().map(|s| s.text.clone()).collect() };
        // Every step gets a scripted answer, so a run goes on to an end and does not stop at the first question: one run takes the
        // first arrow everywhere, the next the second, and so on (a loop is answered the same way each time until its limit).
        let width = l.workflow.nodes.iter().map(|n| n.arrows.len()).max().unwrap_or(0).clamp(1, 6);
        let mut runs: Vec<wf::PracticeRun> = Vec::new();
        for k in 0..width {
            let answers = l.workflow.nodes.iter().filter(|n| !n.arrows.is_empty()).map(|n| (n.name.clone(), vec![n.arrows[k % n.arrows.len()].label.clone(); 4])).collect();
            runs.push(wf::PracticeRun { notification: samples[k % samples.len()].clone(), answers });
        }
        let report = wf::practice(&l.workflow, &runs).map_err(|e| bad(e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?;
        // A workflow from a template may be switched on only after a practice run that ran and did not end in a bad answer or a cap.
        let passed = report.runs.iter().any(|r| r.outcome == wf::Outcome::Done) && report.runs.iter().all(|r| !matches!(r.outcome, wf::Outcome::BadAnswer { .. } | wf::Outcome::Capped));
        if passed {
            files::mark_practiced(&self.root, bot, folder, &l.hash).map_err(|e| bad(e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))?;
        }
        Ok(json!({
            "passed": passed,
            "coverage": report.coverage.summary(),
            "tried": report.coverage.tried,
            "total": report.coverage.total,
            "untried": report.coverage.untried,
            "runs": report.runs.iter().map(|r| json!({ "steps": r.steps.len(), "wouldSend": r.would_send, "outcome": format!("{:?}", r.outcome) })).collect::<Vec<_>>(),
        }))
    }

    pub fn workflow_switch(&self, bot: &str, folder: &str, on: bool, seen: Option<&str>) -> Result<()> {
        self.wf_on()?;
        self.require_bot(bot)?;
        if on && seen.is_none() {
            return Err(StoreError::new("POTATO_WORKFLOW_INVALID", "Switching on needs the hash of the workflow the person looked at."));
        }
        files::switch(&self.root, bot, folder, on, seen).map_err(|e| StoreError::new("POTATO_WORKFLOW_INVALID", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))
    }

    pub fn workflow_run(&self, bot: &str, folder: &str) -> Result<String> {
        self.wf_on()?;
        self.require_bot(bot)?;
        live::run_now(self, bot, folder).map_err(|m| StoreError::new("POTATO_WORKFLOW_NOT_STARTED", format!("It did not start: {m}.")))
    }

    pub fn workflow_runs(&self, bot: &str) -> Result<Vec<Value>> {
        self.wf_on()?;
        self.require_bot(bot)?;
        Ok(view::runs_list(&self.root, bot, 50))
    }

    pub fn workflow_run_view(&self, bot: &str, run: &str) -> Result<Value> {
        self.wf_on()?;
        self.require_bot(bot)?;
        self.find_run(bot, run).and_then(|(folder, id)| view::run_view(&self.root, bot, &folder, &id)).ok_or_else(|| StoreError::new("POTATO_WORKFLOW_RUN_NOT_FOUND", "There is no such run."))
    }

    pub fn workflow_stop(&self, bot: &str, run: &str) -> Result<()> {
        self.wf_on()?;
        self.require_bot(bot)?;
        let (folder, id) = self.find_run(bot, run).ok_or_else(|| StoreError::new("POTATO_WORKFLOW_RUN_NOT_FOUND", "There is no such run."))?;
        // The run's open card, if any, is closed with it.
        if let Some(g) = runlog::read(&files::dir(&self.root, bot, &folder).unwrap_or_default(), &id).and_then(|s| s.card) {
            let _ = cards::cancel_one(&self.root, bot, &g.card, self.home_of(bot).as_deref(), self.host.now_ms());
        }
        live::stop(self, bot, &folder, &id);
        self.host.changed(bot);
        Ok(())
    }

    fn find_run(&self, bot: &str, run: &str) -> Option<(String, String)> {
        if !runlog::id_ok(run) {
            return None;
        }
        files::list(&self.root, bot).into_iter().find(|e| files::dir(&self.root, bot, &e.folder).is_some_and(|d| runlog::path(&d, run).is_some_and(|p| p.exists()))).map(|e| (e.folder, run.to_string()))
    }
}

#[allow(dead_code)]
fn _unused(_: &pstore::Bot) {}

/// The Save card's headline, built by the app from the parsed workflow: the quoted name (no control characters, 60 characters at
/// most), the steps, the schedule, how many messages it may send and which sites it touches. None of it is the bot's own wording.
pub(super) fn save_headline(name: &str, s: &files::Summary) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
    let schedule = if s.starts.is_empty() { "no schedule".to_string() } else { s.starts.join(", ") };
    let sites = if s.sites.is_empty() { "no sites".to_string() } else { s.sites.iter().take(5).cloned().collect::<Vec<_>>().join(", ") };
    format!("Save this workflow? \"{name}\", {} steps, {schedule}, sends {}, sites: {sites}", s.nodes, s.sends)
}

#[cfg(test)]
mod headline_tests {
    use super::*;

    #[test]
    fn the_save_card_headline_is_built_by_the_app_from_the_parsed_workflow() {
        let s = files::Summary { nodes: 3, sends: 2, sites: vec!["seller.shopee.tw".into()], calls: vec![], starts: vec!["watch Shopee".into()] };
        let h = save_headline("Shop\u{7}\n \"x\"", &s);
        assert_eq!(h, "Save this workflow? \"Shop \"x\"\", 3 steps, watch Shopee, sends 2, sites: seller.shopee.tw");
        let long = save_headline(&"n".repeat(200), &s);
        assert!(long.contains(&format!("\"{}\"", "n".repeat(60))) && !long.contains(&"n".repeat(61)));
        let none = save_headline("a", &files::Summary { nodes: 1, sends: 0, sites: vec![], calls: vec![], starts: vec![] });
        assert!(none.ends_with("1 steps, no schedule, sends 0, sites: no sites"), "{none}");
    }
}

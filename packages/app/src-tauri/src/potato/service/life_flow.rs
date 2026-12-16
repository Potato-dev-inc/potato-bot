//! Life notebooks in the engine: the answer to the seven brain tools (`life::tools`, a pure function), the index line that
//! rides on the owner's turn, and the owner's answer to an offer card. The rules themselves live in `life/tools.rs`; this
//! file only gathers what the engine knows about the turn.

use super::*;
use crate::potato::{cards, labs, life};

impl Service {
    /// The service host's clock: now in ms, and the local day `YYYY-MM-DD`.
    pub fn life_clock(&self) -> (i64, String) {
        let now = self.host.now_ms();
        (now, self.host.local_day(now))
    }

    /// A person changed a notebook: the open screens read it again.
    pub fn life_changed(&self, bot: &str) {
        self.host.changed(bot);
    }

    /// The short text of the turn: titles, open counts, next due. `None` when there is no active notebook.
    pub(super) fn life_context(&self, bot: &str) -> Option<String> {
        let (_, today) = self.life_clock();
        let text = life::store::index(&self.root, bot, &today).ok().filter(|t| !t.is_empty())?;
        Some(crate::redact::text(&text).into_inner())
    }

    pub(super) fn life_tool_item(&self, ctx: &sandbox_calls::Context, call_id: &str, tool: &str, args: &Value) -> Value {
        let (now, today) = self.life_clock();
        let (routine, tainted) = self
            .inner
            .lock()
            .bots
            .get(&ctx.bot)
            .map_or((false, false), |rt| (rt.turn_routine.contains(&ctx.conversation), rt.turn_tainted.contains(&ctx.conversation) || rt.turn_read_history.contains(&ctx.conversation)));
        let speaker = self.name_of(&ctx.bot);
        let home = self.home_of(&ctx.bot);
        let turn = life::tools::Ctx {
            owner: ctx.trust.is_owner(),
            in_dm: ctx.conversation == store::app_conversation(&ctx.bot),
            routine,
            tainted,
            from_wake: self.is_wake_work(ctx),
            read_back: self.has_read_back(ctx),
            conversation: &ctx.conversation,
            speaker: &speaker,
            home: home.as_deref(),
            today: &today,
            now,
        };
        match life::tools::call(&self.root, &ctx.bot, tool, args, &turn) {
            Ok(result) => {
                if tool != "life_list" && tool != "life_open" {
                    self.host.changed(&ctx.bot);
                }
                protocol::sandbox_result_ok(call_id, result)
            }
            Err(e) => protocol::sandbox_result_err(call_id, e.code, &e.message, false),
        }
    }

    /// The owner pressed a button on a card. If it is one of the bot's offers, only "Yes" (choice 0) writes, and the
    /// sentence the bot reads says what happened. Any other card is left alone.
    pub(super) fn life_answered(&self, bot: &str, done: &mut cards::Answered, now: i64) {
        if !labs::life_on() {
            return;
        }
        let (_, today) = self.life_clock();
        match life::propose::answer(&self.root, bot, &done.card.id, done.answer == cards::Answer::Choice(0), now, &today) {
            Ok(Some(decision)) => {
                done.decision = decision;
                self.host.changed(bot);
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(%bot, error = %e.message, "could not settle a Life offer"),
        }
    }
}

//! The Today desk in the engine: gathers the facts for `today_desk` (read only) and freezes the evening's close note.

use super::*;
use crate::potato::today_desk::{self as desk, HelperFacts, WatchCount};
use crate::potato::watch::{live as wlive, store as wstore};
use crate::potato::{cost, labs, life, routines};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI64, Ordering};

/// The last close-note write (one engine per process).
static LAST_TICK: AtomicI64 = AtomicI64::new(0);

impl Service {
    fn today_facts(&self, now: i64) -> Option<(String, Vec<HelperFacts>)> {
        let day = self.host.local_day(now);
        let state = self.state().ok()?;
        let finished = desk::jobs_of(&self.root, &day);
        let facts = state
            .bots
            .iter()
            .filter(|b| !b.archived)
            .map(|b| {
                // shortcut: one cards file load per helper; fine for a handful of helpers, share one load when there are many.
                let watches: Vec<_> = wstore::list(&self.root, Some(&b.id), &day).unwrap_or_default().into_iter().filter(|w| w.bot == b.id).collect();
                let notebook = if labs::life_on() { life::store::list(&self.root, &b.id, &day).ok().and_then(|l| l.into_iter().find(|n| n.status != "archived").map(|n| n.title)) } else { None };
                let area = notebook.or_else(|| watches.first().map(|w| w.app_name.clone())).unwrap_or_default();
                let used = cost::day_of(&self.root, &day, &b.id).unwrap_or_default();
                let today = |ms: i64| self.host.local_day(ms) == day;
                HelperFacts {
                    id: b.id.clone(),
                    name: b.name.clone(),
                    area,
                    at: b.last_at.unwrap_or(0),
                    open_cards: b.open_cards,
                    cards: wlive::views(&self.root, &b.id, now),
                    watches: watches.iter().map(|w| WatchCount { app: w.app_name.clone(), woke: w.woke_today, dismissed: w.dismissed_today, asked: w.asked_today, worked: w.worked_today, ignored: w.ignored_today }).collect(),
                    nano: used.cost_nano(),
                    steps: used.sandbox_actions,
                    jobs_done: finished.iter().filter(|j| j["bot"] == b.id.as_str()).map(|j| (j["goal"].as_str().unwrap_or_default().to_string(), j["at"].as_i64().unwrap_or(0))).collect(),
                    ran: routines::list(&self.root, Some(&b.id)).unwrap_or_default().into_iter().filter_map(|r| r.last_run_ms.filter(|ms| today(*ms)).map(|ms| (r.title, ms))).collect(),
                }
            })
            .collect();
        Some((day, facts))
    }

    /// `GET /today` for the phone: topics (helpers, then teams), what finished today, and the close note. Reads only.
    pub fn today_view(&self, now: i64, groups: bool) -> Value {
        let Some((day, facts)) = self.today_facts(now) else { return json!({ "day": self.host.local_day(now), "topics": [], "done": [], "close": null }) };
        let mut topics = desk::topics(&facts);
        if groups {
            for r in crate::potato::rooms::store::load_rooms(&self.root).unwrap_or_default() {
                topics.push(desk::team_topic(&r.id, &r.name, r.unread, r.last_ms));
            }
        }
        let close = desk::load_close(&self.root, &day, self.host.local_minute(now)).map(|c| json!({ "day": c.day, "lines": c.lines, "summary": c.summary }));
        json!({ "day": day, "topics": topics, "done": desk::done(&facts), "close": close })
    }

    /// After 19:00 local, rewrites today's note at most every ten minutes. The last write before midnight stays.
    pub(super) fn today_tick(&self, now: i64) {
        // The cheap checks first: this runs on every engine tick.
        if now - LAST_TICK.load(Ordering::SeqCst) < desk::TICK_MS || !(labs::life_on() || labs::watch_on()) || self.host.local_minute(now) < desk::CLOSE_FROM_MINUTE {
            return;
        }
        LAST_TICK.store(now, Ordering::SeqCst);
        if let Some((day, facts)) = self.today_facts(now) {
            let old = desk::read_close(&self.root, &day).unwrap_or_default();
            let _ = desk::save_close(&self.root, &desk::Close { day, lines: desk::close_lines(&facts), ..old });
        }
    }
}

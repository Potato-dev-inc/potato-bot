//! Tells the phones (Web Push, sent from this PC with its own VAPID key) when a card is waiting or a job has ended.
//!
//! A thread wakes on every change, looks at each bot, and compares with what it saw last time (`diff`, pure). The first
//! look sets the baseline and says nothing, so starting the app never buzzes a phone about old cards. A bot whose
//! "Notify me" is Never says nothing. A phone that has the app open gets no push (the app shows it); the hub decides.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use super::gate::{Changes, Env};
use crate::potato::jobs::Status;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotSnap {
    pub id: String,
    pub name: String,
    /// Open cards: id, what they ask, and the group (room) the card sits in, if any.
    pub open: Vec<(String, String, Option<String>)>,
    pub job: Option<Status>,
    /// False when a read failed: what this bot showed last time is kept, so a later good read does not look new.
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Alert {
    NeedsYou { bot: String, name: String, action: String, room: Option<String> },
    JobEnded { bot: String, name: String, state: Status },
}

#[derive(Default)]
pub struct Mem {
    primed: bool,
    cards: HashMap<String, HashSet<String>>,
    jobs: HashMap<String, Status>,
}

fn active(s: Status) -> bool {
    matches!(s, Status::Running | Status::Waiting)
}

/// What is new since last time. One alert per new card and one per job that went from active to over.
pub fn diff(mem: &mut Mem, snaps: &[BotSnap]) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut cards: HashMap<String, HashSet<String>> = HashMap::new();
    let mut jobs = HashMap::new();
    for s in snaps {
        if !s.ok {
            if let Some(old) = mem.cards.get(&s.id) {
                cards.insert(s.id.clone(), old.clone());
            }
            if let Some(old) = mem.jobs.get(&s.id) {
                jobs.insert(s.id.clone(), *old);
            }
            continue;
        }
        let seen = mem.cards.get(&s.id);
        let ids = cards.entry(s.id.clone()).or_default();
        for (id, action, room) in &s.open {
            ids.insert(id.clone());
            // A card id is unique, so it is new only when no bot showed it before.
            if mem.primed && !seen.is_some_and(|c| c.contains(id)) && !mem.cards.values().any(|c| c.contains(id)) {
                alerts.push(Alert::NeedsYou { bot: s.id.clone(), name: s.name.clone(), action: action.clone(), room: room.clone() });
            }
        }
        if let Some(job) = s.job {
            jobs.insert(s.id.clone(), job);
            if mem.primed && !active(job) && mem.jobs.get(&s.id).copied().is_some_and(active) {
                alerts.push(Alert::JobEnded { bot: s.id.clone(), name: s.name.clone(), state: job });
            }
        }
    }
    mem.cards = cards;
    mem.jobs = jobs;
    mem.primed = true;
    alerts
}

/// Title, body and tag. Short, plain, and the body is the first line of what the card asks.
pub fn copy(alert: &Alert) -> (String, String, String) {
    match alert {
        Alert::NeedsYou { bot, name, action, .. } => {
            let line: String = action.lines().next().unwrap_or("").chars().take(120).collect();
            (format!("{name} needs you"), line, format!("pm-card-{bot}"))
        }
        Alert::JobEnded { bot, name, state } => {
            let (title, body) = match state {
                Status::Done => (format!("{name} finished"), "The job is done."),
                Status::Failed => (format!("{name} hit a problem"), "The job stopped because of an error."),
                _ => (format!("{name} stopped"), "The job was stopped."),
            };
            (title, body.to_string(), format!("pm-job-{bot}"))
        }
    }
}

/// A routine run ended: title, body and tag. Only the routine's name and the bot's name, never the reply text.
/// English only, like the other push titles here.
pub fn routine_copy(bot_name: &str, routine: &str, ok: bool) -> (String, String, String) {
    let routine: String = routine.chars().take(60).collect();
    if ok {
        (format!("{routine} finished"), format!("{bot_name} has the result."), "pm-routine".into())
    } else {
        (format!("{routine} failed"), format!("{bot_name} could not finish this run."), "pm-routine".into())
    }
}

/// The group a card sits in: a tap on its push opens that group, not the bot list.
pub fn room_of(alert: &Alert) -> Option<&str> {
    match alert {
        Alert::NeedsYou { room, .. } => room.as_deref(),
        Alert::JobEnded { .. } => None,
    }
}

pub fn bot_of(alert: &Alert) -> &str {
    match alert {
        Alert::NeedsYou { bot, .. } | Alert::JobEnded { bot, .. } => bot,
    }
}

/// `None` when the bot list cannot be read: the caller skips this look rather than treating every card as gone.
pub fn snapshot(service: &crate::potato::service::Service) -> Option<Vec<BotSnap>> {
    let state = service.state().ok()?;
    Some(
        state
            .bots
            .iter()
            .map(|b| {
                let open = service.open_cards(&b.id);
                let job = service.job_view(&b.id);
                BotSnap {
                    id: b.id.clone(),
                    name: b.name.clone(),
                    ok: open.is_ok() && job.is_ok(),
                    open: open.unwrap_or_default().into_iter().map(|c| {
                        let room = crate::potato::store::app_room_of(&c.conversation).map(str::to_string);
                        (c.id, c.action, room)
                    })
                    .collect(),
                    job: job.ok().flatten().map(|j| j.state),
                }
            })
            .collect(),
    )
}

/// Sends the alerts to every phone that should get them. Blocking (a push is a network call).
pub fn deliver(env: &dyn Env, alerts: &[Alert]) {
    let Some(hub) = env.push() else { return };
    let Some(service) = env.service() else { return };
    for alert in alerts {
        if crate::potato::notify::get(service.root(), bot_of(alert)).is_ok_and(|n| n == crate::potato::notify::Notify::Never) {
            continue;
        }
        let (title, body, tag) = copy(alert);
        let deliveries = hub.alert_deliveries(&title, &body, &tag, bot_of(alert), room_of(alert), env.now_ms());
        crate::push::send_deliveries(&hub, deliveries);
    }
}

/// The thread: wakes on every change (or every 10 s), alerts on what is new.
pub fn run(env: Arc<dyn Env>, changes: Arc<Changes>) {
    let mut mem = Mem::default();
    let mut seen = 0;
    loop {
        seen = changes.wait(seen, Duration::from_secs(10));
        let Some(service) = env.service() else { continue };
        let Some(snaps) = snapshot(&service) else { continue };
        let alerts = diff(&mut mem, &snaps);
        if !alerts.is_empty() {
            deliver(env.as_ref(), &alerts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(id: &str, open: &[(&str, &str)], job: Option<Status>) -> BotSnap {
        BotSnap { id: id.into(), name: id.to_uppercase(), open: open.iter().map(|(a, b)| (a.to_string(), b.to_string(), None)).collect(), job, ok: true }
    }

    #[test]
    fn the_first_look_says_nothing_even_with_old_cards() {
        let mut mem = Mem::default();
        assert!(diff(&mut mem, &[snap("a", &[("c1", "Deploy")], Some(Status::Running))]).is_empty());
        assert!(diff(&mut mem, &[snap("a", &[("c1", "Deploy")], Some(Status::Running))]).is_empty(), "nothing new");
    }

    #[test]
    fn a_new_card_says_needs_you_once() {
        let mut mem = Mem::default();
        diff(&mut mem, &[snap("a", &[], None)]);
        let alerts = diff(&mut mem, &[snap("a", &[("c1", "Deploy to staging\nmore")], Some(Status::Waiting))]);
        assert_eq!(alerts, vec![Alert::NeedsYou { bot: "a".into(), name: "A".into(), action: "Deploy to staging\nmore".into(), room: None }]);
        assert!(diff(&mut mem, &[snap("a", &[("c1", "Deploy")], Some(Status::Waiting))]).is_empty(), "the same card does not buzz again");
        let (title, body, tag) = copy(&alerts[0]);
        assert_eq!((title.as_str(), body.as_str(), tag.as_str()), ("A needs you", "Deploy to staging", "pm-card-a"));
        // An answered card then a new one: the new one counts.
        diff(&mut mem, &[snap("a", &[], None)]);
        assert_eq!(diff(&mut mem, &[snap("a", &[("c2", "Another")], None)]).len(), 1);
    }

    #[test]
    fn a_job_that_ends_says_how_and_a_job_that_keeps_going_or_waits_does_not() {
        let mut mem = Mem::default();
        diff(&mut mem, &[snap("a", &[], Some(Status::Running))]);
        assert!(diff(&mut mem, &[snap("a", &[], Some(Status::Waiting))]).is_empty(), "waiting for a card is not an end");
        let done = diff(&mut mem, &[snap("a", &[], Some(Status::Done))]);
        assert_eq!(copy(&done[0]).0, "A finished");
        assert!(diff(&mut mem, &[snap("a", &[], Some(Status::Done))]).is_empty(), "told once");
        diff(&mut mem, &[snap("a", &[], Some(Status::Running))]);
        assert_eq!(copy(&diff(&mut mem, &[snap("a", &[], Some(Status::Failed))])[0]).0, "A hit a problem");
        diff(&mut mem, &[snap("a", &[], Some(Status::Running))]);
        assert_eq!(copy(&diff(&mut mem, &[snap("a", &[], Some(Status::Stopped))])[0]).0, "A stopped");
    }

    #[test]
    fn a_failed_read_does_not_make_an_old_card_new_again() {
        let mut mem = Mem::default();
        diff(&mut mem, &[snap("a", &[("c1", "Deploy")], None)]);
        let mut bad = snap("a", &[], None);
        bad.ok = false;
        assert!(diff(&mut mem, &[bad]).is_empty());
        assert!(diff(&mut mem, &[snap("a", &[("c1", "Deploy")], None)]).is_empty(), "same card after a failed read");
    }

    #[test]
    fn a_card_in_a_group_carries_the_group_id_and_nothing_else() {
        let mut mem = Mem::default();
        diff(&mut mem, &[snap("a", &[], None)]);
        let mut s = snap("a", &[("c1", "Deploy")], None);
        s.open[0].2 = Some("r0123456789ab".into());
        let alerts = diff(&mut mem, &[s]);
        assert_eq!(room_of(&alerts[0]), Some("r0123456789ab"));
        assert_eq!(room_of(&Alert::JobEnded { bot: "a".into(), name: "A".into(), state: Status::Done }), None);
    }

    #[test]
    fn a_routine_push_names_the_routine_and_carries_no_reply_text_and_hides_its_body_on_request() {
        let (t, b, _) = routine_copy("Nimbus", "Morning summary", true);
        assert_eq!((t.as_str(), b.as_str()), ("Morning summary finished", "Nimbus has the result."));
        assert_eq!(routine_copy("Nimbus", "Morning summary", false).0, "Morning summary failed");
        assert_eq!(routine_copy("N", &"x".repeat(200), true).0.chars().count(), 60 + " finished".len());
        use crate::push::hub::testing::{hub_with, FakeDirectory};
        let hub = hub_with("routine-push", std::sync::Arc::new(FakeDirectory::new(&[("tok", "dev1")])));
        hub.store().lock().upsert("dev1", crate::push::store::test_subscription("https://fcm.googleapis.com/fcm/send/x").0).unwrap();
        let sent = |hub: &crate::push::hub::PushHub| -> serde_json::Value {
            let ds = hub.alert_deliveries(&t, &b, "pm-routine", "nimbus", None, 1);
            serde_json::from_slice(&ds[0].payload).unwrap()
        };
        let shown = sent(&hub);
        assert_eq!((shown["title"].as_str(), shown["body"].as_str(), shown["companion_id"].as_str()), (Some("Morning summary finished"), Some("Nimbus has the result."), Some("nimbus")));
        hub.store().lock().set_hide_details("dev1", true).unwrap();
        assert_eq!(sent(&hub)["body"], "");
    }

    #[test]
    fn a_long_question_is_cut_to_one_short_line() {
        let long = "x".repeat(400);
        let (_, body, _) = copy(&Alert::NeedsYou { bot: "a".into(), name: "A".into(), action: long, room: None });
        assert_eq!(body.chars().count(), 120);
    }
}

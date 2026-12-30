//! The model list of a chat agent, known before any chat exists.
//!
//! The list the chat's model picker shows is the agent's own `configOptions` entry (category `model`), sent when a session
//! starts. A New agent card has no session yet, so for an agent nobody has chatted with the list used to be empty until a
//! chat had been saved. Here the list is read once by a short probe session (`initialize` + `session/new`, no prompt, so no
//! model tokens are spent), then kept per agent and adapter version in `acp/model_cache.json`:
//!
//! * a cached list for the version the adapter runs now is used as it is (no process starts);
//! * a different version, or no list yet, starts one probe and replaces the entry;
//! * a list a live chat of the agent reported is moved into the cache (no probe) the first time it is asked for;
//! * a probe that fails is not cached for long (`RETRY_MS`), and the page says so quietly.
//!
//! Nothing here names an agent. The real probe (`LiveProbe`) opens a bare session (no conversation, no pane) in a folder of
//! our own and closes it at once. Ported from the workspace app's `acp/model_probe.rs`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::Value;

/// A failed probe is not repeated sooner than this (the page shows its quiet line meanwhile).
pub const RETRY_MS: i64 = 5 * 60_000;

/// A cached list is read again after this long even when no version changed (an adapter with no readable version).
pub const MAX_AGE_MS: i64 = 7 * 24 * 3_600_000;

/// What the cache needs from the machine.
pub trait Probe: Send + Sync {
    /// The adapter's version as known without a chat. `None`: unknown.
    fn version(&self, agent: &str) -> Option<String>;
    /// Starts a session, reads its `configOptions`, closes it. Never sends a prompt.
    fn read(&self, agent: &str) -> Result<Vec<Value>, String>;
    fn now(&self) -> i64;
}

/// The newest model setting (a `select` with at least two plain choices) among `options`.
pub fn model_option(options: &[Value]) -> Option<Value> {
    options
        .iter()
        .find(|o| {
            o["category"] == "model"
                && o["type"] == "select"
                && o["options"].as_array().is_some_and(|l| l.len() >= 2 && l.iter().all(|c| c["value"].is_string() && c["name"].is_string()))
        })
        .cloned()
}

/// How a look at an agent's list ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The list (from the cache, from an old chat, or from a fresh probe).
    Found(Value),
    /// The agent reported no model setting of its own.
    NoList,
    /// The probe could not read it. The page falls back to Default and says so.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Entry {
    /// The adapter version the list was read on (`None`: not known then).
    version: Option<String>,
    /// The model setting; `None`: the agent has none (remembered, so nobody asks again).
    option: Option<Value>,
    at_ms: i64,
}

pub struct ModelCache {
    path: PathBuf,
    entries: Mutex<Option<HashMap<String, Entry>>>,
    /// One probe per agent at a time; a second asker waits and then finds the answer cached.
    flights: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// agent -> (version, retry after). In memory only: a restart tries again.
    failures: Mutex<HashMap<String, (Option<String>, i64, String)>>,
}

impl ModelCache {
    pub fn at(path: PathBuf) -> Self {
        Self { path, entries: Mutex::new(None), flights: Mutex::new(HashMap::new()), failures: Mutex::new(HashMap::new()) }
    }

    fn with_entries<T>(&self, f: impl FnOnce(&mut HashMap<String, Entry>) -> T) -> T {
        let mut guard = self.entries.lock();
        let map = guard.get_or_insert_with(|| std::fs::read_to_string(&self.path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default());
        f(map)
    }

    fn put(&self, agent: &str, entry: Entry) {
        self.with_entries(|map| {
            map.insert(agent.to_string(), entry);
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = self.path.with_extension("json.tmp");
            if serde_json::to_string(map).ok().is_some_and(|text| std::fs::write(&tmp, text).is_ok()) {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        });
    }

    /// The cached entry when it was read on `version` and is not too old.
    fn fresh(&self, agent: &str, version: &Option<String>, now: i64) -> Option<Entry> {
        self.with_entries(|map| map.get(agent).filter(|e| &e.version == version && now - e.at_ms < MAX_AGE_MS).cloned())
    }

    /// The cached model setting of `agent` for the adapter version that runs now, with no probe. `None`: not read yet.
    /// `Some(None)`: the agent has no model setting.
    pub fn peek(&self, probe: &dyn Probe, agent: &str) -> Option<Option<Value>> {
        let agent = agent.trim().to_ascii_lowercase();
        let version = probe.version(&agent);
        self.with_entries(|map| map.get(&agent).filter(|e| e.version == version).map(|e| e.option.clone()))
    }

    /// Keeps the list a running agent just reported, so it can be shown without starting one.
    pub fn remember(&self, probe: &dyn Probe, agent: &str, options: &[Value]) {
        let agent = agent.trim().to_ascii_lowercase();
        if let Some(option) = model_option(options) {
            let entry = Entry { version: probe.version(&agent), option: Some(option), at_ms: probe.now() };
            self.put(&agent, entry);
        }
    }

    /// The agent's list for the adapter version that runs now.
    ///
    /// `from_chats` is the list an earlier chat saved, if any: used (and cached) without a probe.
    pub fn resolve(&self, probe: &dyn Probe, agent: &str, from_chats: Option<Value>) -> Outcome {
        let agent = agent.trim().to_ascii_lowercase();
        let version = probe.version(&agent);
        let now = probe.now();
        let found = |e: Entry| e.option.map_or(Outcome::NoList, Outcome::Found);
        if let Some(entry) = self.fresh(&agent, &version, now) {
            return found(entry);
        }
        let flight = self.flights.lock().entry(agent.clone()).or_default().clone();
        let _turn = flight.lock();
        // Someone else may have finished while this waited.
        if let Some(entry) = self.fresh(&agent, &version, now) {
            return found(entry);
        }
        if let Some(option) = from_chats {
            self.put(&agent, Entry { version, option: Some(option.clone()), at_ms: now });
            return Outcome::Found(option);
        }
        if let Some((v, until, why)) = self.failures.lock().get(&agent).cloned() {
            if v == version && now < until {
                return Outcome::Failed(why);
            }
        }
        match probe.read(&agent) {
            Ok(options) => {
                self.failures.lock().remove(&agent);
                let option = model_option(&options);
                self.put(&agent, Entry { version, option: option.clone(), at_ms: now });
                option.map_or(Outcome::NoList, Outcome::Found)
            }
            Err(why) => {
                self.failures.lock().insert(agent, (version, now + RETRY_MS, why.clone()));
                Outcome::Failed(why)
            }
        }
    }
}

static GLOBAL: Lazy<ModelCache> = Lazy::new(|| ModelCache::at(crate::app_paths::app_data_dir().join("acp").join("model_cache.json")));

pub fn global() -> &'static ModelCache {
    &GLOBAL
}

/// The real probe: a bare session, read, closed.
pub struct LiveProbe;

impl Probe for LiveProbe {
    fn version(&self, agent: &str) -> Option<String> {
        config_for(agent)?.pins.last().map(|p| p.version.clone())
    }

    fn read(&self, agent: &str) -> Result<Vec<Value>, String> {
        use std::sync::Arc;
        let mut cfg = config_for(agent).ok_or("This agent has no chat (ACP) way to run.")?;
        // The look-up starts the same program, so it starts it locked too.
        let locked = super::brains::find(agent).and_then(|a| a.pc.as_ref().map(|pc| (a, pc)));
        if let Some((a, pc)) = locked {
            // no tools here: the lock that refuses everything, and no server
            super::pc_lock::apply(&mut cfg, &pc.lock, &super::pc_lock::files(pc.lock.files), &crate::potato::live::root(), a.id, "_probe")?;
        }
        let label = cfg.label.clone();
        if super::install::is_missing(&cfg, &super::config::RealHost) {
            return Err(format!("The chat add-on for {label} is not installed."));
        }
        let session = super::session::AcpSession::new(
            Arc::new(cfg),
            Arc::new(super::config::RealHost),
            super::session::SessionParams { key: format!("probe-{}", uuid::Uuid::new_v4()), cwd: probe_folder(), resume_session_id: None },
        );
        let started = session.ensure_running();
        let options = session.snapshot().config_options.clone();
        let version = session.caps().and_then(|c| c.agent_version);
        session.close();
        started.map_err(|e| super::chat::start_failure_sentence(&label, &e))?;
        // As for the bot's own start: the lock is only proven on tested versions.
        if locked.is_some_and(|(_, pc)| !tested(pc.lock.versions, version.as_deref())) {
            return Err(format!("{label} changed. It must be checked again before it can be used."));
        }
        Ok(options)
    }

    fn now(&self) -> i64 {
        crate::event_log::now_ms()
    }
}

/// The chat table of `agent`, else the start settings of a bot agent on this PC.
pub(super) fn config_for(agent: &str) -> Option<super::config::AgentConfig> {
    super::config::find_builtin(agent).or_else(|| super::brains::find(agent).and_then(super::brains::BrainAgent::pc_config))
}

fn tested(versions: &[&str], version: Option<&str>) -> bool {
    version.is_some_and(|v| versions.contains(&v))
}

/// A folder of our own, so a probe session never lands in the person's project history.
fn probe_folder() -> PathBuf {
    let dir = crate::app_paths::app_data_dir().join("acp").join("probe");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fake {
        reads: AtomicUsize,
        version: Option<String>,
    }

    impl Probe for Fake {
        fn version(&self, _: &str) -> Option<String> {
            self.version.clone()
        }
        fn read(&self, _: &str) -> Result<Vec<Value>, String> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            Ok(vec![json!({ "id": "model", "category": "model", "type": "select", "currentValue": "a", "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}] })])
        }
        fn now(&self) -> i64 {
            1_000
        }
    }

    #[test]
    fn only_a_tested_version_of_a_locked_agent_gives_a_list() {
        assert!(tested(&["1.5.16"], Some("1.5.16")));
        assert!(!tested(&["1.5.16"], Some("1.6.0")) && !tested(&["1.5.16"], None));
    }

    #[test]
    fn a_list_is_read_once_per_adapter_version_and_kept_in_the_file() {
        let path = std::env::temp_dir().join(format!("pm-model-cache-{}.json", uuid::Uuid::new_v4()));
        let probe = Fake { reads: AtomicUsize::new(0), version: Some("1.0.0".into()) };
        let cache = ModelCache::at(path.clone());
        assert_eq!(cache.peek(&probe, "Fake"), None, "nothing is cached before the first read");
        assert!(matches!(cache.resolve(&probe, "fake", None), Outcome::Found(_)));
        assert!(matches!(cache.resolve(&probe, "fake", None), Outcome::Found(_)));
        assert_eq!(probe.reads.load(Ordering::SeqCst), 1, "the second ask is the cache");
        // A new app run reads the file, not the adapter.
        let again = ModelCache::at(path.clone());
        assert!(again.peek(&probe, "fake").is_some_and(|o| o.is_some()));
        // A different adapter version is read again.
        let newer = Fake { reads: AtomicUsize::new(0), version: Some("1.1.0".into()) };
        assert_eq!(again.peek(&newer, "fake"), None);
        again.resolve(&newer, "fake", None);
        assert_eq!(newer.reads.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_file(path);
    }
}

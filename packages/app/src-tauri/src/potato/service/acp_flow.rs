//! An agent from the ACP list as a bot's brain (`acp_brain.rs`): what the service decides and hands to the thread.
//!
//! - Who may start: the bot's brain is the agent brain, the sandbox is switched on and wired in, the agent was set up in the computer
//!   (a marker file this app writes after its install passed the pinned-file check), and no other agent holds the computer (one-turn agents and
//!   agent brains share one user there, so there is one place: `agent_runs`).
//! - What it gets: the same tool list the Node brain offers (`resources/brain-tools.json`, written by `potato-brain/scripts/export-tools.ts`), the bot's
//!   saved model, and the key relay (`set_acp_relay`; without one the agent has no key and says so).
//! - The words for what blocks it are here (`acp_blocked_words`), in plain language, one place.

use super::*;
use crate::acp::brains::{self, BrainAgent};
use crate::potato::{key_relay, providers};
use crate::potato::acp_brain::{self, AcpChild, Config, Limits, Opener, Port, Relay};
use crate::potato::sandbox::acp_open::{Pipes, Start};
use crate::potato::sandbox::Sandbox;

/// The slot the set up holds while it runs (no bot has this id).
const SETUP_SLOT: &str = "(set up)";

/// The tool specs of the Node brain, as exported at build time.
const TOOLS_JSON: &str = include_str!("../../../resources/brain-tools.json");

pub fn tool_specs() -> Value {
    serde_json::from_str(TOOLS_JSON).unwrap_or_else(|_| Value::Array(Vec::new()))
}

/// Where the "set up" of an agent is remembered (this PC's data folder of the bot store).
fn marker(root: &Path, agent: &str) -> PathBuf {
    root.join("acp-brains").join(format!("{agent}.ok"))
}

pub fn setup_done(root: &Path, agent: &str) -> bool {
    marker(root, agent).is_file()
}

pub fn mark_setup(root: &Path, agent: &str, done: bool) {
    let path = marker(root, agent);
    if done {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, b"ok");
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

struct ServicePort(Arc<Service>);

impl Port for ServicePort {
    fn inbox_poll(&self, bot: &str, at: u64) -> Value {
        self.0.inbox_poll(bot, at, 0)
    }

    fn ingest(&self, bot: &str, events: Vec<Event>) {
        self.0.ingest(bot, events);
    }

    fn note(&self, bot: &str, text: &str) {
        self.0.note(bot, text);
        self.0.host.changed(bot);
    }

    fn first_prompt(&self, bot: &str, message_id: &str, text: &str) -> String {
        let Ok(own) = bot_settings::load(&self.0.root, bot) else { return text.to_string() };
        self.0.agent_prompt(bot, &self.0.name_of(bot), &own, message_id, text)
    }
}

/// The brain's key relay must be running and be ours before the agent gets a token: the address is a plain port, so anyone in the computer could
/// listen there while the real relay is down and read the token. `ensure` starts it, `check` is the exit code of the owner check.
pub(super) fn open_through(
    ensure: &dyn Fn() -> std::result::Result<(), String>,
    check: &dyn Fn() -> std::result::Result<Option<i32>, String>,
    open: &dyn Fn() -> std::result::Result<Pipes, String>,
) -> std::result::Result<Pipes, String> {
    ensure().map_err(|_| "The computer's link to your AI provider did not start. Try again.".to_string())?;
    match check() {
        Ok(Some(0)) => open(),
        _ => Err("The computer's link to your AI provider could not be trusted, so nothing was started.".to_string()),
    }
}

/// Root shell, one line: exits 0 only when every listener on the relay's address and port is a root (or, after it drops privileges, nobody) process running the relay program.
pub(super) fn relay_owner_check() -> String {
    use base64::Engine;
    let want = format!("{}:{:04X}", relay_hex_ip(), key_relay::RELAY_PORT);
    let relay = crate::potato::sandbox::relay_pipe::RELAY_PATH;
    let code = format!(
        "import os,sys
want='{want}'
ino=set()
for l in open('/proc/net/tcp').read().splitlines()[1:]:
 f=l.split()
 if f[1]==want and f[3]=='0A': ino.add(f[9])
found=set()
bad=False
for p in os.listdir('/proc'):
 if not p.isdigit(): continue
 try:
  socks=[os.readlink('/proc/%s/fd/%s'%(p,d)) for d in os.listdir('/proc/%s/fd'%p)]
  mine=[k[8:-1] for k in socks if k.startswith('socket:[') and k[8:-1] in ino]
  if not mine: continue
  root=os.stat('/proc/'+p).st_uid in (0,65534)
  cmd=open('/proc/%s/cmdline'%p,'rb').read().decode('latin1')
 except OSError: continue
 if root and '{relay}' in cmd: found.update(mine)
 else: bad=True
sys.exit(0 if ino and found==ino and not bad else 1)
"
    );
    format!("echo {} | base64 -d | python3 -I -", base64::engine::general_purpose::STANDARD.encode(code))
}

/// 127.0.0.2 as /proc/net/tcp writes it (little-endian hex).
fn relay_hex_ip() -> String {
    let octets: Vec<u8> = key_relay::RELAY_IP.split('.').filter_map(|o| o.parse().ok()).collect();
    octets.iter().rev().map(|o| format!("{o:02X}")).collect()
}

struct SandboxOpener {
    sandbox: Arc<dyn Sandbox>,
    forward: Option<Arc<dyn crate::potato::sandbox::relay_pipe::Forward>>,
}

impl Opener for SandboxOpener {
    fn open(&self, start: &Start) -> std::result::Result<Pipes, String> {
        let forward = self.forward.clone().ok_or_else(|| "The computer's link to your AI provider cannot be used in this version.".to_string())?;
        open_through(
            &|| self.sandbox.relay_ensure(forward.clone()).map_err(|e| e.message),
            &|| self.sandbox.root_shell(&relay_owner_check(), Duration::from_secs(20)).map(|o| if o.timed_out { None } else { o.code }).map_err(|e| e.message),
            &|| self.sandbox.acp_open(start).map_err(|e| e.message),
        )
    }

    fn clear(&self) {
        let _ = self.sandbox.acp_clear();
    }
}

impl Service {
    /// The agent the bot's settings name, when it is one of the listed ones.
    fn acp_agent(&self, bot: &str) -> Option<&'static BrainAgent> {
        bot_settings::load(&self.root, bot).ok()?.acp_brain.as_deref().and_then(brains::find)
    }

    /// What stops an agent brain from starting, found without starting anything: the computer, the set up, the shared place.
    pub(in crate::potato) fn acp_preflight(&self, bot: &str) -> Option<Blocked> {
        let ready = self.sandbox_offered() && self.acp_agent(bot).is_some_and(|a| setup_done(&self.root, a.id));
        if !ready || self.agent_runs.lock().keys().any(|other| other != bot) {
            return Some(Blocked::NeedsAgent);
        }
        None
    }

    /// The plain sentence for `Blocked::NeedsAgent`.
    pub(in crate::potato) fn acp_blocked_words(&self, bot: &str) -> String {
        let Some(agent) = self.acp_agent(bot) else { return "Pick an agent for this bot on the Advanced tab.".to_string() };
        if !self.sandbox_offered() {
            return "Its computer is off. Turn it on in Settings.".to_string();
        }
        if !setup_done(&self.root, agent.id) {
            return format!("{} isn't set up in its computer yet. Open Advanced and press Set up.", agent.label);
        }
        "Another agent is working in the computer right now. Try again when it has finished.".to_string()
    }

    /// Starts the agent brain: the thread that talks to the agent in the computer. `Err(Some(_))` is something the person must fix.
    pub(super) fn start_acp_brain(&self, bot: &str, own: &BotSettings) -> std::result::Result<Box<dyn Child>, Option<Blocked>> {
        let agent = own.acp_brain.as_deref().and_then(brains::find).ok_or(Some(Blocked::NeedsAgent))?;
        if self.acp_preflight(bot).is_some() {
            return Err(Some(Blocked::NeedsAgent));
        }
        let port = self.port.lock().clone().ok_or(Some(Blocked::NeedsAgent))?;
        let forward = self.host.relay_forward();
        let relay: Arc<dyn Relay> = Arc::new(HostRelay { host: self.host.clone(), root: self.root.clone(), kind: agent.provider_kind });
        let me = self.me.upgrade().ok_or(None)?;
        let wanted_model = bot_settings::saved_acp_model(&self.root, bot).filter(|m| m.agent == agent.id).map(|m| m.model);
        // The one place, taken in one step (no agent of any bot may hold it) and given back only by this run when its thread ends.
        let mine = Arc::new(AtomicBool::new(false));
        {
            let mut runs = self.agent_runs.lock();
            if !runs.is_empty() {
                return Err(Some(Blocked::NeedsAgent));
            }
            runs.insert(bot.to_string(), mine.clone());
        }
        let (leaving, name, slot) = (me.clone(), bot.to_string(), mine.clone());
        let cfg = Config {
            bot: bot.to_string(),
            agent,
            tools: tool_specs(),
            wanted_model,
            script: crate::potato::acp_launch::launch_script(bot, "node", agent.entry),
            port: Arc::new(ServicePort(me)),
            opener: Arc::new(SandboxOpener { sandbox: port.sandbox.clone(), forward }),
            relay,
            limits: Limits::default(),
            on_exit: Box::new(move || {
                let mut runs = leaving.agent_runs.lock();
                if runs.get(&name).is_some_and(|f| Arc::ptr_eq(f, &slot)) {
                    runs.remove(&name);
                }
            }),
        };
        match AcpChild::start(cfg) {
            Ok(child) => Ok(Box::new(child)),
            Err(e) => {
                let mut runs = self.agent_runs.lock();
                if runs.get(bot).is_some_and(|f| Arc::ptr_eq(f, &mine)) {
                    runs.remove(bot);
                }
                tracing::warn!(%bot, error = %e, "could not start the agent brain");
                Err(None)
            }
        }
    }

    /// Picks an agent brain for the bot (`None`: back to the default brain). Only listed agents are accepted.
    pub fn set_acp_brain(&self, bot: &str, agent: Option<&str>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let agent = match agent {
            Some(id) => Some(brains::find(id).ok_or_else(|| err("POTATO_BAD_AGENT", "That agent cannot be a brain yet."))?.id.to_string()),
            None => None,
        };
        let before = bot_settings::load(&self.root, bot)?;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.brain = agent.as_ref().map(|_| BrainKind::Acp);
            s.acp_brain = agent.clone();
            Ok(())
        })?;
        if before.brain != saved.brain || before.acp_brain != saved.acp_brain {
            self.stop_bot(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// The "Set up in its computer" button: installs the agent (3 tries), then remembers it. Plain words on failure.
    pub fn setup_acp_brain(&self, agent: &str) -> std::result::Result<(), String> {
        let agent = brains::find(agent).ok_or("That agent cannot be a brain yet.")?;
        let port = self.port.lock().clone().filter(|_| self.sandbox_offered()).ok_or("Its computer is off. Turn it on in Settings.")?;
        // The install stops every process of the agent's user when it ends, so no agent may be running: it takes the one place too.
        let mine = Arc::new(AtomicBool::new(false));
        {
            let mut runs = self.agent_runs.lock();
            if !runs.is_empty() {
                return Err("An agent is working in the computer right now. Try again when it has finished.".to_string());
            }
            runs.insert(SETUP_SLOT.to_string(), mine.clone());
        }
        let result = self.run_setup(&port, agent, &mine);
        self.agent_runs.lock().remove(SETUP_SLOT);
        result
    }

    fn run_setup(&self, port: &crate::potato::service::Port, agent: &BrainAgent, cancel: &Arc<AtomicBool>) -> std::result::Result<(), String> {
        let mut last = "The set up did not finish. Check the internet connection and try again.";
        let script = agent.install_script();
        for _ in 0..3 {
            match port.sandbox.agent_run(&script, Duration::from_secs(600), cancel) {
                Ok(out) if out.code == Some(0) && !out.timed_out => {
                    mark_setup(&self.root, agent.id, true);
                    return Ok(());
                }
                Ok(out) => {
                    last = brains::install_failure(out.code);
                    // A wrong file or a too old Node is not helped by trying again.
                    if matches!(out.code, Some(90..=92)) {
                        break;
                    }
                }
                Err(e) => return Err(e.message),
            }
        }
        mark_setup(&self.root, agent.id, false);
        Err(last.to_string())
    }
}

/// The key relay of this PC (slice D): the agent gets the relay's address and a token, and the key is added on the PC. The token lives as long as
/// one run of the brain (the relay's own rules still apply: it dies when the pipe closes). The provider is the owner's first one of the kind the agent
/// uses (Settings > Models); none: no key.
struct HostRelay {
    host: Arc<dyn Host>,
    root: PathBuf,
    kind: &'static str,
}

impl Relay for HostRelay {
    fn grant(&self, bot: &str, agent: &str) -> std::result::Result<acp_brain::Grant, acp_brain::RelayFailure> {
        let list = providers::load(&self.root).map_err(|_| acp_brain::RelayFailure::Other)?;
        let found = list.iter().find(|p| serde_json::to_value(p.kind).ok().and_then(|k| k.as_str().map(str::to_string)).as_deref() == Some(self.kind)).ok_or(acp_brain::RelayFailure::NoKey)?;
        // The token outlives the run's age by the room a late turn gets; the run stops that turn before the token dies.
        let limits = Limits::default();
        let life = (limits.max_age + limits.turn_room).as_millis() as i64;
        let token = self.host.relay_token_mint_for(bot, agent, &found.id, life).ok_or(acp_brain::RelayFailure::NoKey)?;
        Ok(acp_brain::Grant { env: key_relay::agent_env(found, &token), token })
    }

    fn revoke(&self, grant: &acp_brain::Grant) {
        self.host.relay_token_revoke(&grant.token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn pipes() -> Pipes {
        struct Dead;
        impl crate::potato::sandbox::wsl::Pipe for Dead {
            fn send(&mut self, _: &str) -> std::result::Result<(), crate::potato::sandbox::wsl::WslError> {
                Ok(())
            }
            fn recv(&mut self, _: Duration) -> std::result::Result<Option<String>, crate::potato::sandbox::wsl::WslError> {
                Ok(None)
            }
            fn alive(&mut self) -> bool {
                false
            }
            fn stop(&mut self) {}
        }
        Pipes { agent: Box::new(Dead), tools: Box::new(Dead) }
    }

    #[test]
    fn the_agent_starts_only_after_the_relay_is_up_and_is_ours() {
        let opened = AtomicUsize::new(0);
        let open = || {
            opened.fetch_add(1, Ordering::SeqCst);
            Ok(pipes())
        };
        assert!(open_through(&|| Err("x".into()), &|| Ok(Some(0)), &open).is_err());
        assert!(open_through(&|| Ok(()), &|| Ok(Some(1)), &open).is_err(), "a listener that is not the relay");
        assert!(open_through(&|| Ok(()), &|| Ok(None), &open).is_err(), "a check that did not finish");
        assert!(open_through(&|| Ok(()), &|| Err("x".into()), &open).is_err());
        assert_eq!(opened.load(Ordering::SeqCst), 0, "nothing was opened, so no token was handed out");
        assert!(open_through(&|| Ok(()), &|| Ok(Some(0)), &open).is_ok());
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_owner_check_is_one_line_for_the_relays_address() {
        let line = relay_owner_check();
        assert!(!line.contains('\n') && line.contains("base64 -d | python3 -I -"));
        assert_eq!(relay_hex_ip(), "0200007F");
    }
}

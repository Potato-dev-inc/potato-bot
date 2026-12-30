//! An agent from the ACP list as a bot's brain (`acp_brain.rs`): what the service decides and hands to the thread.
//!
//! - Who may start: the bot's brain is the agent brain, the sandbox is switched on and wired in, the agent was set up in the computer
//!   (a marker file this app writes after its install passed the pinned-file check), and no other agent holds the computer (one-turn agents and
//!   agent brains share one user there, so there is one place: `agent_runs`).
//! - What it gets: the same tool list the Node brain offers (`resources/brain-tools.json`, written by `potato-brain/scripts/export-tools.ts`), the bot's
//!   saved model, and the key relay (`set_acp_relay`; without one the agent has no key and says so).
//! - An agent on this PC (`BrainAgent::pc`) needs none of that: only the agent being found here, in a version that was tested, with its
//!   lock not failed. It answers only the owner's own words (`send_as` refuses the rest), and is not counted toward any money limit.
//! - The words for what blocks it are here (`acp_blocked_words`), in plain language, one place.

use super::*;
use crate::acp::brains::{self, BrainAgent};
use crate::potato::{acp_host, bot_tools_link, cards, key_relay, providers};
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

/// Its lock was tested with this version.
fn tested(agent: &BrainAgent, version: &str) -> bool {
    agent.pc.as_ref().is_some_and(|pc| pc.lock.versions.contains(&version))
}

/// Written when the person at this PC sends to a bot on an agent of this PC, or picks one for it.
fn started_mark(root: &Path, bot: &str, agent: &str) -> PathBuf {
    root.join("acp-brains").join("started").join(bot).join(agent)
}

fn untested_path(root: &Path, agent: &str) -> PathBuf {
    root.join("acp-brains").join(format!("{agent}.untested"))
}

/// The service, and (an agent on this PC) the names of the tools this run has.
struct ServicePort(Arc<Service>, Vec<String>);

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

    fn from_owner(&self, bot: &str, message_id: &str) -> bool {
        self.0.inner.lock().bots.get(bot).is_some_and(|rt| rt.owner_ids.contains(message_id))
    }

    fn lock_failed(&self, bot: &str, agent: &'static str) {
        self.0.pc_lock_failed(bot, agent);
    }

    fn pc_version(&self, agent: &'static str, version: &str) {
        self.0.pc_version(agent, version);
    }

    fn pc_models(&self, agent: &'static str, options: &[Value]) {
        // the tests' fake agent must not reach this PC's own model list
        #[cfg(not(test))]
        crate::acp::model_probe::global().remember(&crate::acp::model_probe::LiveProbe, agent, options);
        #[cfg(test)]
        let _ = (agent, options);
    }

    fn card_open(&self, bot: &str) -> bool {
        cards::load(&self.0.root, bot).cards.iter().any(|c| c.state == cards::State::Open)
    }

    fn first_prompt(&self, bot: &str, message_id: &str, text: &str) -> String {
        let Ok(own) = bot_settings::load(&self.0.root, bot) else { return text.to_string() };
        // The first prompt of a new run leaves an agent on this PC without its older replies: the screen says so.
        if let Some(agent) = self.0.pc_agent(bot) {
            let old = store::read_messages(&self.0.root, &store::app_conversation(bot), 50, self.0.home_of(bot).as_deref()).unwrap_or_default();
            if old.iter().any(|m| m.kind == MsgKind::Text && m.from.kind == FromKind::Bot) {
                self.note(bot, &format!("{} can't see its earlier replies here.", agent.label));
            }
        }
        self.0.agent_prompt(bot, &self.0.name_of(bot), &own, message_id, text, &self.1)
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

    /// The agent on this PC this bot's messages would go to, if that is its brain.
    pub(in crate::potato) fn pc_agent(&self, bot: &str) -> Option<&'static BrainAgent> {
        let agent = self.acp_agent(bot).filter(|a| a.pc.is_some())?;
        (self.brain_of(bot) == BrainKind::Acp).then_some(agent)
    }

    /// Off until the app restarts, for every bot: the others that run it are stopped too.
    fn pc_lock_failed(&self, bot: &str, agent: &'static str) {
        self.pc_off.lock().insert(agent);
        let running: Vec<String> = self.inner.lock().bots.iter().filter(|(id, rt)| *id != bot && rt.session.is_some()).map(|(id, _)| id.clone()).collect();
        for other in running {
            if self.acp_agent(&other).is_some_and(|a| a.id == agent) {
                self.stop_bot(&other);
            }
        }
    }

    /// How the agent on this PC stands, found without running it: `ready`, `not_found`, `untested` (the version its last run reported
    /// is not one the lock was proven on) or `stopped` (its lock failed; until the app restarts).
    pub(in crate::potato) fn pc_state(&self, agent: &BrainAgent) -> &'static str {
        if self.pc_off.lock().contains(agent.id) {
            return "stopped";
        }
        let host = self.pc_host.lock().clone();
        if !host.found(agent) {
            return "not_found";
        }
        // `<stamp of the file>\n<version it reported>`: an app update that tests that version clears it
        let seen = std::fs::read_to_string(untested_path(&self.root, agent.id)).unwrap_or_default();
        match seen.rsplit_once('\n') {
            Some((stamp, version)) if stamp == host.stamp(agent) && !tested(agent, version) => "untested",
            _ => "ready",
        }
    }

    /// Only `ready` can be picked.
    pub(in crate::potato) fn pc_ready(&self, agent: &BrainAgent) -> bool {
        self.pc_state(agent) == "ready"
    }

    /// A message still goes to a bot already on an `untested` one: the run's own version check refuses it, in its own words.
    pub(in crate::potato) fn pc_usable(&self, agent: &BrainAgent) -> bool {
        matches!(self.pc_state(agent), "ready" | "untested")
    }

    /// What the version check of a run found, kept for the file it was run from.
    fn pc_version(&self, agent: &str, version: &str) {
        let Some(agent) = brains::find(agent) else { return };
        let path = untested_path(&self.root, agent.id);
        if tested(agent, version) {
            let _ = std::fs::remove_file(path);
        } else {
            let stamp = self.pc_host.lock().clone().stamp(agent);
            let _ = path.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(path, format!("{stamp}\n{version}"));
        }
    }

    /// The press that lets an agent on this PC be started for this bot (a phone message alone never does). Nothing for another brain.
    pub fn pc_confirm(&self, bot: &str) {
        let Some(agent) = self.pc_agent(bot) else { return };
        let path = started_mark(&self.root, bot, agent.id);
        let _ = path.parent().map(std::fs::create_dir_all);
        if let Err(e) = std::fs::write(path, b"") {
            tracing::warn!(%bot, error = %e, "could not save that this bot may start its agent");
        }
    }

    /// Nobody at this PC started it for this bot yet. A lock folder of the bot says an earlier version really ran it.
    pub fn needs_pc_confirm(&self, bot: &str) -> bool {
        self.pc_agent(bot).is_some_and(|a| !started_mark(&self.root, bot, a.id).exists() && !crate::acp::pc_lock::dir(&self.root, a.id, bot).exists())
    }

    /// The person picked a brain for this bot on this PC. An agent of this PC is first started with its lock, asked only for its
    /// version, and closed; a version the lock was not tested with is not picked.
    pub fn pick_acp_brain(&self, bot: &str, agent: Option<&str>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        if let Some(a) = agent.and_then(brains::find).filter(|a| a.pc.is_some() && self.pc_ready(a)) {
            let work = acp_host::work_dir(&self.root, "_probe").join(uuid::Uuid::new_v4().to_string());
            let host = self.pc_host.lock().clone();
            let asked = super::super::acp_brain::ask_version(&*host.opener(a, &work, None), Limits::default().setup);
            let _ = std::fs::remove_dir_all(&work);
            let version = asked.map_err(|why| err("POTATO_BAD_AGENT", format!("{} could not be started on this computer, so it was not picked. {why}", a.label)))?;
            self.pc_version(a.id, &version);
            if !tested(a, &version) {
                return Err(err("POTATO_BAD_AGENT", format!("This version of {} has not been checked yet, so it was not picked.", a.label)));
            }
        }
        let saved = self.set_acp_brain(bot, agent)?;
        self.pc_confirm(bot);
        Ok(saved)
    }

    /// The agent rows of the model menu. One on this PC is always listed, with how it stands.
    pub(super) fn acp_agent_views(&self) -> Vec<bot_settings::AcpAgentView> {
        brains::AGENTS
            .iter()
            .map(|a| {
                let on_pc = a.pc.is_some();
                let state = on_pc.then(|| self.pc_state(a));
                let setup_done = state.map_or_else(|| setup_done(&self.root, a.id), |s| s == "ready");
                bot_settings::AcpAgentView { id: a.id.to_string(), label: a.label.to_string(), setup_done, on_pc, state }
            })
            .collect()
    }

    /// What stops an agent brain from starting, found without starting anything: the computer, the set up, the shared place.
    pub(in crate::potato) fn acp_preflight(&self, bot: &str) -> Option<Blocked> {
        // On this PC: no computer, no set up, and no shared place (the keeper already runs one brain per bot).
        if let Some(agent) = self.acp_agent(bot).filter(|a| a.pc.is_some()) {
            return (!self.pc_usable(agent)).then_some(Blocked::NeedsAgent);
        }
        let ready = self.sandbox_offered() && self.acp_agent(bot).is_some_and(|a| setup_done(&self.root, a.id));
        if !ready || self.agent_runs.lock().keys().any(|other| other != bot) {
            return Some(Blocked::NeedsAgent);
        }
        None
    }

    /// The plain sentence for `Blocked::NeedsAgent`.
    pub(in crate::potato) fn acp_blocked_words(&self, bot: &str) -> String {
        let Some(agent) = self.acp_agent(bot) else { return "Pick an agent for this bot on the Advanced tab.".to_string() };
        if agent.pc.is_some() {
            if self.pc_usable(agent) && self.needs_pc_confirm(bot) {
                return "On your PC, pick an agent for this helper once.".to_string();
            }
            return match self.pc_state(agent) {
                "stopped" => format!("{} is off until the app restarts, because it used a tool that should have been refused.", agent.label),
                "untested" => format!("This version of {} has not been checked yet, so it is not used.", agent.label),
                _ => format!("{} was not found on this computer.", agent.label),
            };
        }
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
        if agent.pc.is_some() {
            return self.start_pc_brain(bot, agent, own);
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
            cwd: crate::potato::custom_agents::AGENT_HOME.to_string(),
            port: Arc::new(ServicePort(me, Vec::new())),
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

    /// The bot's tools for an agent on this PC, when it has a computer for them to act in.
    fn pc_tools(&self, agent: &'static BrainAgent, own: &BotSettings) -> (Option<bot_tools_link::ToolServer>, Vec<Value>) {
        let host = self.pc_host.lock().clone();
        let server = host.tool_server(agent).filter(|_| self.sandbox_offered());
        let tools = server.as_ref().map(|_| bot_tools_link::offered(&tool_specs(), &own.tools, own.pc_outside_tools)).unwrap_or_default();
        (server, tools)
    }

    /// What a run of an agent on this PC is fixed to from its start: its tools, its model and how much it asks. A run made with
    /// something else is replaced before the next message. (Its instructions and name go with every message.)
    pub(super) fn pc_fixed(&self, bot: &str, agent: &'static BrainAgent) -> String {
        let own = bot_settings::load(&self.root, bot).unwrap_or_default();
        let tools: Vec<String> = self.pc_tools(agent, &own).1.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect();
        let model = bot_settings::saved_acp_model(&self.root, bot).filter(|m| m.agent == agent.id).map(|m| m.model);
        format!("{:?}", (agent.id, tools, model, super::super::risk::level_for(&self.root, bot)))
    }

    fn start_pc_brain(&self, bot: &str, agent: &'static BrainAgent, own: &BotSettings) -> std::result::Result<Box<dyn Child>, Option<Blocked>> {
        // Every start goes through here: phone, Try again, a queued message.
        if self.needs_pc_confirm(bot) {
            return Err(Some(Blocked::NeedsAgent));
        }
        let me = self.me.upgrade().ok_or(None)?;
        // a new empty folder for every start: what was left in an old one is not read again
        let work = acp_host::work_dir(&self.root, bot).join(uuid::Uuid::new_v4().to_string());
        let (server, tools) = self.pc_tools(agent, own);
        let host = self.pc_host.lock().clone();
        // as the agent will call them
        let before = agent.pc.as_ref().and_then(|pc| pc.tools.as_ref()).map_or("", |t| t.prefix);
        let names = tools.iter().filter_map(|t| t["name"].as_str()).map(|n| format!("{before}{}{n}", bot_tools_link::PREFIX)).collect();
        let cfg = Config {
            bot: bot.to_string(),
            agent,
            tools: Value::Array(tools),
            wanted_model: bot_settings::saved_acp_model(&self.root, bot).filter(|m| m.agent == agent.id).map(|m| m.model),
            script: String::new(),
            cwd: work.to_string_lossy().into_owned(),
            port: Arc::new(ServicePort(me, names)),
            opener: host.opener(agent, &work, server),
            relay: Arc::new(acp_host::NoKey),
            limits: Limits::default(),
            on_exit: Box::new(|| {}),
        };
        match AcpChild::start(cfg) {
            Ok(child) => Ok(Box::new(child)),
            Err(e) => {
                tracing::warn!(%bot, error = %e, "could not start the agent brain");
                Err(None)
            }
        }
    }

    /// The bot's switch for the tools that bring in outside text, for an agent on this PC. A running agent is stopped.
    pub fn set_pc_outside_tools(&self, bot: &str, on: bool) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let before = bot_settings::load(&self.root, bot)?.pc_outside_tools;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.pc_outside_tools = on;
            Ok(())
        })?;
        if before != on {
            self.stop_bot(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// Picks an agent brain for the bot (`None`: back to the default brain). Only listed agents are accepted.
    pub fn set_acp_brain(&self, bot: &str, agent: Option<&str>) -> Result<BotSettings> {
        self.require_bot(bot)?;
        let agent = match agent {
            Some(id) => Some(brains::find(id).ok_or_else(|| err("POTATO_BAD_AGENT", "That agent cannot be a brain yet."))?.id.to_string()),
            None => None,
        };
        if let Some(a) = agent.as_deref().and_then(brains::find).filter(|a| a.pc.is_some() && !self.pc_ready(a)) {
            return Err(err("POTATO_BAD_AGENT", format!("{} cannot be used on this computer right now, so it was not picked.", a.label)));
        }
        let before = bot_settings::load(&self.root, bot)?;
        let saved = bot_settings::update(&self.root, bot, |s| {
            s.brain = agent.as_ref().map(|_| BrainKind::Acp);
            s.acp_brain = agent.clone();
            Ok(())
        })?;
        if before.brain != saved.brain || before.acp_brain != saved.acp_brain {
            self.retire_brain(bot);
        }
        self.host.changed(bot);
        Ok(saved)
    }

    /// The "Set up in its computer" button: installs the agent (3 tries), then remembers it. Plain words on failure.
    pub fn setup_acp_brain(&self, agent: &str) -> std::result::Result<(), String> {
        let agent = brains::find(agent).ok_or("That agent cannot be a brain yet.")?;
        if agent.pc.is_some() {
            return Err(format!("{} runs on this computer and needs no set up.", agent.label));
        }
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

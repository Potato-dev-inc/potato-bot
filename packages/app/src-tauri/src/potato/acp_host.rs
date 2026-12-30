//! An agent on this PC as a bot's brain (`acp_brain.rs`): how it is found, started and ended.
//!
//! It is started hidden, in a new empty folder for every start (`<app data>/potato/agent-work/<bot>/<start>`), with only the basic environment, in a job object so
//! everything it starts ends with it (`acp/job.rs`). The folder is not a wall: the agent runs as the person and can read this PC. It gets no
//! key (it uses its own sign-in, which this app never opens). Its only tools are the bot's (`bot_tools_link.rs`), when the bot has a computer.

use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::acp::brains::BrainAgent;
use crate::acp::config::{self, AgentConfig, RealHost};
use crate::acp::job::{self, Containment};
use crate::acp::pc_lock;

use super::acp_brain::{Grant, Opener, Relay, RelayFailure};
use super::bot_tools_link::{self, ToolServer};
use super::sandbox::acp_open::{Pipes, Start};
use super::sandbox::wsl::{Pipe, WslError};

/// The folder of all work folders, below the bot store.
pub const WORK_DIR: &str = "agent-work";

pub fn work_dir(root: &Path, bot: &str) -> PathBuf {
    root.join(WORK_DIR).join(bot)
}

/// What the service needs from this PC. A test replaces it, so no test ever starts a real program.
pub trait PcHost: Send + Sync {
    fn found(&self, agent: &BrainAgent) -> bool;
    /// What says which program file it is, read without running it. A version judged untested is forgotten when this changes.
    fn stamp(&self, _agent: &BrainAgent) -> String {
        String::new()
    }
    /// `tools`: the server of the bot's tools, for a run that is offered some.
    fn opener(&self, agent: &'static BrainAgent, work: &Path, tools: Option<ToolServer>) -> Arc<dyn Opener>;
    /// How the agent starts the server of the bot's tools. `None`: it is offered none.
    fn tool_server(&self, _agent: &BrainAgent) -> Option<ToolServer> {
        None
    }
}

pub fn default_host() -> Arc<dyn PcHost> {
    #[cfg(not(test))]
    {
        Arc::new(ThisPc)
    }
    #[cfg(test)]
    {
        Arc::new(NoPc)
    }
}

#[cfg(not(test))]
struct ThisPc;

#[cfg(not(test))]
impl PcHost for ThisPc {
    fn tool_server(&self, agent: &BrainAgent) -> Option<ToolServer> {
        agent.pc.as_ref().filter(|pc| pc.tools.is_some()).and_then(|_| bot_tools_link::tool_server())
    }

    fn found(&self, agent: &BrainAgent) -> bool {
        use crate::acp::config::HostEnv;
        agent.pc.as_ref().is_some_and(|pc| RealHost.which(pc.command).is_some())
    }

    fn stamp(&self, agent: &BrainAgent) -> String {
        use crate::acp::config::HostEnv;
        let Some(path) = agent.pc.as_ref().and_then(|pc| RealHost.which(pc.command)) else { return String::new() };
        let meta = std::fs::metadata(&path).ok();
        format!("{}|{}|{:?}", path.display(), meta.as_ref().map_or(0, |m| m.len()), meta.and_then(|m| m.modified().ok()))
    }

    fn opener(&self, agent: &'static BrainAgent, work: &Path, tools: Option<ToolServer>) -> Arc<dyn Opener> {
        Arc::new(PcOpener::new(agent, agent.pc_config().unwrap_or_default(), work, tools))
    }
}

#[cfg(test)]
struct NoPc;

#[cfg(test)]
impl PcHost for NoPc {
    fn found(&self, _: &BrainAgent) -> bool {
        false
    }

    fn opener(&self, agent: &'static BrainAgent, work: &Path, tools: Option<ToolServer>) -> Arc<dyn Opener> {
        Arc::new(PcOpener::new(agent, AgentConfig::default(), work, tools))
    }
}

/// An agent on this PC uses its own sign-in: nothing is handed to it.
pub struct NoKey;

impl Relay for NoKey {
    fn grant(&self, _bot: &str, _agent: &str) -> Result<Grant, RelayFailure> {
        Ok(Grant { env: Vec::new(), token: String::new() })
    }

    fn revoke(&self, _grant: &Grant) {}
}

/// The lock's hook is run by `cmd /c`. The real one is used (`ComSpec`, and first on PATH), whatever the person's environment names.
fn own_shell(env: &mut Vec<(OsString, OsString)>, system32: &Path) {
    let take = |env: &mut Vec<(OsString, OsString)>, name: &str| {
        let at = env.iter().position(|(n, _)| n.eq_ignore_ascii_case(name));
        at.map(|at| env.remove(at).1)
    };
    let mut path = system32.as_os_str().to_os_string();
    if let Some(rest) = take(env, "PATH") {
        path.push(";");
        path.push(rest);
    }
    take(env, "ComSpec");
    env.push(("PATH".into(), path));
    env.push(("ComSpec".into(), system32.join("cmd.exe").into_os_string()));
}

#[cfg(windows)]
fn system32() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buffer = [0u16; 260];
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    (n > 0 && n < buffer.len()).then(|| OsString::from_wide(&buffer[..n]).into())
}

/// The registry value is there and not empty.
#[cfg(windows)]
fn value_set(root: windows_sys::Win32::System::Registry::HKEY, key: &str, name: &str) -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, RRF_NOEXPAND, RRF_RT_ANY};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let mut data = [0u16; 8];
    let mut size = std::mem::size_of_val(&data) as u32;
    let rc = unsafe { RegGetValueW(root, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_ANY | RRF_NOEXPAND, std::ptr::null_mut(), data.as_mut_ptr().cast(), &mut size) };
    match rc {
        windows_sys::Win32::Foundation::ERROR_SUCCESS => data[0] != 0,
        // longer than the buffer: certainly not empty
        windows_sys::Win32::Foundation::ERROR_MORE_DATA => true,
        _ => false,
    }
}

/// `cmd` runs `AutoRun` before the hook's command, and what it prints would spoil the hook's answer.
fn autorun_set() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().any(|root| value_set(root, "Software\\Microsoft\\Command Processor", "AutoRun"))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Makes the empty folder of this start, and removes the ones of earlier starts beside it (only folders named as we name them).
/// The empty `.git` is there so a search for project files does not go further up.
fn fresh_folder(work: &Path) -> std::io::Result<()> {
    let bot = work.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    // through a link the clearing would be in another folder
    let link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    if link(bot) || bot.parent().is_some_and(link) {
        return Err(std::io::Error::other("a link is in the way"));
    }
    std::fs::create_dir_all(work.join(".git"))?;
    for old in std::fs::read_dir(bot)?.flatten() {
        let ours = old.file_name().to_str().is_some_and(|n| uuid::Uuid::parse_str(n).is_ok());
        if ours && old.path() != work && old.file_type().is_ok_and(|t| t.is_dir()) {
            // one still in use stays, and goes at a later start
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    Ok(())
}

/// An empty file under every name the program reads project files from, held so that others can only read it: nobody can put a folder
/// there, write into it or take it away while the program runs. The system lets go of them when the app ends, also by a crash.
/// If the program ever fails to start or answer, look here first.
fn hold_names(work: &Path, names: &[&str]) -> std::io::Result<Vec<std::fs::File>> {
    names
        .iter()
        .map(|name| {
            let path = work.join(name);
            std::fs::File::create_new(&path)?;
            let mut open = std::fs::OpenOptions::new();
            open.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                open.share_mode(1); // FILE_SHARE_READ: no write and no delete sharing
            }
            let held = open.open(&path)?;
            // written to between the two steps: not ours any more
            (held.metadata()?.len() == 0).then_some(held).ok_or_else(|| std::io::Error::other("a file was changed"))
        })
        .collect()
}

/// The work folder holds what was put there for this start and nothing else: the empty `.git` and the held names.
fn only_ours(work: &Path, names: &[&str]) -> bool {
    let empty = |dir: PathBuf| std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none());
    std::fs::read_dir(work).is_ok_and(|entries| {
        entries.into_iter().all(|e| {
            let Ok(e) = e else { return false };
            let ours = if e.file_name() == ".git" { empty(e.path()) } else { names.iter().any(|n| e.file_name() == *n) && e.metadata().is_ok_and(|m| m.is_file() && m.len() == 0) };
            if !ours {
                tracing::warn!(name = ?e.file_name(), "something was added to the work folder of an agent on this PC");
            }
            ours
        })
    })
}

pub struct PcOpener {
    agent: &'static BrainAgent,
    cfg: AgentConfig,
    work: PathBuf,
    job: Mutex<Option<Arc<Containment>>>,
    /// Where this run's lock was written, and what it holds.
    lock_dir: Mutex<Option<(PathBuf, pc_lock::Files)>>,
    tools: Option<ToolServer>,
    held: Mutex<Vec<std::fs::File>>,
    pub(super) autorun: fn() -> bool,
}

impl PcOpener {
    pub fn new(agent: &'static BrainAgent, cfg: AgentConfig, work: &Path, tools: Option<ToolServer>) -> Self {
        Self { agent, cfg, work: work.to_path_buf(), job: Mutex::new(None), lock_dir: Mutex::new(None), held: Mutex::new(Vec::new()), tools, autorun: autorun_set }
    }
}

impl Opener for PcOpener {
    fn open(&self, start: &Start) -> Result<Pipes, String> {
        fresh_folder(&self.work).map_err(|_| "Its folder could not be made.".to_string())?;
        let mut cfg = self.cfg.clone();
        let mut link_file = None;
        if let Some(pc) = self.agent.pc.as_ref() {
            if (self.autorun)() {
                return Err("A Command Processor AutoRun setting on this PC can break its lock. Remove it, then press Stop and send your message again.".to_string());
            }
            // `<root>/agent-work/<bot>/<start>`: the lock goes to `<root>/agent-config/<agent>/<bot>`.
            let (Some(base), Some(bot)) = (self.work.ancestors().nth(3), self.work.parent().and_then(Path::file_name).and_then(|n| n.to_str())) else { return Err("Its lock could not be set up.".to_string()) };
            // Its own project files above the work folder can switch the hook off.
            let above = self.work.ancestors().skip(1).take(3);
            if let Some(name) = above.flat_map(|dir| pc.lock.project_files.iter().filter(move |name| dir.join(name).symlink_metadata().is_ok())).next() {
                return Err(format!("A file named {name} in its work folders can unlock it. Remove it, then press Stop and send your message again."));
            }
            // the sentence is here, not only in `pc_lock`: the zh table is checked against this folder's words
            // The two-hook lock only for a run that really has tools: else the one that refuses everything, and no server.
            let offered = start.tools.as_array().filter(|t| !t.is_empty());
            let with_tools = pc.tools.as_ref().zip(self.tools.as_ref()).zip(offered);
            let files = match with_tools {
                Some(((lock, server), tools)) => {
                    let link = server.write_link(base, &start.bot, &start.token).map_err(|_| "Its tools could not be set up.".to_string())?;
                    let mut files = pc_lock::files(lock.files);
                    files.push((lock.servers_file, server.config(&link, tools)));
                    link_file = Some(link);
                    files
                }
                None => pc_lock::files(pc.lock.files),
            };
            pc_lock::apply(&mut cfg, &pc.lock, &files, base, self.agent.id, bot).map_err(|_| "Its lock could not be set up.".to_string())?;
            *self.lock_dir.lock() = Some((pc_lock::dir(base, self.agent.id, bot), files));
            *self.held.lock() = hold_names(&self.work, pc.lock.project_files).map_err(|_| "Its folder could not be made.".to_string())?;
        }
        #[allow(unused_mut)] // only Windows changes it
        let mut spec = config::resolve_spawn(&cfg, &RealHost, &self.work).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        if self.agent.pc.is_some() {
            own_shell(&mut spec.env, &system32().ok_or("The Windows folder could not be found.")?);
        }
        let mut command = crate::proc_util::hidden_command(&spec.program);
        command
            .args(&spec.args)
            .env_clear()
            .envs(spec.env.iter().map(|(n, v)| (n, v)))
            .current_dir(&self.work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let (mut child, job) = job::spawn_held(&mut command).map_err(|e| format!("The program did not start ({e})."))?;
        let job = Arc::new(job);
        *self.job.lock() = Some(job.clone());
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (tx, rx) = mpsc::channel();
        if let Some(stdout) = stdout {
            std::thread::Builder::new()
                .name("potato-acp-pc".into())
                .spawn(move || {
                    let mut lines = std::io::BufReader::new(stdout);
                    let mut line = Vec::new();
                    while lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                        if tx.send(String::from_utf8_lossy(&line).trim_end().to_string()).is_err() {
                            break;
                        }
                        line.clear();
                    }
                })
                .map_err(|_| "The program could not be read.".to_string())?;
        }
        let tools: Box<dyn Pipe> = match start.tools.as_array().zip(link_file) {
            Some((tools, file)) => Box::new(bot_tools_link::open(&start.bot, &start.token, tools, Some(file))),
            None => Box::new(NoTools),
        };
        Ok(Pipes { agent: Box::new(PcPipe { child: Some(child), stdin, rx, job }), tools })
    }

    fn lock_intact(&self) -> bool {
        let lock = self.agent.pc.as_ref().map(|pc| &pc.lock);
        lock.zip(self.lock_dir.lock().as_ref()).is_none_or(|(lock, (dir, files))| pc_lock::intact(files, dir) && only_ours(&self.work, lock.project_files))
    }

    fn clear(&self) {
        if let Some(job) = self.job.lock().take() {
            job.terminate();
        }
        self.held.lock().clear();
    }

    fn cut(&self) {
        if let Some(job) = self.job.lock().as_ref() {
            job.terminate();
        }
    }
}

struct PcPipe {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    rx: mpsc::Receiver<String>,
    job: Arc<Containment>,
}

impl Pipe for PcPipe {
    fn send(&mut self, line: &str) -> Result<(), WslError> {
        let closed = || WslError::Start("the pipe is closed".to_string());
        let stdin = self.stdin.as_mut().ok_or_else(closed)?;
        stdin.write_all(line.as_bytes()).and_then(|_| stdin.write_all(b"\n")).and_then(|_| stdin.flush()).map_err(|_| closed())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        match self.rx.recv_timeout(timeout) {
            Ok(line) => Ok(Some(line)),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(WslError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
        }
    }

    fn alive(&mut self) -> bool {
        self.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// Closes its input, gives it a moment to leave by itself, then ends it and everything it started.
    fn stop(&mut self) {
        self.stdin.take();
        let Some(mut child) = self.child.take() else { return };
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(1) && matches!(child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.job.terminate();
        let _ = child.wait();
    }
}

impl Drop for PcPipe {
    fn drop(&mut self) {
        self.stop();
    }
}

/// No tool: a pipe that is open and always quiet (a closed one ends the run).
struct NoTools;

impl Pipe for NoTools {
    fn send(&mut self, _: &str) -> Result<(), WslError> {
        Ok(())
    }
    fn recv(&mut self, _: Duration) -> Result<Option<String>, WslError> {
        Err(WslError::Timeout)
    }
    fn alive(&mut self) -> bool {
        true
    }
    fn stop(&mut self) {}
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_held_name_cannot_be_replaced_and_anything_added_is_seen() {
        let work = std::env::temp_dir().join(format!("pm-held-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(work.join(".git")).unwrap();
        let names = [".agents", "GEMINI.md"];
        let held = hold_names(&work, &names).unwrap();
        let at = work.join(".agents");
        assert!(std::fs::read(&at).unwrap().is_empty(), "the program can read it");
        assert!(std::fs::write(&at, "x").is_err() && std::fs::remove_file(&at).is_err());
        assert!(std::fs::rename(&at, work.join("moved")).is_err() && std::fs::create_dir_all(&at).is_err());
        assert!(only_ours(&work, &names));
        std::fs::write(work.join("mcp_config.json"), "{}").unwrap();
        assert!(!only_ours(&work, &names));
        std::fs::remove_file(work.join("mcp_config.json")).unwrap();
        std::fs::write(work.join(".git/config"), "x").unwrap();
        assert!(!only_ours(&work, &names));
        drop(held);
        std::fs::remove_dir_all(work).unwrap();
    }

    #[test]
    fn the_hook_gets_the_real_cmd_first_and_a_set_registry_value_is_seen() {
        let sys = system32().unwrap();
        assert!(sys.join("cmd.exe").is_file());
        let mut env: Vec<(OsString, OsString)> = vec![("Path".into(), "C:\\planted".into()), ("COMSPEC".into(), "C:\\planted\\cmd.exe".into())];
        own_shell(&mut env, &sys);
        assert_eq!(env.len(), 2);
        assert_eq!(env[0].1.to_string_lossy(), format!("{};C:\\planted", sys.display()));
        assert_eq!(env[1].1, sys.join("cmd.exe").into_os_string());
        use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        let key = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
        assert!(value_set(HKEY_LOCAL_MACHINE, key, "ProductName"));
        assert!(!value_set(HKEY_LOCAL_MACHINE, key, "PmNoSuchValue"));
    }
}

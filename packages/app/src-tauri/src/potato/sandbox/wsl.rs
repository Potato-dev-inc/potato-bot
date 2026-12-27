//! The ONE door to `wsl.exe` for the Potato Bot sandbox.
//!
//! Every call goes through `gate` (reached by `run`, `run_streaming` and `spawn_holder`). The gate
//!
//! - looks at the arguments and accepts only the few call shapes the sandbox needs (list, status, install,
//!   import, export, terminate, unregister, run-in-the-distro with `--exec`);
//! - accepts a distro name only when it is `^pm-sbx-[a-z0-9-]{1,40}$`, so the person's own distros can
//!   never be touched;
//! - refuses the flags in `REFUSED_FLAGS` (the one that stops every distro, the ones that change the
//!   default distro, update WSL or manage a distro), whatever else is in the call;
//! - lets only the one call that enables the Windows Linux feature run elevated, and only when the
//!   caller holds a `Consent` (made on the person's button press, never by install code);
//! - sends scripts over stdin, never through a shell string built from data.
//!
//! The real runner starts `wsl.exe` through `proc_util::hidden_command` (no window). A fake runner can be
//! injected, so everything above it is tested without WSL. This file never reads or writes the WSL
//! settings file of the person.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const NAME_PREFIX: &str = "pm-sbx-";
pub const MAX_NAME_SUFFIX: usize = 40;
/// The one distro image the sandbox installs.
pub const DISTRO_IMAGE: &str = "Ubuntu-24.04";
/// `wsl.exe` output is kept up to this many bytes (the rest is read and dropped).
pub const OUTPUT_CAP: usize = 8 * 1024 * 1024;
/// The biggest script or archive sent over stdin.
pub const STDIN_CAP: usize = 64 * 1024 * 1024;
/// Exit code of the feature install that means "worked, restart Windows".
pub const EXIT_RESTART_NEEDED: i32 = 3010;

pub const SHORT: Duration = Duration::from_secs(30);
pub const LONG: Duration = Duration::from_secs(30 * 60);
/// `wsl --install` downloads about 340 MB and cannot resume: at 150 KB/s that is 40 minutes. Cancel still ends it.
pub const DOWNLOAD: Duration = Duration::from_secs(8 * 60 * 60);

/// Words that are refused anywhere in a call, even in the argv of a program run inside the distro. The
/// first one stops every distro of the person.
pub const REFUSED_ANYWHERE: &[&str] = &["--shutdown", "--set-default", "--update", "--manage"];

/// More flags that wsl.exe itself must never be given (the part of the call before `--exec`).
pub const REFUSED_FLAGS: &[&str] = &[
    "-s",
    "--set-default-version",
    "--set-version",
    "--mount",
    "--unmount",
    "--import-in-place",
    "--debug-shell",
    "--system",
    "--uninstall",
];

/// The accounts a call may run as inside the distro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestUser {
    Root,
    Pm,
    /// The account the page tool runs as for a lent web app. Nothing else runs as it, and `pm` (the bot's shell) cannot become it.
    Lend,
}

impl GuestUser {
    pub fn as_str(self) -> &'static str {
        match self {
            GuestUser::Root => "root",
            GuestUser::Pm => "pm",
            GuestUser::Lend => "pm-lend",
        }
    }
}

/// What every program run as `pm` starts with: `wsl -u pm` injects the WSLg variables (`WAYLAND_DISPLAY`, `PULSE_SERVER`,
/// ...), so the sandbox's own display and runtime folder are set and the WSLg ones are removed. `Wsl::exec` puts this in front
/// of the program and the gate refuses a `pm` call that lacks it, so nothing run as `pm` can reach WSLg by forgetting it.
pub const PM_ENV: &[&str] = &[
    "/usr/bin/env",
    "-u",
    "WAYLAND_DISPLAY",
    "-u",
    "PULSE_SERVER",
    "-u",
    "XDG_SESSION_TYPE",
    "DISPLAY=:99",
    "XDG_RUNTIME_DIR=/tmp/pm-runtime",
];

/// `^pm-sbx-[a-z0-9-]{1,40}$`
pub fn valid_name(name: &str) -> bool {
    match name.strip_prefix(NAME_PREFIX) {
        Some(rest) => {
            (1..=MAX_NAME_SUFFIX).contains(&rest.len())
                && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        }
        None => false,
    }
}

/// A distro name that passed `valid_name`. The only kind of name the rest of the sandbox handles.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SandboxName(String);

impl SandboxName {
    pub fn new(name: &str) -> Result<Self, WslError> {
        if valid_name(name) {
            Ok(Self(name.to_string()))
        } else {
            Err(WslError::Refused("a sandbox name is pm-sbx- followed by 1 to 40 of a-z, 0-9 and -"))
        }
    }

    /// The name the app uses for the one sandbox a person has.
    pub fn main() -> Self {
        Self("pm-sbx-main".to_string())
    }

    /// The name of the Panacea computer: its own distro, so the Ubuntu one is never touched by it.
    pub fn panacea() -> Self {
        Self("pm-sbx-panacea".to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SandboxName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a call did not give an answer. Text that `wsl.exe` printed is kept for the log, never shown raw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WslError {
    /// The gate refused the call. Nothing started.
    Refused(&'static str),
    /// There is no `wsl.exe` on this computer.
    NotAvailable,
    /// The call took too long. Its process was killed.
    Timeout,
    /// The process did not start (the OS text, for the log).
    Start(String),
    /// The caller's cancel flag was set: the process was killed (with its children) and nothing more ran.
    Cancelled,
    /// The process ended with a failure code. A short cleaned piece of what it printed.
    Failed { code: Option<i32>, detail: String },
}

impl std::fmt::Display for WslError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WslError::Refused(why) => write!(f, "refused: {why}"),
            WslError::NotAvailable => f.write_str("Windows' Linux feature is not available"),
            WslError::Timeout => f.write_str("the Linux call took too long"),
            WslError::Cancelled => f.write_str("the Linux call was cancelled"),
            WslError::Start(e) => write!(f, "could not start wsl: {e}"),
            WslError::Failed { code, detail } => write!(f, "wsl failed (code {code:?}): {detail}"),
        }
    }
}

impl std::error::Error for WslError {}

/// What a finished call printed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    /// `wsl.exe`'s own messages are UTF-16; a program inside the distro prints UTF-8. Both read here.
    pub fn stdout_text(&self) -> String {
        decode_text(&self.stdout)
    }

    pub fn stderr_text(&self) -> String {
        decode_text(&self.stderr)
    }

    /// `Err(Failed)` unless the call exited with 0.
    pub fn ok(self) -> Result<Output, WslError> {
        if self.success() {
            Ok(self)
        } else {
            Err(WslError::Failed { code: self.code, detail: short_detail(&self) })
        }
    }
}

fn short_detail(out: &Output) -> String {
    let text = if out.stderr.is_empty() { out.stdout_text() } else { out.stderr_text() };
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    crate::redact::text(line).into_inner().chars().take(200).collect()
}

/// UTF-16LE (with or without a byte order mark) or UTF-8, whichever the bytes are. Carriage returns go.
pub fn decode_text(bytes: &[u8]) -> String {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE])
        || (bytes.len() >= 2 && {
            let pairs = bytes.len() / 2;
            bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count() * 2 > pairs
        });
    let text = if utf16 {
        let body = bytes.strip_prefix(&[0xFF, 0xFE][..]).unwrap_or(bytes);
        let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.replace(['\r', '\u{FEFF}'], "")
}

// ---- the call and the gate -----------------------------------------------------------------------

/// One request to `wsl.exe`: the arguments (argv, no shell), optional stdin, and a time limit.
#[derive(Clone, Debug)]
pub struct Call {
    pub args: Vec<String>,
    pub stdin: Option<Vec<u8>>,
    pub timeout: Duration,
    /// When set to true while the call runs, the runner kills the call's process tree and answers `Cancelled`.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Set only by `Wsl::enable_windows_feature`, which needs a `Consent`.
    consented: bool,
}

impl Call {
    pub fn new(args: &[&str]) -> Self {
        Self { args: args.iter().map(|a| a.to_string()).collect(), stdin: None, timeout: SHORT, cancel: None, consented: false }
    }

    pub fn from_args(args: Vec<String>) -> Self {
        Self { args, stdin: None, timeout: SHORT, cancel: None, consented: false }
    }

    pub fn stdin(mut self, bytes: Vec<u8>) -> Self {
        self.stdin = Some(bytes);
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn cancel(mut self, flag: Option<Arc<AtomicBool>>) -> Self {
        self.cancel = flag;
        self
    }
}

/// What the gate understood a call to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verb {
    List,
    Status,
    /// The feature install: runs elevated, once, when the person pressed the button.
    EnableFeature,
    Install(SandboxName),
    Import(SandboxName),
    Export(SandboxName),
    Unregister(SandboxName),
    Terminate(SandboxName),
    Guest { name: SandboxName, user: GuestUser },
}

/// A call that passed the gate. Only the gate makes one; a runner just carries it out.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub args: Vec<String>,
    pub stdin: Option<Vec<u8>>,
    pub timeout: Duration,
    pub cancel: Option<Arc<AtomicBool>>,
    pub verb: Verb,
}

impl Prepared {
    pub fn elevated(&self) -> bool {
        self.verb == Verb::EnableFeature
    }
}

/// Proof that the person pressed the button that enables Windows' Linux feature. It is made in one
/// place, by the command bound to that button; `guard_tests` fails when install or start code makes one.
pub struct Consent(());

impl Consent {
    pub fn the_person_pressed_the_button() -> Self {
        Consent(())
    }
}

fn plain(arg: &str) -> bool {
    !arg.is_empty() && !arg.chars().any(char::is_control)
}

/// A path or other value in a flag position: not empty, no control characters, not a flag itself.
fn value(arg: &str) -> bool {
    plain(arg) && !arg.starts_with('-')
}

fn name_at(args: &[String], at: usize) -> Result<SandboxName, WslError> {
    SandboxName::new(args.get(at).map(String::as_str).unwrap_or(""))
}

/// Looks at the arguments and says what the call is, or why it is refused.
pub fn check_args(args: &[String]) -> Result<Verb, WslError> {
    let refuse = WslError::Refused;
    let first = args.first().map(String::as_str).ok_or(refuse("no arguments"))?;
    if args.iter().any(|a| !plain(a)) {
        return Err(refuse("an argument is empty or holds a control character"));
    }
    if args.iter().any(|a| REFUSED_ANYWHERE.contains(&a.as_str())) {
        return Err(refuse("this wsl flag is never used by the sandbox"));
    }
    // The other flags are checked only in the part wsl.exe itself reads: after `--exec` everything is the
    // program's own argv (`sh -s` is the program's `-s`, not wsl's).
    let own_end = args.iter().position(|a| a == "--exec").unwrap_or(args.len());
    if args[..own_end].iter().any(|a| REFUSED_FLAGS.contains(&a.as_str())) {
        return Err(refuse("this wsl flag is never used by the sandbox"));
    }
    let rest = &args[1..];
    match first {
        "--list" | "-l" => {
            let ok = rest.iter().all(|a| matches!(a.as_str(), "--verbose" | "-v" | "--quiet" | "-q" | "--running"));
            if ok {
                Ok(Verb::List)
            } else {
                Err(refuse("a list call takes only --verbose, --quiet and --running"))
            }
        }
        "--status" if rest.is_empty() => Ok(Verb::Status),
        "--install" => match rest {
            [flag] if flag == "--no-distribution" => Ok(Verb::EnableFeature),
            [image, n_flag, n, l_flag, dir, launch]
                if image == DISTRO_IMAGE
                    && n_flag == "--name"
                    && l_flag == "--location"
                    && launch == "--no-launch"
                    && value(dir) =>
            {
                Ok(Verb::Install(SandboxName::new(n)?))
            }
            _ => Err(refuse("only the Ubuntu 24.04 sandbox install and the feature install are allowed")),
        },
        "--import" => match rest {
            [_, dir, tar, flag, version]
                if value(dir) && value(tar) && flag == "--version" && version == "2" =>
            {
                Ok(Verb::Import(name_at(rest, 0)?))
            }
            _ => Err(refuse("an import takes a sandbox name, a folder and an archive")),
        },
        "--export" => match rest {
            [_, tar] if value(tar) => Ok(Verb::Export(name_at(rest, 0)?)),
            _ => Err(refuse("an export takes a sandbox name and an archive")),
        },
        "--unregister" if rest.len() == 1 => Ok(Verb::Unregister(name_at(rest, 0)?)),
        "--terminate" | "-t" if rest.len() == 1 => Ok(Verb::Terminate(name_at(rest, 0)?)),
        "-d" | "--distribution" => {
            let name = name_at(rest, 0)?;
            let (user, tail) = match rest.get(1..).unwrap_or(&[]) {
                [u_flag, user, tail @ ..] if u_flag == "-u" || u_flag == "--user" => {
                    let user = match user.as_str() {
                        "root" => GuestUser::Root,
                        "pm" => GuestUser::Pm,
                        "pm-lend" => GuestUser::Lend,
                        _ => return Err(refuse("a call runs as root, pm or pm-lend only")),
                    };
                    (user, tail)
                }
                tail => (GuestUser::Root, tail),
            };
            match tail {
                [exec, program, ..] if exec == "--exec" && program.starts_with('/') => {
                    let program_argv = &tail[1..];
                    let has_env = program_argv.len() > PM_ENV.len() && program_argv.iter().zip(PM_ENV).all(|(a, b)| a == b);
                    if user != GuestUser::Root && !has_env {
                        return Err(refuse("a call as pm starts with the sandbox display and without the WSLg variables"));
                    }
                    Ok(Verb::Guest { name, user })
                }
                _ => Err(refuse("a call into the distro is --exec with an absolute program path")),
            }
        }
        _ => Err(refuse("this wsl call is not one the sandbox makes")),
    }
}

/// Something running that keeps a distro up (its stop is a kill of this one process).
pub trait Holder: Send {
    fn alive(&mut self) -> bool;
    fn stop(&mut self);
}

/// A process left running in the distro that the host talks to line by line over its stdin and stdout (the secret hub).
/// Nothing in the distro can reach it: no port, no socket, no file.
pub trait Pipe: Send {
    /// Sends one line (the newline is added).
    fn send(&mut self, line: &str) -> Result<(), WslError>;
    /// The next line, `Ok(None)` when the process closed its end, `Err(Timeout)` when none came in time.
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError>;
    fn alive(&mut self) -> bool;
    /// Closes its stdin (the process then stops its servers and exits) and kills it if it does not.
    fn stop(&mut self);
}

/// Carries out calls that passed the gate.
pub trait Runner: Send + Sync {
    /// Starts the call and keeps its stdin and stdout for `Pipe`. A runner that cannot says so.
    fn spawn_piped(&self, _call: &Prepared, _limits: PipeLimits) -> Result<Box<dyn Pipe>, WslError> {
        Err(WslError::Start("this runner cannot keep a pipe".to_string()))
    }
    /// Virtualization is off in the PC's firmware settings, so no restart or feature can start the Linux computer.
    fn virtualization_off(&self) -> bool {
        false
    }
    /// Runs the call to its end (or its time limit). `on_line` gets each finished stdout line as it comes.
    fn run(&self, call: &Prepared, on_line: &mut dyn FnMut(&str)) -> Result<Output, WslError>;
    /// Starts the call and leaves it running.
    fn spawn(&self, call: &Prepared) -> Result<Box<dyn Holder>, WslError>;
    /// Runs the call with the file `src` as its stdin, streamed in pieces. `on_sent` gets the bytes written so far. A runner
    /// that cannot says so.
    fn run_file(&self, _call: &Prepared, _src: &Path, _on_sent: &mut dyn FnMut(u64)) -> Result<Output, WslError> {
        Err(WslError::Start("this runner cannot stream a file".to_string()))
    }
}

fn gate(call: Call) -> Result<Prepared, WslError> {
    let verb = check_args(&call.args)?;
    if verb == Verb::EnableFeature && !call.consented {
        return Err(WslError::Refused("the feature install needs the person's button press"));
    }
    if call.stdin.is_some() && !matches!(verb, Verb::Guest { .. }) {
        return Err(WslError::Refused("only a call into the distro takes stdin"));
    }
    if call.stdin.as_ref().is_some_and(|s| s.len() > STDIN_CAP) {
        return Err(WslError::Refused("the stdin stream is too big"));
    }
    Ok(Prepared { args: call.args, stdin: call.stdin, timeout: call.timeout, cancel: call.cancel, verb })
}

/// The one function every `wsl.exe` call passes through (`run_streaming` and `spawn_holder` are the same
/// gate with a line callback, or with the process left running).
pub fn run(runner: &dyn Runner, call: Call) -> Result<Output, WslError> {
    run_streaming(runner, call, &mut |_| {})
}

pub fn run_streaming(runner: &dyn Runner, call: Call, on_line: &mut dyn FnMut(&str)) -> Result<Output, WslError> {
    runner.run(&gate(call)?, on_line)
}

pub fn spawn_piped(runner: &dyn Runner, call: Call, limits: PipeLimits) -> Result<Box<dyn Pipe>, WslError> {
    let prepared = gate(call)?;
    if !matches!(prepared.verb, Verb::Guest { .. }) {
        return Err(WslError::Refused("only a call into the distro can be left running"));
    }
    runner.spawn_piped(&prepared, limits)
}

pub fn spawn_holder(runner: &dyn Runner, call: Call) -> Result<Box<dyn Holder>, WslError> {
    let prepared = gate(call)?;
    if !matches!(prepared.verb, Verb::Guest { .. }) {
        return Err(WslError::Refused("only a call into the distro can be left running"));
    }
    runner.spawn(&prepared)
}

/// Like `run`, but the stdin is the file `src`, streamed as the program takes it (no whole-file buffer, so no `STDIN_CAP`).
/// Only a call into the distro takes one.
pub fn run_with_file(runner: &dyn Runner, call: Call, src: &Path, on_sent: &mut dyn FnMut(u64)) -> Result<Output, WslError> {
    let prepared = gate(call)?;
    if !matches!(prepared.verb, Verb::Guest { .. }) || prepared.stdin.is_some() {
        return Err(WslError::Refused("only a call into the distro takes a file"));
    }
    runner.run_file(&prepared, src, on_sent)
}

// ---- the typed helpers ---------------------------------------------------------------------------

/// One row of `wsl -l -v`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distro {
    pub name: String,
    /// The word `wsl.exe` printed (it is localized); use `Wsl::is_running` to know.
    pub state: String,
    pub version: u8,
    pub is_default: bool,
}

/// Rows of `wsl -l -v` (the header and any message line have no version number and are skipped).
pub fn parse_list(text: &str) -> Vec<Distro> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_default = trimmed.starts_with('*');
        let tokens: Vec<&str> = trimmed.trim_start_matches('*').split_whitespace().collect();
        if tokens.len() < 3 {
            continue;
        }
        let Ok(version) = tokens[tokens.len() - 1].parse::<u8>() else { continue };
        if !(1..=2).contains(&version) {
            continue;
        }
        rows.push(Distro { name: tokens[0].to_string(), state: tokens[1].to_string(), version, is_default });
    }
    rows
}

/// Where Windows' Linux feature stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureState {
    /// No `wsl.exe`, or `wsl --status` fails: the feature is not on.
    Missing,
    /// `--status` answers but the virtual machine cannot start yet (a restart is pending, or virtualization is off).
    RestartPending,
    /// WSL can run a distro. There may be none installed yet.
    Ready,
}

/// What the "no installed distribution" answer says, in the parts that name nothing else.
const NO_DISTRO_MARKS: [&str; 11] = [
    "default_distro_not_found",
    "no_distro",
    "no installed distributions",
    "no distributions",
    "--list --online",
    "-l -o",
    "沒有已安裝",
    "没有已安装",
    "沒有安裝",
    "没有安装",
    "尚未安裝",
];

/// Whether a failed `wsl --list` only means "no distribution is installed". The sentence is translated, so this looks
/// for what is not: the error code `DEFAULT_DISTRO_NOT_FOUND`, the `--list --online` / `--install` hint commands, and a
/// few known translations. Anything that names the optional component, virtualization or an HCS/0x8037 error is a
/// WSL that cannot start, which wins.
pub fn says_no_distros(out: &Output) -> bool {
    if out.success() {
        return false;
    }
    // The decoded text, and the plain ASCII left in the raw bytes (UTF-16 of a sentence that is mostly CJK can fool the
    // decoder; the codes and commands in it are still ASCII).
    let ascii = |b: &[u8]| -> String { b.iter().filter(|c| c.is_ascii() && **c != 0).map(|c| *c as char).collect() };
    let text = format!("{}
{}
{}
{}", out.stdout_text(), out.stderr_text(), ascii(&out.stdout), ascii(&out.stderr));
    let lower = text.to_lowercase();
    let broken = ["optional_component", "optional component", "virtualization", "hcs_e", "0x80370", "0x8007019e", "0x80004005", "createinstance"];
    if broken.iter().any(|b| lower.contains(b)) {
        return false;
    }

    // A failing list that prints something and names no broken part is the localized "no installed distribution" sentence.
    NO_DISTRO_MARKS.iter().any(|m| lower.contains(m)) || !text.trim().is_empty()
}

/// What `enable_windows_feature` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureResult {
    pub restart_needed: bool,
}

/// The typed face of the gate: what the rest of the sandbox calls.
#[derive(Clone)]
pub struct Wsl {
    runner: Arc<dyn Runner>,
    /// When set, every call made through this handle is killed (with its process tree) once the flag turns true.
    cancel: Option<Arc<AtomicBool>>,
}

impl Wsl {
    pub fn new(runner: Arc<dyn Runner>) -> Self {
        Self { runner, cancel: None }
    }

    /// The same Wsl, whose calls stop when `flag` turns true. The original handle is not changed, so a clean-up
    /// made through it still runs.
    pub fn with_cancel(&self, flag: Arc<AtomicBool>) -> Self {
        Self { runner: self.runner.clone(), cancel: Some(flag) }
    }

    fn run_call(&self, call: Call) -> Result<Output, WslError> {
        run(self.runner(), call.cancel(self.cancel.clone()))
    }

    fn run_call_streaming(&self, call: Call, on_line: &mut dyn FnMut(&str)) -> Result<Output, WslError> {
        run_streaming(self.runner(), call.cancel(self.cancel.clone()), on_line)
    }

    /// The real thing, when this computer has `wsl.exe`.
    pub fn live() -> Result<Self, WslError> {
        let exe = wsl_exe().ok_or(WslError::NotAvailable)?;
        Ok(Self::new(Arc::new(LiveRunner::new(exe))))
    }

    pub fn runner(&self) -> &dyn Runner {
        self.runner.as_ref()
    }

    /// Where Windows' Linux feature stands. `--status` alone is not enough: it exits 0 even when WSL 2 cannot start
    /// (the feature was just turned on and Windows has not restarted, or virtualization is off). The distro list is the
    /// first call that needs the virtual machine, so it has to answer too. But a clean PC with WSL on and no distro also
    /// makes the list exit non-zero ("no installed distributions"): that is ready, not broken. The words are localized,
    /// so this judges by the exit codes and by text that is never translated (see `says_no_distros`).
    pub fn feature_state(&self) -> FeatureState {
        let status_ok = self.run_call(Call::new(&["--status"])).map(|o| o.success()).unwrap_or(false);
        if !status_ok {
            return FeatureState::Missing;
        }
        match self.run_call(Call::new(&["--list", "--verbose"])) {
            Ok(out) if out.success() || says_no_distros(&out) => FeatureState::Ready,
            _ => FeatureState::RestartPending,
        }
    }

    pub fn virtualization_off(&self) -> bool {
        self.runner.virtualization_off()
    }

    /// The words for "Linux cannot start yet": a restart helps, unless virtualization is off in the BIOS.
    pub fn restart_text(&self) -> &'static str {
        if self.runner.virtualization_off() {
            super::VIRTUALIZATION_OFF_TEXT
        } else {
            super::RESTART_PENDING_TEXT
        }
    }

    /// True when WSL answers and can run a distro (with or without one installed yet).
    pub fn is_available(&self) -> bool {
        self.feature_state() == FeatureState::Ready
    }

    /// The distros on the PC. None at all is an empty list, not an error; a list that fails for another reason is.
    pub fn list(&self) -> Result<Vec<Distro>, WslError> {
        let out = self.run_call(Call::new(&["--list", "--verbose"]))?;
        if !out.success() {
            if says_no_distros(&out) {
                return Ok(Vec::new());
            }
            return out.ok().map(|_| Vec::new());
        }
        Ok(parse_list(&out.stdout_text()))
    }

    /// True only when WSL positively says this distro is not there. Unlike `list`, an unexplained failure is "don't know".
    pub fn surely_not_installed(&self, name: &SandboxName) -> bool {
        let Ok(out) = self.run_call(Call::new(&["--list", "--verbose"])) else { return false };
        if out.success() {
            return !parse_list(&out.stdout_text()).iter().any(|d| d.name == name.as_str());
        }
        let text = format!("{}\n{}", out.stdout_text(), out.stderr_text()).to_lowercase();
        says_no_distros(&out) && NO_DISTRO_MARKS.iter().any(|m| text.contains(m))
    }

    /// Only the distros that are ours; everything else on the PC is not looked at again.
    pub fn list_ours(&self) -> Result<Vec<Distro>, WslError> {
        Ok(self.list()?.into_iter().filter(|d| valid_name(&d.name)).collect())
    }

    pub fn is_installed(&self, name: &SandboxName) -> Result<bool, WslError> {
        Ok(self.list_ours()?.iter().any(|d| d.name == name.as_str()))
    }

    /// Asks for the running distros by name only (the words around them are localized, the names are not).
    pub fn is_running(&self, name: &SandboxName) -> Result<bool, WslError> {
        let out = self.run_call(Call::new(&["--list", "--running", "--quiet"]))?;
        Ok(out.stdout_text().lines().any(|l| l.trim().trim_start_matches('*').trim() == name.as_str()))
    }

    pub fn install_distro(&self, name: &SandboxName, dir: &Path) -> Result<(), WslError> {
        self.install_distro_streaming(name, dir, &mut |_| {})
    }

    /// Like `install_distro`, handing each line `wsl.exe` prints to `on_line` (UTF-16 as it comes: the caller strips the NULs).
    pub fn install_distro_streaming(&self, name: &SandboxName, dir: &Path, on_line: &mut dyn FnMut(&str)) -> Result<(), WslError> {
        let dir = dir.to_string_lossy();
        let call = Call::new(&["--install", DISTRO_IMAGE, "--name", name.as_str(), "--location", &dir, "--no-launch"]);
        self.run_call_streaming(call.timeout(DOWNLOAD), on_line)?.ok().map(|_| ())
    }

    pub fn terminate(&self, name: &SandboxName) -> Result<(), WslError> {
        self.run_call(Call::new(&["--terminate", name.as_str()]))?.ok().map(|_| ())
    }

    pub fn unregister(&self, name: &SandboxName) -> Result<(), WslError> {
        self.run_call(Call::new(&["--unregister", name.as_str()]).timeout(LONG))?.ok().map(|_| ())
    }

    pub fn export(&self, name: &SandboxName, tar: &Path) -> Result<(), WslError> {
        let tar = tar.to_string_lossy();
        self.run_call(Call::new(&["--export", name.as_str(), &tar]).timeout(LONG))?.ok().map(|_| ())
    }

    pub fn import(&self, name: &SandboxName, dir: &Path, tar: &Path) -> Result<(), WslError> {
        let (dir, tar) = (dir.to_string_lossy(), tar.to_string_lossy());
        self.run_call(Call::new(&["--import", name.as_str(), &dir, &tar, "--version", "2"]).timeout(LONG))?.ok().map(|_| ())
    }

    fn guest_call(name: &SandboxName, user: GuestUser, argv: &[&str]) -> Call {
        let mut args = vec!["-d", name.as_str(), "-u", user.as_str(), "--exec"];
        if user != GuestUser::Root {
            args.extend_from_slice(PM_ENV);
        }
        args.extend_from_slice(argv);
        Call::new(&args)
    }

    /// Runs a program inside the distro (starting the distro if it is stopped). `argv[0]` is an absolute path.
    pub fn exec(
        &self,
        name: &SandboxName,
        user: GuestUser,
        argv: &[&str],
        stdin: Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<Output, WslError> {
        let mut call = Self::guest_call(name, user, argv).timeout(timeout);
        call.stdin = stdin;
        self.run_call(call)
    }

    /// Like `exec`, handing each finished stdout line to `on_line` while the program runs.
    pub fn exec_streaming(
        &self,
        name: &SandboxName,
        user: GuestUser,
        argv: &[&str],
        stdin: Option<Vec<u8>>,
        timeout: Duration,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<Output, WslError> {
        let mut call = Self::guest_call(name, user, argv).timeout(timeout);
        call.stdin = stdin;
        self.run_call_streaming(call, on_line)
    }

    /// Like `exec`, but the stdin is the file `src`, streamed (its bytes are never all in memory). `on_sent` gets the bytes sent so far.
    pub fn exec_file(
        &self,
        name: &SandboxName,
        user: GuestUser,
        argv: &[&str],
        src: &Path,
        timeout: Duration,
        on_sent: &mut dyn FnMut(u64),
    ) -> Result<Output, WslError> {
        let call = Self::guest_call(name, user, argv).timeout(timeout).cancel(self.cancel.clone());
        run_with_file(self.runner(), call, src, on_sent)
    }

    /// Starts a process inside the distro that never ends by itself (it keeps the distro up).
    pub fn spawn_holder(&self, name: &SandboxName) -> Result<Box<dyn Holder>, WslError> {
        spawn_holder(self.runner(), Self::guest_call(name, GuestUser::Root, &["/bin/sleep", "infinity"]))
    }

    /// Starts `argv` inside the distro as root and keeps the pipe to it (the host's only way into the secret hub).
    pub fn spawn_piped_root(&self, name: &SandboxName, argv: &[&str], limits: PipeLimits) -> Result<Box<dyn Pipe>, WslError> {
        spawn_piped(self.runner(), Self::guest_call(name, GuestUser::Root, argv), limits)
    }

    /// The feature install, elevated. Only the button press makes a `Consent`.
    pub fn enable_windows_feature(&self, _consent: Consent) -> Result<FeatureResult, WslError> {
        let mut call = Call::new(&["--install", "--no-distribution"]).timeout(LONG);
        call.consented = true;
        let out = self.run_call(call)?;
        match out.code {
            // Exit 0 does not mean it works: on a clean PC the feature is only usable after a restart. If WSL still
            // cannot run, that is a restart, not a success.
            Some(0) => Ok(FeatureResult { restart_needed: self.feature_state() != FeatureState::Ready }),
            Some(EXIT_RESTART_NEEDED) => Ok(FeatureResult { restart_needed: true }),
            code => Err(WslError::Failed { code, detail: short_detail(&out) }),
        }
    }
}

// ---- the real runner -----------------------------------------------------------------------------

/// `%SystemRoot%\System32\wsl.exe` when it exists.
pub fn wsl_exe() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    exe_under(&root)
}

pub fn exe_under(system_root: &Path) -> Option<PathBuf> {
    let exe = system_root.join("System32").join("wsl.exe");
    exe.is_file().then_some(exe)
}

pub struct LiveRunner {
    exe: PathBuf,
}

impl LiveRunner {
    pub fn new(exe: PathBuf) -> Self {
        Self { exe }
    }

    fn command(&self, call: &Prepared) -> Result<std::process::Command, WslError> {
        if !call.elevated() {
            let mut command = crate::proc_util::hidden_command(&self.exe);
            command.args(&call.args);
            return Ok(command);
        }
        // Elevated: the one fixed script that asks Windows for the admin prompt. The only data in it is
        // the path of wsl.exe; no text of the person or of an agent reaches it.
        let exe = self.exe.to_string_lossy().to_string();
        if exe.contains(['\'', '"', '`', '$']) {
            return Err(WslError::Refused("the wsl.exe path has a character that cannot be quoted"));
        }
        let script = format!(
            "$p = Start-Process -FilePath '{exe}' -ArgumentList '--install','--no-distribution' -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
        );
        let mut command = crate::proc_util::hidden_command("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        Ok(command)
    }
}

/// Reads a pipe to its end, keeping at most `cap` bytes (the rest is read and dropped).
fn drain_capped(mut pipe: impl Read, cap: usize) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        let room = cap.saturating_sub(kept.len());
        kept.extend_from_slice(&buf[..n.min(room)]);
    }
    kept
}

/// Kills a call's process tree and the process itself, then waits for it.
fn kill_child(child: &mut std::process::Child) {
    crate::pty::proc_tree::kill_process_tree(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

enum Chunk {
    Data(Vec<u8>),
    End,
}

impl Runner for LiveRunner {
    fn virtualization_off(&self) -> bool {
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PF_VIRT_FIRMWARE_ENABLED};
            // A running hypervisor hides the firmware flag, and itself shows that virtualization is on.
            // SAFETY: both only read facts about the processor.
            #[allow(unused_unsafe)]
            let hypervisor = unsafe { std::arch::x86_64::__cpuid(1) }.ecx & (1 << 31) != 0;
            !hypervisor && !unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED) }.as_bool()
        }
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        false
    }

    fn run(&self, call: &Prepared, on_line: &mut dyn FnMut(&str)) -> Result<Output, WslError> {
        let mut command = self.command(call)?;
        command
            .stdin(if call.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| WslError::Start(e.to_string()))?;
        if let (Some(bytes), Some(mut stdin)) = (call.stdin.clone(), child.stdin.take()) {
            // A thread, so a big archive cannot fill the pipe while nobody reads the output.
            std::thread::spawn(move || {
                let _ = stdin.write_all(&bytes);
            });
        }
        let (tx, rx) = mpsc::channel::<Chunk>();
        if let Some(mut stdout) = child.stdout.take() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.send(Chunk::Data(buf[..n].to_vec())).is_err() {
                                break;
                            }
                        }
                    }
                }
                let _ = tx.send(Chunk::End);
            });
        }
        drop(tx);
        let (err_tx, err_rx) = mpsc::channel::<Vec<u8>>();
        if let Some(mut stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                let cap = OUTPUT_CAP / 8;
                let mut kept = Vec::new();
                let mut buf = [0u8; 4096];
                while let Ok(n) = stderr.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let room = cap.saturating_sub(kept.len());
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
                let _ = err_tx.send(kept);
            });
        }
        let deadline = Instant::now() + call.timeout;
        let cancelled = || call.cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst));
        let mut stdout_bytes: Vec<u8> = Vec::new();
        let mut pending: Vec<u8> = Vec::new();
        loop {
            let wait = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(200));
            match rx.recv_timeout(wait) {
                Ok(Chunk::Data(data)) => {
                    let room = OUTPUT_CAP.saturating_sub(stdout_bytes.len());
                    stdout_bytes.extend_from_slice(&data[..data.len().min(room)]);
                    pending.extend_from_slice(&data);
                    while let Some(at) = pending.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = pending.drain(..=at).collect();
                        on_line(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']));
                    }
                    if pending.len() > 64 * 1024 {
                        pending.clear();
                    }
                }
                Ok(Chunk::End) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if cancelled() {
                        crate::pty::proc_tree::kill_process_tree(child.id());
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(WslError::Cancelled);
                    }
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(WslError::Timeout);
                    }
                }
            }
        }
        if !pending.is_empty() {
            on_line(String::from_utf8_lossy(&pending).trim_end_matches(['\r', '\n']));
        }
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if cancelled() => {
                    crate::pty::proc_tree::kill_process_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(WslError::Cancelled);
                }
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(WslError::Timeout);
                }
                Err(e) => return Err(WslError::Start(e.to_string())),
            }
        };
        let stderr = err_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
        Ok(Output { code: status.code(), stdout: stdout_bytes, stderr })
    }

    fn run_file(&self, call: &Prepared, src: &Path, on_sent: &mut dyn FnMut(u64)) -> Result<Output, WslError> {
        let mut command = self.command(call)?;
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut file = std::fs::File::open(src).map_err(|e| WslError::Start(e.to_string()))?;
        let mut child = command.spawn().map_err(|e| WslError::Start(e.to_string()))?;
        // The output is read on threads, so a full pipe can never stall the copy.
        let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                let _ = out_tx.send(drain_capped(stdout, OUTPUT_CAP));
            });
        }
        let (err_tx, err_rx) = mpsc::channel::<Vec<u8>>();
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                let _ = err_tx.send(drain_capped(stderr, OUTPUT_CAP / 8));
            });
        }
        let deadline = Instant::now() + call.timeout;
        let cancelled = || call.cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst));
        if let Some(mut stdin) = child.stdin.take() {
            let mut buf = vec![0u8; 256 * 1024];
            let mut sent = 0u64;
            loop {
                if cancelled() {
                    kill_child(&mut child);
                    return Err(WslError::Cancelled);
                }
                if Instant::now() >= deadline {
                    kill_child(&mut child);
                    return Err(WslError::Timeout);
                }
                let n = match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        kill_child(&mut child);
                        return Err(WslError::Start(e.to_string()));
                    }
                };
                // The program stopped taking input: its exit code says why, and the size check catches a short copy.
                if stdin.write_all(&buf[..n]).is_err() {
                    break;
                }
                sent += n as u64;
                on_sent(sent);
            }
            // The stdin is dropped here: the program sees the end of the file.
        }
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if cancelled() => {
                    kill_child(&mut child);
                    return Err(WslError::Cancelled);
                }
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                Ok(None) => {
                    kill_child(&mut child);
                    return Err(WslError::Timeout);
                }
                Err(e) => return Err(WslError::Start(e.to_string())),
            }
        };
        let stdout = out_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
        let stderr = err_rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
        Ok(Output { code: status.code(), stdout, stderr })
    }

    fn spawn_piped(&self, call: &Prepared, limits: PipeLimits) -> Result<Box<dyn Pipe>, WslError> {
        let mut command = self.command(call)?;
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().map_err(|e| WslError::Start(e.to_string()))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or_else(|| WslError::Start("no stdout".to_string()))?;
        let rx = line_reader(stdout, limits);
        Ok(Box::new(LivePipe { child: Some(child), stdin, rx }))
    }

    fn spawn(&self, call: &Prepared) -> Result<Box<dyn Holder>, WslError> {
        let mut command = self.command(call)?;
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let child = command.spawn().map_err(|e| WslError::Start(e.to_string()))?;
        Ok(Box::new(LiveHolder { child: Some(child) }))
    }
}

/// How much a program in the computer may make the host hold: the longest line, and how many lines wait. A root program there cannot
/// grow the host's memory past these; a longer line ends the pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipeLimits {
    pub line_max: usize,
    pub queue: usize,
}

impl PipeLimits {
    /// The key relay: pieces of 64 KB of body (about 88 KB in base64).
    pub const RELAY: PipeLimits = PipeLimits { line_max: 256 * 1024, queue: 256 };
    /// The web lend's relay: one CDP message of at most 1 MB per line (about 2 MB once JSON-escaped).
    pub const CDP: PipeLimits = PipeLimits { line_max: 3 * 1024 * 1024, queue: 64 };
    /// The secret hub: one answer (a screen or a file) is on one line, up to about 4 MB, and the host asks one thing at a time.
    pub const HUB: PipeLimits = PipeLimits { line_max: 8 * 1024 * 1024, queue: 8 };
}

/// Reads `stdout` line by line on its own thread. A line longer than `line_max` (or a broken stream) ends it, and the receiver then
/// reports the pipe closed.
pub(super) fn line_reader(stdout: impl std::io::Read + Send + 'static, limits: PipeLimits) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::sync_channel::<String>(limits.queue);
    std::thread::spawn(move || {
        use std::io::{BufRead, Read};
        let mut reader = std::io::BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match (&mut reader).take(limits.line_max as u64 + 1).read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if line.len() > limits.line_max => break,
                Ok(_) => {
                    if tx.send(line.trim_end_matches(['\r', '\n']).to_string()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}

struct LivePipe {
    child: Option<std::process::Child>,
    stdin: Option<std::process::ChildStdin>,
    rx: mpsc::Receiver<String>,
}

impl Pipe for LivePipe {
    fn send(&mut self, line: &str) -> Result<(), WslError> {
        let stdin = self.stdin.as_mut().ok_or_else(|| WslError::Start("the pipe is closed".to_string()))?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|_| WslError::Start("the pipe is closed".to_string()))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WslError> {
        match self.rx.recv_timeout(timeout) {
            Ok(line) => Ok(Some(line)),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(WslError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
        }
    }

    fn alive(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn stop(&mut self) {
        // Closing stdin tells the hub to stop its servers; the kill is the backstop (wsl.exe going away ends it too).
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(3) {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LivePipe {
    fn drop(&mut self) {
        self.stop();
    }
}

struct LiveHolder {
    child: Option<std::process::Child>,
}

impl Holder for LiveHolder {
    fn alive(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LiveHolder {
    fn drop(&mut self) {
        self.stop();
    }
}

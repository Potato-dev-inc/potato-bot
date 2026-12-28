//! Test doubles for the sandbox: `FakeGuest` is a `wsl::Runner` that behaves like a small WSL with one
//! distro, so install, start and stop run end to end with no `wsl.exe` and no Linux.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

use super::wsl::{GuestUser, Holder, Output, Prepared, Runner, Verb, Wsl, WslError, PM_ENV};

pub struct State {
    pub wsl_ok: bool,
    pub installed: Vec<String>,
    pub running: Vec<String>,
    pub boot_done: bool,
    pub boot_hangs: bool,
    pub boot_failed: bool,
    /// What the boot hook wrote after `reason=` in `boot.failed`.
    pub boot_reason: String,
    /// `None` = the probe has not run; `Some(true)` passed; `Some(false)` failed.
    pub egress: Option<bool>,
    /// What the boot hook finds when it runs the probe at the distro's start (the app never runs it).
    pub egress_probe_passes: bool,
    pub desktop_up: bool,
    pub control_up: bool,
    pub desktop_starts: bool,
    /// The three secret files were written into /run/pm-sbx (they go away with the distro's stop).
    pub secrets_pushed: bool,
    /// The marker the install wrote (what `Finish` sent).
    pub marker: Option<String>,
    /// The last `/etc/pm-sbx/desktop.conf` the app wrote (the switch command's script).
    pub desktop_conf: String,
    /// What the look at a sandbox without a record finds.
    pub legacy_finished: bool,
    pub apply_lines: Vec<String>,
    pub apply_code: i32,
    pub install_code: i32,
    /// `wsl --install` registers the distro. False: it only turned on Windows' Linux feature (a restart is needed).
    pub install_registers: bool,
    /// The distro list fails, as when WSL 2 cannot start (a restart is pending, or virtualization is off).
    pub list_fails: bool,
    /// Virtualization is off in the BIOS.
    pub virtualization_off: bool,
    /// What the last `pm-sbx-limits apply` set, and how many times `reclaim` ran.
    pub limits_applied: Option<(u32, u32)>,
    pub reclaims: u32,
    /// With `list_fails`: what the failing list prints (UTF-16 on stdout), as `wsl.exe` does.
    pub list_failure_text: Option<String>,
    /// The next N readiness reads fail with a transient wsl error.
    pub readiness_errors: u32,
    /// `wsl --install` never ends by itself; it ends when the call's cancel flag is set.
    pub hang_install: bool,
    /// The recipe run never ends by itself; it ends when the call's cancel flag is set.
    pub hang_apply: bool,
    /// The desktop start script never ends by itself; it ends when the call's cancel flag is set.
    pub hang_desktop: bool,
    /// How many times the agent clean-up ran, and its exit code (0: no process of the agent's user is left).
    pub agent_kills: u32,
    pub quiet_calls: Vec<String>,
    /// What the quiet script prints (empty: success).
    pub quiet_reply: String,
    pub agent_kill_code: i32,
    /// A Panacea made from an image of the sway days: the guest has no /usr/bin/labwc.
    pub no_labwc: bool,
    /// The guest has no Google Chrome (the sign-in card cannot fill there).
    pub no_chrome: bool,
    pub calls: Vec<Prepared>,
    pub holders: Vec<Arc<AtomicBool>>,
    pub elevated_seen: usize,
}

pub struct FakeGuest {
    pub st: Mutex<State>,
}

pub struct FakeHolder {
    alive: Arc<AtomicBool>,
}

impl Holder for FakeHolder {
    fn alive(&mut self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    fn stop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

fn utf16(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn ok(stdout: Vec<u8>) -> Result<Output, WslError> {
    Ok(Output { code: Some(0), stdout, stderr: Vec::new() })
}

fn code(c: i32) -> Result<Output, WslError> {
    Ok(Output { code: Some(c), stdout: Vec::new(), stderr: Vec::new() })
}

impl FakeGuest {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            st: Mutex::new(State {
                wsl_ok: true,
                installed: Vec::new(),
                running: Vec::new(),
                boot_done: false,
                boot_hangs: false,
                boot_failed: false,
                boot_reason: String::new(),
                egress: None,
                egress_probe_passes: true,
                desktop_up: false,
                control_up: false,
                desktop_starts: true,
                secrets_pushed: false,
                marker: None,
                desktop_conf: String::new(),
                legacy_finished: true,
                apply_lines: vec![
                    "PROGRESS 1/4 Installing packages".to_string(),
                    "PROGRESS 2/4 Installing Chrome".to_string(),
                    "PROGRESS 4/4 Done".to_string(),
                    "RESULT {}".to_string(),
                ],
                apply_code: 0,
                install_code: 0,
                install_registers: true,
                list_fails: false,
                virtualization_off: false,
                limits_applied: None,
                reclaims: 0,
                list_failure_text: None,
                readiness_errors: 0,
                hang_install: false,
                hang_apply: false,
                hang_desktop: false,
                agent_kills: 0,
                quiet_calls: Vec::new(),
                quiet_reply: String::new(),
                agent_kill_code: 0,
                no_labwc: false,
                no_chrome: false,
                calls: Vec::new(),
                holders: Vec::new(),
                elevated_seen: 0,
            }),
        })
    }

    pub fn with_installed(name: &str) -> Arc<Self> {
        let guest = Self::new();
        guest.st.lock().installed.push(name.to_string());
        guest
    }

    pub fn wsl(self: &Arc<Self>) -> Wsl {
        Wsl::new(self.clone())
    }

    pub fn calls(&self) -> Vec<Prepared> {
        self.st.lock().calls.clone()
    }

    /// Each call's arguments on one line.
    pub fn joined(&self) -> Vec<String> {
        self.calls().iter().map(|c| c.args.join(" ")).collect()
    }

    pub fn holder_alive(&self) -> bool {
        self.st.lock().holders.iter().any(|h| h.load(Ordering::SeqCst))
    }

    fn readiness_text(st: &State) -> String {
        let egress = match st.egress {
            Some(true) => "egress_state=passed\negress_reason=\n".to_string(),
            Some(false) => "egress_state=failed\negress_reason=gateway reachable\n".to_string(),
            None => "egress_state=\negress_reason=\n".to_string(),
        };
        format!(
            "boot_done={}\nboot_failed={}\nboot_reason={}\n{egress}desktop_up={}\ncontrol_up={}\n",
            u8::from(st.boot_done),
            u8::from(st.boot_failed),
            st.boot_reason,
            u8::from(st.desktop_up),
            u8::from(st.control_up)
        )
    }

    fn table(st: &State) -> String {
        let mut text = String::from("  NAME            STATE           VERSION\n");
        text.push_str("* Ubuntu          Stopped         2\n");
        for name in &st.installed {
            let state = if st.running.contains(name) { "Running" } else { "Stopped" };
            text.push_str(&format!("  {name:<15} {state:<15} 2\n"));
        }
        text
    }

    fn guest(&self, st: &mut State, call: &Prepared, on_line: &mut dyn FnMut(&str)) -> Result<Output, WslError> {
        let at = call.args.iter().position(|a| a == "--exec").unwrap_or(0);
        let mut argv: Vec<&str> = call.args[at + 1..].iter().map(String::as_str).collect();
        // The gate guarantees a call as pm starts with the sandbox display and without the WSLg variables; the guest
        // program then sees exactly its own argv.
        if matches!(&call.verb, Verb::Guest { user: GuestUser::Pm | GuestUser::Lend, .. }) {
            assert!(argv.starts_with(PM_ENV), "a call as pm reached the guest without the environment: {argv:?}");
            argv.drain(..PM_ENV.len());
        }
        let joined = argv.join(" ");
        match argv.as_slice() {
            // the guest-files stamp is missing (an older build made this sandbox): the files are copied in, then updated
            ["/bin/cat", "/etc/pm-sbx/guest-version"] => ok(Vec::new()),
            ["/bin/mkdir", ..] | ["/bin/tar", ..] => ok(Vec::new()),
            ["/usr/bin/test", "-x", "/usr/bin/labwc"] => code(i32::from(st.no_labwc)),
            ["/usr/bin/test", "-x", "/opt/google/chrome/chrome", "-a", "-r", _] => code(i32::from(st.no_chrome)),
            // an agent's saved space is deleted by name
            ["/bin/rm", "-f", "--", _] => code(0),
            // a terminal command
            ["/usr/bin/setsid", ..] => code(0),
            // the clean-up that kills every process of the agent's user (its script comes on stdin)
            ["/bin/sh", "-s"] if call.stdin.as_ref().is_some_and(|b| String::from_utf8_lossy(b).contains("AGENT_LEFTOVER")) => {
                st.agent_kills += 1;
                code(st.agent_kill_code)
            }
            ["/bin/sh", "-s"] if st.readiness_errors > 0 => {
                st.readiness_errors -= 1;
                Err(WslError::Timeout)
            }
            ["/bin/sh", "-s"] => ok(Self::readiness_text(st).into_bytes()),
            // the app's secrets: three files from stdin, owned by pm, mode 0400
            ["/bin/sh", "-c", script] if script.contains("vnc-view.pass") && script.contains("control.token") => {
                st.secrets_pushed = true;
                ok(Vec::new())
            }
            // the one script that starts the desktop, the VNC servers AND the control service (it refuses without the pushed files)
            ["/usr/local/bin/pm-sbx-start-desktop", "start"] => {
                if st.desktop_starts && st.secrets_pushed {
                    st.desktop_up = true;
                    st.control_up = true;
                    code(0)
                } else {
                    code(if st.desktop_starts { 3 } else { 1 })
                }
            }
            ["/usr/local/bin/pm-sbx-start-desktop", "stop"] => {
                st.desktop_up = false;
                st.control_up = false;
                ok(b"DESKTOP_STOPPED".to_vec())
            }
            ["/bin/mkdir", ..] | ["/bin/tar", ..] => code(0),
            // the install-time wsl.conf, unless the real one is already there
            ["/bin/sh", "-c", script] if script.contains("wsl-install.conf") => code(0),
            // the completion marker of the install (text from stdin) and the look a status takes at an older sandbox
            ["/bin/sh", "-c", script] if script.contains("/etc/pm-sbx/installed") && script.contains("cat >") => {
                st.marker = call.stdin.as_ref().map(|b| String::from_utf8_lossy(b).to_string());
                code(0)
            }
            ["/bin/sh", "-c", script] if script.starts_with("test -f /etc/pm-sbx/installed") => code(if st.legacy_finished { 0 } else { 1 }),
            // switching the session: the app writes /etc/pm-sbx/desktop.conf from a fixed script
            ["/bin/sh", "-c", script] if script.contains("> /etc/pm-sbx/desktop.conf") => {
                st.desktop_conf = script.to_string();
                ok(Vec::new())
            }
            // reading the desktop the set up ended in (the OS row, an older record, after a reset)
            ["/bin/sh", "-c", script] if script.contains("word=") => {
                let word = st
                    .marker
                    .as_deref()
                    .and_then(|m| m.lines().find_map(|l| l.strip_prefix("desktop=")))
                    .unwrap_or("ubuntu");
                let session = match word {
                    "mint" => "cinnamon",
                    "light" => "fluxbox",
                    _ => "xfce4",
                };
                ok(format!("word={word}\nsession={session}\n").into_bytes())
            }
            ["/bin/sh", "-c", script] if script.contains("sed -n 's/^desktop=//p'") => {
                let word = st
                    .marker
                    .as_deref()
                    .and_then(|m| m.lines().find_map(|l| l.strip_prefix("desktop=")))
                    .unwrap_or("ubuntu");
                ok(format!("{word}\n").into_bytes())
            }
            ["/usr/bin/python3", "-I", script, ..] if script.ends_with("apply-recipe.py") => {
                for line in st.apply_lines.clone() {
                    on_line(&line);
                }
                code(st.apply_code)
            }
            ["/usr/bin/python3", "-I", script, rest @ ..] if script.ends_with("pm-sbx-limits") => {
                // The guest script: `apply <cpu> <mb>` remembers the pair, `status` and `reclaim` answer.
                match rest {
                    ["apply", cpu, mb] => st.limits_applied = Some((cpu.parse().unwrap(), mb.parse().unwrap())),
                    ["reclaim"] => st.reclaims += 1,
                    _ => {}
                }
                let (cpu, mb) = st.limits_applied.unwrap_or((100, 0));
                ok(format!("{{\"ok\": true, \"ready\": true, \"cpus\": 8, \"cpu_percent\": {cpu}, \"memory_mb\": {mb}, \"memory_used_mb\": 300, \"cpu_usage_usec\": 1000, \"now_ns\": 1000000}}").into_bytes())
            }
            // the quiet script (on stdin): `snapshot` at the start, `fill` before a fill
            ["/usr/bin/python3", "-I", "-", what] => {
                st.quiet_calls.push((*what).to_string());
                ok(if st.quiet_reply.is_empty() { b"{\"ok\": true}".to_vec() } else { st.quiet_reply.clone().into_bytes() })
            }
            ["/usr/bin/python3", "-I", script, ..] if script.ends_with("pm-sbx-page-browser") => ok(b"{\"ok\":true}".to_vec()),
            ["/usr/bin/python3", "-I", "-c", code, _port] if code.contains("connect_ex") => ok(b"shut\n".to_vec()),
            ["PM_SBX_LEND=1", _, "/usr/bin/python3", "-I", script, ..] if script.ends_with("pm-sbx-page-browser") => ok(b"{\"ok\":true}".to_vec()),
            _ => panic!("the fake guest was asked for something it does not know: {joined}"),
        }
    }
}

impl Runner for FakeGuest {
    fn virtualization_off(&self) -> bool {
        self.st.lock().virtualization_off
    }

    /// A file copy: the bytes are read and counted, and the reply is the path the file lands at (`dir/name`, the last three argv).
    fn run_file(&self, call: &Prepared, src: &std::path::Path, on_sent: &mut dyn FnMut(u64)) -> Result<Output, WslError> {
        self.st.lock().calls.push(call.clone());
        let bytes = std::fs::read(src).map_err(|e| WslError::Start(e.to_string()))?;
        let mut sent = 0u64;
        for chunk in bytes.chunks(64 * 1024) {
            sent += chunk.len() as u64;
            on_sent(sent);
        }
        let tail = &call.args[call.args.len() - 3..];
        Ok(Output { code: Some(0), stdout: format!("{}/{}\n", tail[0], tail[1]).into_bytes(), stderr: Vec::new() })
    }

    fn run(&self, call: &Prepared, on_line: &mut dyn FnMut(&str)) -> Result<Output, WslError> {
        let cancelled = || call.cancel.as_ref().is_some_and(|c| c.load(Ordering::SeqCst));
        let hang = {
            let mut st = self.st.lock();
            st.calls.push(call.clone());
            let joined = call.args.join(" ");
            (st.hang_install && matches!(call.verb, Verb::Install(_)))
                || (st.hang_apply && joined.contains("apply-recipe.py"))
                || (st.hang_desktop && joined.contains("pm-sbx-start-desktop start"))
        };
        // Like the real runner: a cancel ends the call (the lock is not held while it waits).
        if cancelled() {
            return Err(WslError::Cancelled);
        }
        while hang {
            if cancelled() {
                return Err(WslError::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut st = self.st.lock();
        if call.elevated() {
            st.elevated_seen += 1;
        }
        if !st.wsl_ok && !matches!(call.verb, Verb::EnableFeature) {
            return code(1);
        }
        match &call.verb {
            Verb::Status => code(0),
            Verb::List if st.list_fails => match &st.list_failure_text {
                Some(text) => Ok(Output { code: Some(-1), stdout: utf16(text), stderr: Vec::new() }),
                None => code(1),
            },
            Verb::List if call.args.iter().any(|a| a == "--running") => {
                let names = st.running.join("\r\n");
                ok(utf16(&names))
            }
            Verb::List => ok(utf16(&Self::table(&st))),
            Verb::EnableFeature => code(3010),
            Verb::Install(name) => {
                if st.install_code != 0 {
                    return code(st.install_code);
                }
                if st.install_registers {
                    st.installed.push(name.to_string());
                }
                code(0)
            }
            Verb::Terminate(name) => {
                st.running.retain(|n| n != name.as_str());
                st.boot_done = false;
                st.desktop_up = false;
                st.control_up = false;
                st.egress = None;
                st.secrets_pushed = false;
                code(0)
            }
            Verb::Unregister(name) => {
                st.installed.retain(|n| n != name.as_str());
                st.running.retain(|n| n != name.as_str());
                code(0)
            }
            Verb::Export(_) => code(0),
            Verb::Import(name) => {
                st.installed.push(name.to_string());
                code(0)
            }
            Verb::Guest { name, .. } => {
                if !st.installed.contains(&name.to_string()) {
                    return code(1);
                }
                if !st.running.contains(&name.to_string()) {
                    st.running.push(name.to_string());
                }
                self.guest(&mut st, call, on_line)
            }
        }
    }

    fn spawn(&self, call: &Prepared) -> Result<Box<dyn Holder>, WslError> {
        let mut st = self.st.lock();
        st.calls.push(call.clone());
        let Verb::Guest { name, .. } = &call.verb else { return Err(WslError::Refused("not a guest call")) };
        if !st.installed.contains(&name.to_string()) {
            return Err(WslError::Failed { code: Some(1), detail: "no such distro".to_string() });
        }
        st.running.push(name.to_string());
        // The distro's start runs the boot hook in the guest: walls, then the probe, then one verdict.
        if !st.boot_hangs {
            st.egress = Some(st.egress_probe_passes);
        }
        if !st.egress_probe_passes && !st.boot_hangs {
            st.boot_failed = true;
            st.boot_reason = "pm-sbx-egress-probe.sh failed (exit 1)".to_string();
        }
        if !st.boot_hangs && !st.boot_failed {
            st.boot_done = true;
        }
        let flag = Arc::new(AtomicBool::new(true));
        st.holders.push(flag.clone());
        Ok(Box::new(FakeHolder { alive: flag }))
    }
}

/// A scratch folder under the system temp folder, taken away (file by file) when it goes out of scope.
pub struct Scratch(pub std::path::PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        use std::sync::atomic::AtomicU32;
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("pm-sbx-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn clear(dir: &std::path::Path) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    Self::clear(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        let _ = std::fs::remove_dir(dir);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        Self::clear(&self.0);
    }
}

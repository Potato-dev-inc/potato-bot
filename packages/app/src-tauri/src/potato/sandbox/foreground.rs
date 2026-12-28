//! The terminal commands running right now, so that Stop ends them in the computer too: killing `wsl.exe` does not. Each runs
//! as a session of its own under a guest-side time limit (so one left by a force-closed app ends by itself; the next start
//! also stops the computer), with a tag as its last argument. Stop kills that session. A program the command left running
//! after it ended, and the background tasks, are not touched.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

thread_local! {
    static OWNER: RefCell<String> = const { RefCell::new(String::new()) };
}

#[cfg(test)]
pub(crate) fn owner() -> String {
    OWNER.with(|o| o.borrow().clone())
}

/// Runs `work` with the commands it starts counted as `owner`'s (a bot's id).
pub fn for_owner<T>(owner: &str, work: impl FnOnce() -> T) -> T {
    let before = OWNER.with(|o| o.replace(owner.to_string()));
    let out = work();
    OWNER.with(|o| *o.borrow_mut() = before);
    out
}

struct Run {
    owner: String,
    stopped: bool,
}

/// The commands in flight, by tag.
#[derive(Clone, Default)]
pub struct Running(Arc<Mutex<HashMap<String, Run>>>);

/// One command in flight; it leaves the list when dropped.
pub struct Ticket {
    pub tag: String,
    list: Running,
}

impl Ticket {
    /// Stop was pressed: do not start it (or it has been killed).
    pub fn stopped(&self) -> bool {
        self.list.0.lock().get(&self.tag).is_some_and(|r| r.stopped)
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.list.0.lock().remove(&self.tag);
    }
}

impl Running {
    pub fn add(&self) -> Ticket {
        let tag = format!("pm-sbx-fg-{}", uuid::Uuid::new_v4().simple());
        let owner = OWNER.with(|o| o.borrow().clone());
        self.0.lock().insert(tag.clone(), Run { owner, stopped: false });
        Ticket { tag, list: self.clone() }
    }

    /// Marks `owner`'s commands as stopped and returns their tags.
    pub fn stop(&self, owner: &str) -> Vec<String> {
        let mut list = self.0.lock();
        list.iter_mut()
            .filter(|(_, r)| r.owner == owner)
            .map(|(tag, r)| {
                r.stopped = true;
                tag.clone()
            })
            .collect()
    }

    pub fn has(&self, tag: &str) -> bool {
        self.0.lock().contains_key(tag)
    }
}

/// The guest words that run `line` in a session of its own, ended by the guest after `seconds`.
pub fn argv<'a>(seconds: &'a str, line: &'a str, tag: &'a str) -> [&'a str; 11] {
    ["/usr/bin/setsid", "--wait", "/usr/bin/timeout", "-s", "KILL", seconds, "/bin/sh", "-lc", line, "sh", tag]
}

/// The script (for `sh -s`, dash) that kills every process of the session whose leader carries `tag`.
pub fn kill_script(tag: &str) -> String {
    format!(
        r#"for d in /proc/[0-9]*; do
  grep -qaF -- '{tag}' "$d/cmdline" 2>/dev/null || continue
  p=${{d#/proc/}}
  IFS= read -r s 2>/dev/null < "$d/stat" || continue
  set -- ${{s##*\) }}
  [ "$4" = "$p" ] || continue
  for e in /proc/[0-9]*; do
    IFS= read -r t 2>/dev/null < "$e/stat" || continue
    set -- ${{t##*\) }}
    [ "$4" = "$p" ] && kill -KILL "${{e#/proc/}}" 2>/dev/null
  done
done
exit 0
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_marks_only_that_owners_commands_and_a_finished_one_is_gone() {
        let list = Running::default();
        let a = for_owner("nim", || list.add());
        let b = for_owner("nimbus", || list.add());
        assert_eq!(list.stop("nim"), vec![a.tag.clone()]);
        assert!(a.stopped() && !b.stopped());
        let gone = a.tag.clone();
        drop(a);
        assert!(!list.has(&gone) && list.has(&b.tag) && list.stop("nim").is_empty());
    }
}

/// Run by hand, in an installed test computer:
/// `PM_SBX_END_LIVE=<name> cargo test --lib potato::sandbox::foreground::live -- --ignored --nocapture`
#[cfg(test)]
mod live {
    use std::time::Duration;

    use super::super::wsl::{GuestUser, SandboxName, Wsl, SHORT};
    use super::*;

    #[test]
    #[ignore = "needs an installed test computer: PM_SBX_END_LIVE=<its name>"]
    fn stop_and_the_time_limit_end_the_whole_command_and_leave_what_it_left_running() {
        let name = SandboxName::new(&std::env::var("PM_SBX_END_LIVE").expect("PM_SBX_END_LIVE")).unwrap();
        let wsl = Wsl::live().unwrap();
        let run = |line: &str, limit: &str, tag: &str| wsl.exec(&name, GuestUser::Pm, &argv(limit, line, tag), None, SHORT).unwrap();
        // keeps the computer up through the waits, or `/tmp` could be gone before it is read
        let mut holder = wsl.spawn_holder(&name).unwrap();
        let sh = |line: &str| wsl.exec(&name, GuestUser::Pm, &["/bin/sh", "-c", line], None, SHORT).unwrap().stdout_text();
        sh("rm -f /tmp/pm-end-*");

        // a program the finished command left behind lives on
        assert_eq!(run("(sleep 8; touch /tmp/pm-end-kept) >/dev/null 2>&1 &", "60", "pm-sbx-fg-kept").code, Some(0));
        std::thread::scope(|s| {
            // children in the shell's own group, and one that makes a group of its own (`timeout`)
            let stopped = s.spawn(|| run("(sleep 6; touch /tmp/pm-end-child) & timeout 30 sh -c 'sleep 6; touch /tmp/pm-end-grouped'; touch /tmp/pm-end-line", "60", "pm-sbx-fg-stop"));
            std::thread::sleep(Duration::from_secs(2));
            wsl.exec(&name, GuestUser::Pm, &["/bin/sh", "-s"], Some(kill_script("pm-sbx-fg-stop").into_bytes()), SHORT).unwrap();
            assert_ne!(stopped.join().unwrap().code, Some(0));
        });
        // the guest's own limit, as after a force-close
        assert_ne!(run("sleep 6; touch /tmp/pm-end-late", "2", "pm-sbx-fg-late").code, Some(0));
        std::thread::sleep(Duration::from_secs(8));
        assert_eq!(sh("cd /tmp && echo pm-end-*").trim(), "pm-end-kept");
        // line breaks, a tab, a heredoc, CRLF already folded, a trailing backslash, Chinese and 3000 characters
        let long = format!("printf %s '{}' | wc -c", "\u{4e2d}".repeat(2980));
        for (command, code, out) in [
            ("echo one\necho two\techo", 0, "one\ntwo echo\n"),
            ("cat <<'EOF'\n\"q\" 'q' \\\n\u{4e2d}\u{6587}\nEOF\nexit 7", 7, "\"q\" 'q' \\\n\u{4e2d}\u{6587}\n"),
            ("echo end \\", 0, "end \\\n"),
            (long.as_str(), 0, "8940\n"),
        ] {
            let ran = run(&super::super::guest_line(command, None), "60", "pm-sbx-fg-text");
            assert_eq!((ran.code, ran.stdout_text().as_str()), (Some(code), out), "{command:?}");
        }
        sh("rm -f /tmp/pm-end-*");
        holder.stop();
    }
}

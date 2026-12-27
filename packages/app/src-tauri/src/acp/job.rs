//! Keeps an adapter and everything it starts from outliving it.
//!
//! * **Windows**: the adapter is put in a Job Object with `KILL_ON_JOB_CLOSE`. When the app exits or
//!   crashes (the last handle to the job closes), Windows kills every process in the job. This is the
//!   Windows counterpart of Linux's "die with parent": the Node adapter, the agent CLI under it and that
//!   CLI's MCP servers (Codex starts about 25 processes) all go. Terminating the job is also how a
//!   session is stopped. The adapter is assigned a moment after it starts; the gap is far shorter than
//!   the adapter's own start-up, so it has started nothing yet. Jobs nest on Windows 8 and later.
//!   A program with access to this PC does not rely on that: [`spawn_held`] starts it suspended.
//! * **Elsewhere** (and on Windows when the job cannot be made): the adapter leads its own process group
//!   and a stop kills the tree below its pid through `pty::proc_tree`, by pid and never by image name.
//!   There is no "die with the app" there; a stale-adapter sweep at start (A3) covers a crashed app.

use std::process::{Child, Command};

/// How a running adapter is contained.
#[derive(Debug)]
pub struct Containment {
    pid: u32,
    #[cfg(windows)]
    job: Option<win::Job>,
}

/// Which mechanism holds the adapter (for diagnostics and tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mechanism {
    JobObject,
    ProcessTree,
}

/// Before the child starts: put it in its own process group where that is how it will be contained.
pub fn prepare(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = command;
    }
}

/// Starts `command` so that nothing it starts can be outside its container: on Windows it is created suspended, put in the job, and only
/// then let run. A job that cannot be made ends the child and is an error. Replaces the command's creation flags (no window is kept).
pub fn spawn_held(command: &mut Command) -> std::io::Result<(Child, Containment)> {
    prepare(command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::proc_util::CREATE_NO_WINDOW | windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
    }
    #[allow(unused_mut)] // only Windows ends it here
    let mut child = command.spawn()?;
    let job = Containment::attach(&child);
    #[cfg(windows)]
    let job = {
        let ready = require_job(job).and_then(|job| win::resume(child.id()).map(|()| job));
        match ready {
            Ok(job) => job,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
    };
    Ok((child, job))
}

#[cfg(windows)]
fn require_job(job: Containment) -> std::io::Result<Containment> {
    match job.mechanism() {
        Mechanism::JobObject => Ok(job),
        Mechanism::ProcessTree => Err(std::io::Error::other("it could not be held in a job object")),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_held_child_runs_in_its_job_and_no_job_is_an_error() {
        let mut command = crate::proc_util::hidden_command("cmd");
        command.args(["/c", "exit 7"]);
        let (mut child, job) = spawn_held(&mut command).unwrap();
        assert_eq!(job.mechanism(), Mechanism::JobObject);
        assert_eq!(child.wait().unwrap().code(), Some(7), "it was let run");
        assert!(require_job(Containment { pid: child.id(), job: None }).is_err());
    }
}

impl Containment {
    /// Contains `child`, which was just spawned.
    pub fn attach(child: &Child) -> Containment {
        let pid = child.id();
        #[cfg(windows)]
        {
            let job = match win::Job::new() {
                Ok(job) => match job.assign(child) {
                    Ok(()) => Some(job),
                    Err(e) => {
                        tracing::warn!(pid, error = %e, "acp: could not put the adapter in a job object; falling back to killing its tree");
                        None
                    }
                },
                Err(e) => {
                    tracing::warn!(pid, error = %e, "acp: could not create a job object; falling back to killing the tree");
                    None
                }
            };
            Containment { pid, job }
        }
        #[cfg(not(windows))]
        {
            Containment { pid }
        }
    }

    pub fn mechanism(&self) -> Mechanism {
        #[cfg(windows)]
        {
            if self.job.is_some() {
                return Mechanism::JobObject;
            }
        }
        Mechanism::ProcessTree
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Kills the adapter and everything below it. Idempotent.
    pub fn terminate(&self) {
        #[cfg(windows)]
        {
            if let Some(job) = &self.job {
                job.terminate();
                return;
            }
        }
        crate::pty::proc_tree::kill_process_tree(self.pid);
    }

    /// Processes still alive in the job (the adapter included); `None` when there is no job to ask.
    pub fn live_processes(&self) -> Option<u32> {
        #[cfg(windows)]
        {
            self.job.as_ref().and_then(|job| job.active_processes())
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

#[cfg(windows)]
mod win {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// Lets a child created suspended run: it has one thread, found by its process id.
    pub fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: the snapshot and thread handles are checked and closed once; the entry is zeroed and sized.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let mut entry: THREADENTRY32 = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut resumed = false;
            let mut more = Thread32First(snapshot, &mut entry);
            while more != 0 {
                if entry.th32OwnerProcessID == pid {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if thread != 0 {
                        resumed |= ResumeThread(thread) != u32::MAX;
                        CloseHandle(thread);
                    }
                }
                more = Thread32Next(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
            if resumed {
                Ok(())
            } else {
                Err(io::Error::other("it could not be let run"))
            }
        }
    }

    #[derive(Debug)]
    pub struct Job(HANDLE);

    // SAFETY: a job handle is a kernel object handle; the calls used on it are thread-safe.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new() -> io::Result<Job> {
            // SAFETY: plain Win32 calls with valid pointers; the handle is owned by the returned Job.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle == 0 {
                    return Err(io::Error::last_os_error());
                }
                let job = Job(handle);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }

        pub fn assign(&self, child: &Child) -> io::Result<()> {
            // SAFETY: both handles are valid for the duration of the call.
            let ok = unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) };
            if ok == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        pub fn terminate(&self) {
            // SAFETY: valid job handle. Failure means the job is already empty.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }

        pub fn active_processes(&self) -> Option<u32> {
            // SAFETY: the out structure is zeroed, correctly sized and lives across the call.
            unsafe {
                let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
                let ok = QueryInformationJobObject(
                    self.0,
                    JobObjectBasicAccountingInformation,
                    &mut info as *mut _ as *mut core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                );
                if ok == 0 {
                    None
                } else {
                    Some(info.ActiveProcesses)
                }
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // Closing the last handle kills whatever is still in the job (KILL_ON_JOB_CLOSE).
            // SAFETY: the handle is owned and closed once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

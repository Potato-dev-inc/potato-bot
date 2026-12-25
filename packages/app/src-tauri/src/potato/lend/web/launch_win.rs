//! The real Windows behind `launch::LaunchOs` and `launch::Probe`. Nothing here activates a window: processes start with
//! SW_SHOWNOACTIVATE, windows are closed with WM_CLOSE and moved with SWP_NOACTIVATE. Only the pids it is handed are ended.

use std::ffi::c_void;

use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, OpenProcess, TerminateProcess, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, STARTF_USESHOWWINDOW, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowRect, IsWindowVisible, PostMessageW, SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SW_SHOWNOACTIVATE,
    WM_CLOSE,
};

use super::launch::{LaunchOs, Plan, Probe};
use crate::potato::lend::win;
use crate::potato::lend::{Hwnd, Rect};

pub struct RealLaunch;

/// (pid, parent pid, exe name) of every process, one snapshot.
fn processes() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..len])));
            more = Process32Next(snap, &mut e);
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[allow(non_snake_case)]
unsafe fn Process32Next(snap: windows::Win32::Foundation::HANDLE, e: &mut PROCESSENTRY32W) -> bool {
    unsafe { Process32NextW(snap, e) }.is_ok()
}

/// Creation time of a process (FILETIME as a number), 0 when it cannot be read.
fn creation_stamp(pid: u32) -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let (mut created, mut a, mut b, mut c) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetProcessTimes(h, &mut created, &mut a, &mut b, &mut c).is_ok();
        let _ = CloseHandle(h);
        if ok { (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime) } else { 0 }
    }
}

/// The process and all its descendants. A child older than its parent is a stale link (the parent's number was reused): not included.
fn tree_of(pid: u32) -> Vec<u32> {
    let all = processes();
    let mut tree = vec![pid];
    let mut i = 0;
    while i < tree.len() {
        let parent = tree[i];
        let parent_stamp = creation_stamp(parent);
        for (p, pp, _) in &all {
            if *pp == parent && !tree.contains(p) && creation_stamp(*p) >= parent_stamp {
                tree.push(*p);
            }
        }
        i += 1;
    }
    tree
}

/// This app's own process and every ancestor of it.
fn own_chain() -> Vec<u32> {
    let all = processes();
    let mut chain = vec![std::process::id()];
    for _ in 0..32 {
        let last = *chain.last().unwrap();
        match all.iter().find(|(p, _, _)| *p == last) {
            Some((_, parent, _)) if *parent != 0 && !chain.contains(parent) => chain.push(*parent),
            _ => break,
        }
    }
    chain
}

impl Probe for RealLaunch {
    fn exe_path(&self, pid: u32) -> Option<String> {
        Some(win::process_info(pid).0).filter(|p| !p.is_empty())
    }
    fn cmdline(&self, pid: u32) -> Option<String> {
        // shortcut: asks PowerShell (once per lend) instead of reading the process's memory; upgrade if it is ever slow.
        let out = crate::proc_util::hidden_command("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &format!("(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine")])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Some(text).filter(|t| !t.is_empty())
    }
    fn children(&self, pid: u32) -> Vec<u32> {
        processes().into_iter().filter(|(p, pp, _)| *pp == pid && creation_stamp(*p) >= creation_stamp(pid) && *p != pid).map(|(p, _, _)| p).collect()
    }
    fn own_pids(&self) -> Vec<u32> {
        own_chain()
    }
    fn exe_name_of(&self, pid: u32) -> Option<String> {
        processes().into_iter().find(|(p, _, _)| *p == pid).map(|(_, _, n)| n)
    }
    fn file_exists(&self, path: &str) -> bool {
        std::path::Path::new(path).exists()
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The parent's environment plus `extra`, as a CreateProcess block (it applies to the child only).
fn env_block(extra: &[(String, String)]) -> Vec<u16> {
    let mut vars: Vec<(String, String)> = std::env::vars().filter(|(k, _)| !extra.iter().any(|(e, _)| e.eq_ignore_ascii_case(k))).collect();
    vars.extend(extra.iter().cloned());
    let mut block: Vec<u16> = Vec::new();
    for (k, v) in vars {
        block.extend(format!("{k}={v}").encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

fn visible_windows_of(pids_or_exe: impl Fn(u32) -> bool) -> Vec<(HWND, u32, i64)> {
    struct Ctx<'a> {
        keep: &'a dyn Fn(u32) -> bool,
        found: Vec<(HWND, u32, i64)>,
    }
    unsafe extern "system" fn cb(h: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut Ctx) };
        let pid = win::pid_of(h.0 as isize);
        if (ctx.keep)(pid) && unsafe { IsWindowVisible(h) }.as_bool() {
            let mut r = RECT::default();
            if unsafe { GetWindowRect(h, &mut r) }.is_ok() {
                ctx.found.push((h, pid, i64::from(r.right - r.left) * i64::from(r.bottom - r.top)));
            }
        }
        BOOL(1)
    }
    let mut ctx = Ctx { keep: &pids_or_exe, found: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.found
}

impl LaunchOs for RealLaunch {
    fn tree(&self, pid: u32) -> Vec<u32> {
        tree_of(pid)
    }
    fn stamp(&self, pid: u32) -> u64 {
        creation_stamp(pid)
    }
    fn own_pids(&self) -> Vec<u32> {
        own_chain()
    }
    fn alive(&self, pid: u32) -> bool {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
            let mut code = 0u32;
            let ok = GetExitCodeProcess(h, &mut code).is_ok();
            let _ = CloseHandle(h);
            ok && code == 259 // STILL_ACTIVE
        }
    }
    fn close_windows(&self, pids: &[u32]) {
        for (h, _, _) in visible_windows_of(|p| pids.contains(&p)) {
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
    fn kill(&self, procs: &[(u32, u64)]) {
        for (pid, stamp) in procs {
            unsafe {
                // Through one handle: the creation time is checked on the handle that then ends the process.
                use windows::Win32::Foundation::FILETIME;
                use windows::Win32::System::Threading::GetProcessTimes;
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, *pid) {
                    let (mut created, mut a, mut b, mut c) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
                    if GetProcessTimes(h, &mut created, &mut a, &mut b, &mut c).is_ok() && *stamp != 0 && ((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)) == *stamp {
                        let _ = TerminateProcess(h, 1);
                    }
                    let _ = CloseHandle(h);
                }
            }
        }
    }
    fn free_port(&self) -> Option<u16> {
        std::net::TcpListener::bind("127.0.0.1:0").ok()?.local_addr().ok().map(|a| a.port())
    }
    fn launch(&self, plan: &Plan) -> Result<u32, String> {
        let mut cmd = wide(&format!("\"{}\" {}", plan.exe, plan.args));
        let cwd = wide(&plan.cwd);
        let exe = wide(&plan.exe);
        let mut env = env_block(&plan.env);
        let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, dwFlags: STARTF_USESHOWWINDOW, wShowWindow: SW_SHOWNOACTIVATE.0 as u16, ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR(exe.as_ptr()),
                Some(PWSTR(cmd.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_UNICODE_ENVIRONMENT,
                Some(env.as_mut_ptr() as *const c_void),
                if plan.cwd.is_empty() { PCWSTR::null() } else { PCWSTR(cwd.as_ptr()) },
                &si,
                &mut pi,
            )
            .map_err(|e| e.to_string())?;
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
        }
        Ok(pi.dwProcessId)
    }
    fn find_window(&self, exe: &str) -> Option<(Hwnd, u32)> {
        // The whole path, not the file name: another app built on the same runtime must never be taken for this one.
        let want = exe.to_ascii_lowercase();
        let same = |pid: u32| win::process_info(pid).0.to_ascii_lowercase() == want;
        // Tool windows, tray helpers and zero-sized windows are not the app's window.
        let mut found = visible_windows_of(same);
        found.retain(|(h, _, area)| *area > 10_000 && !win::class_name(h.0 as isize).is_empty());
        found.sort_by_key(|(_, _, area)| std::cmp::Reverse(*area));
        found.first().map(|(h, pid, _)| (h.0 as isize, *pid))
    }
    fn rect(&self, hwnd: Hwnd) -> Option<Rect> {
        win::info(hwnd).ok().map(|i| i.rect)
    }
    fn place(&self, hwnd: Hwnd, r: Rect) -> bool {
        unsafe { SetWindowPos(win::hwnd(hwnd), None, r.x, r.y, r.w, r.h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER) }.is_ok()
    }
    fn foreground(&self) -> Hwnd {
        unsafe { GetForegroundWindow() }.0 as isize
    }
    fn sleep(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// Live proof with the lab app (its folder in `LEND_WEB_LAB_APP`; it opens at x=-1800, off the main screen): restart it with its door,
/// check the window is back at its old place, run the Node check, then start it the plain way. Run by hand:
/// `cargo test --lib live_restart -- --ignored --nocapture`.
#[cfg(test)]
mod live {
    use super::*;
    use crate::potato::lend::web::launch::{node_check, restart_normally, restart_with_port, Detected, Kind};
    use crate::potato::lend::web::proxy::LocalLink;

    #[test]
    #[ignore = "starts the lab Electron app at x=-1800"]
    fn live_restart_of_the_lab_app() {
        let app = &std::env::var("LEND_WEB_LAB_APP").expect("LEND_WEB_LAB_APP: folder of the lab app");
        let exe = format!(r"{app}\node_modules\electron\dist\electron.exe");
        let os = RealLaunch;
        let first = std::process::Command::new(&exe).arg(app).current_dir(app).spawn().expect("lab app starts");
        let detected = Detected { kind: Kind::Electron, pid: first.id(), exe: exe.clone(), args: format!("\"{app}\""), squirrel: None };
        let mut hwnd = 0;
        for _ in 0..50 {
            if let Some((h, _)) = os.find_window(&exe) {
                hwnd = h;
                break;
            }
            os.sleep(200);
        }
        assert_ne!(hwnd, 0, "the lab window showed");
        let orig = os.rect(hwnd).unwrap();
        assert!(orig.x < 0, "the lab app must sit off the main screen: {orig:?}");
        let r = restart_with_port(&os, &LocalLink, &detected, orig, hwnd).expect("restart with a door");
        let now = os.rect(r.hwnd).unwrap();
        assert_eq!((now.x, now.y, now.w, now.h), (orig.x, orig.y, orig.w, orig.h), "back at its old place");
        assert!(!r.foreground_changed, "focus must not move");
        let outcome = node_check(&LocalLink, r.port, &r.pages[0].id);
        println!("node check: {outcome:?} (the lab app runs with LAB_NODE unset, so it must pass)");
        let ended = restart_normally(&os, &detected, r.pid, Some(now));
        // Stop what this test started, by its own pids only.
        let (_, pid) = os.find_window(&exe).unwrap_or((0, 0));
        if pid != 0 {
            os.close_windows(&os.tree(pid));
            os.sleep(1500);
            os.kill(&os.tree(pid).into_iter().map(|p| (p, os.stamp(p))).collect::<Vec<_>>());
        }
        assert_eq!(ended, Ok(true));
        assert!(outcome.is_ok());
    }
}

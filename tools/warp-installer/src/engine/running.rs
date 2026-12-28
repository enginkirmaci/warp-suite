//! Close suite applications and their CLI companions that are running from
//! files an install, update or uninstall is about to replace or remove.

use anyhow::bail;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The delivery engine's own names. Another `warp-installer` may be doing
/// unrelated work and the engine cannot replace its own running image on
/// Windows, so the installer never closes these processes.
const ENGINE_NAMES: &[&str] = &[
    "warp-installer",
    "warp-installer.exe",
    "warp-suite",
    "warp-suite.exe",
];

const GRACEFUL_WAIT: Duration = Duration::from_secs(5);
const FORCE_WAIT: Duration = Duration::from_secs(2);

/// A process running from a file the installer is about to replace or remove.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningProcess {
    pub pid: u32,
    pub name: String,
    pub executable: PathBuf,
}

impl RunningProcess {
    fn label(&self) -> String {
        format!("{} (pid {})", self.name, self.pid)
    }
}

/// How the engine gets permission to close running processes.
pub enum ClosePrompt<'a> {
    /// The caller already approved it (an explicit `--yes`).
    Yes,
    /// Ask the human; a false answer aborts before any file is changed.
    Ask(&'a mut dyn FnMut(&str) -> anyhow::Result<bool>),
}

impl ClosePrompt<'_> {
    fn approve(&mut self, question: &str) -> anyhow::Result<bool> {
        match self {
            Self::Yes => Ok(true),
            Self::Ask(ask) => ask(question),
        }
    }
}

/// Find processes running from `targets`: the files a command is about to
/// replace or remove. A process matches when its executable has the same file
/// name as a target (which also catches a dev build of the same app) or
/// resolves to the target path. The current process and the installer helper
/// are never returned.
pub fn find(targets: &[PathBuf]) -> Vec<RunningProcess> {
    let mut names = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for target in targets {
        let Some(file_name) = target.file_name() else {
            continue;
        };
        let name = file_name.to_string_lossy().to_ascii_lowercase();
        if ENGINE_NAMES.contains(&name.as_str()) {
            continue;
        }
        names.insert(name);
        paths.insert(target.clone());
        if let Ok(canonical) = super::support::canonicalize(target) {
            paths.insert(canonical);
        }
    }
    if names.is_empty() {
        return Vec::new();
    }
    let self_pid = std::process::id();
    let self_exe = std::env::current_exe()
        .ok()
        .and_then(|path| super::support::canonicalize(&path).ok());
    let mut running: Vec<RunningProcess> = list_processes()
        .into_iter()
        .filter(|process| {
            if process.pid == self_pid {
                return false;
            }
            let name = process.name.to_ascii_lowercase();
            if ENGINE_NAMES.contains(&name.as_str()) {
                return false;
            }
            if self_exe.as_ref().is_some_and(|self_exe| {
                super::support::canonicalize(&process.executable)
                    .ok()
                    .as_ref()
                    == Some(self_exe)
            }) {
                return false;
            }
            names.contains(&name)
                || super::support::canonicalize(&process.executable)
                    .is_ok_and(|executable| paths.contains(&executable))
        })
        .collect();
    running.sort_by(|left, right| left.name.cmp(&right.name).then(left.pid.cmp(&right.pid)));
    running
}

/// Close every process running from `targets`. Prints the processes, asks for
/// approval unless the prompt is already `ClosePrompt::Yes`, and fails before
/// anything is changed when the answer is no or a process survives. Returns
/// the processes it closed.
pub fn close_running(
    targets: &[PathBuf],
    prompt: &mut ClosePrompt<'_>,
) -> anyhow::Result<Vec<RunningProcess>> {
    let running = find(targets);
    if running.is_empty() {
        return Ok(running);
    }
    for process in &running {
        println!(
            "running      {} at {}",
            process.label(),
            process.executable.display()
        );
    }
    if !prompt.approve("Close these running suite apps/CLIs and continue? [Y/n] ")? {
        bail!(
            "left running: {}; close them and retry",
            running
                .iter()
                .map(RunningProcess::label)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    terminate(&running)?;
    println!("closed       {} process(es)", running.len());
    Ok(running)
}

fn terminate(running: &[RunningProcess]) -> anyhow::Result<()> {
    for process in running {
        request_terminate(process.pid);
    }
    if wait_until_gone(running, GRACEFUL_WAIT) {
        return Ok(());
    }
    for process in running {
        if process_alive(process.pid) {
            force_terminate(process.pid);
        }
    }
    if wait_until_gone(running, FORCE_WAIT) {
        return Ok(());
    }
    let stuck: Vec<String> = running
        .iter()
        .filter(|process| process_alive(process.pid))
        .map(RunningProcess::label)
        .collect();
    bail!(
        "could not close {}; close them manually and retry",
        stuck.join(", ")
    );
}

fn wait_until_gone(running: &[RunningProcess], timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if running.iter().all(|process| !process_alive(process.pid)) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(target_os = "linux")]
fn list_processes() -> Vec<RunningProcess> {
    use std::fs;
    use std::os::unix::fs::MetadataExt as _;

    let mut processes = Vec::new();
    let own_uid = fs::metadata("/proc/self").ok().map(|meta| meta.uid());
    let Ok(entries) = fs::read_dir("/proc") else {
        return processes;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if let Some(uid) = own_uid
            && fs::metadata(entry.path()).ok().map(|meta| meta.uid()) != Some(uid)
        {
            continue;
        }
        let Ok(link) = fs::read_link(entry.path().join("exe")) else {
            continue;
        };
        let executable = strip_deleted(&link);
        let Some(name) = executable
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
        else {
            continue;
        };
        if name.is_empty() || !process_alive(pid) {
            continue;
        }
        processes.push(RunningProcess {
            pid,
            name,
            executable,
        });
    }
    processes
}

/// A replaced Linux binary is still running from its old inode; `/proc` then
/// reports the path with this suffix.
#[cfg(target_os = "linux")]
fn strip_deleted(path: &std::path::Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_suffix(" (deleted)") {
        Some(stripped) => PathBuf::from(stripped),
        None => path.to_path_buf(),
    }
}

#[cfg(target_os = "linux")]
fn process_alive(pid: u32) -> bool {
    use std::fs;

    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some((_, rest)) = stat.rsplit_once(')') else {
        return true;
    };
    // A zombie has exited but waits to be reaped; it no longer runs.
    !matches!(rest.trim_start().chars().next(), Some('Z' | 'X' | 'x'))
}

#[cfg(target_os = "linux")]
fn request_terminate(pid: u32) {
    signal(pid, SIGTERM);
}

#[cfg(target_os = "linux")]
fn force_terminate(pid: u32) {
    signal(pid, SIGKILL);
}

#[cfg(target_os = "linux")]
const SIGTERM: i32 = 15;
#[cfg(target_os = "linux")]
const SIGKILL: i32 = 9;

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

#[cfg(target_os = "linux")]
fn signal(pid: u32, signal: i32) {
    // SAFETY: `kill` is a plain syscall wrapper; `pid` is a positive process id
    // read from the process table and the signal is one of the constants above.
    unsafe {
        let _ = kill(pid as i32, signal);
    }
}

#[cfg(windows)]
fn list_processes() -> Vec<RunningProcess> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let mut processes = Vec::new();
    // SAFETY: the snapshot call returns an owned process handle or an error;
    // the handle is closed before returning.
    let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(snapshot) => snapshot,
        Err(error) => {
            eprintln!("warning: could not snapshot running processes: {error}");
            return processes;
        }
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `snapshot` is a valid handle and `entry.dwSize` is initialized.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        let pid = entry.th32ProcessID;
        if pid != 0
            && let Some(executable) = process_image_path(pid)
            && let Some(name) = executable
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .filter(|name| !name.is_empty())
        {
            processes.push(RunningProcess {
                pid,
                name,
                executable,
            });
        }
        // SAFETY: `snapshot` is a valid handle and `entry` was filled in.
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    // SAFETY: `snapshot` came from `CreateToolhelp32Snapshot` above.
    let _ = unsafe { CloseHandle(snapshot) };
    processes
}

/// The full image path for `pid`, or `None` when it exited or is protected.
#[cfg(windows)]
fn process_image_path(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;

    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    // SAFETY: `OpenProcess` returns an owned handle or an error; the handle is
    // closed before returning.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;
    // SAFETY: the handle is valid for this call and `buffer` can hold
    // `length` UTF-16 code units.
    let queried = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    // SAFETY: closes the handle opened above.
    let _ = unsafe { CloseHandle(process) };
    queried.ok()?;
    let length = length as usize;
    if length == 0 || length > buffer.len() {
        return None;
    }
    buffer.truncate(length);
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer)))
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return false;
    }
    // SAFETY: `OpenProcess` returns an owned handle or an error; the handle is
    // closed before returning.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let mut exit_code = 0u32;
    // SAFETY: the handle is valid for this call and `exit_code` is writable.
    let alive = unsafe { GetExitCodeProcess(process, &mut exit_code) }.is_ok()
        && exit_code == STILL_ACTIVE.0 as u32;
    // SAFETY: closes the handle opened above.
    let _ = unsafe { CloseHandle(process) };
    alive
}

#[cfg(windows)]
struct WindowSearch {
    pid: u32,
    found: bool,
}

/// Ask a process's top-level windows to close; processes without windows fall
/// through to the forced pass.
#[cfg(windows)]
fn request_terminate(pid: u32) {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;

    let mut search = WindowSearch { pid, found: false };
    // SAFETY: `search` lives for the duration of the synchronous `EnumWindows`
    // call, and the callback only mutates it during that call.
    let _ = unsafe {
        EnumWindows(
            Some(close_windows_for_pid),
            LPARAM(&mut search as *mut WindowSearch as isize),
        )
    };
    if !search.found {
        // A console or windowless process has nothing to close gracefully;
        // go straight to the forced pass rather than waiting out the timeout.
        force_terminate(pid);
    }
}

#[cfg(windows)]
unsafe extern "system" fn close_windows_for_pid(
    window: windows::Win32::Foundation::HWND,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::core::BOOL {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };

    // SAFETY: `lparam` points at the `WindowSearch` supplied by
    // `request_terminate`, which outlives this synchronous enumeration.
    let search = unsafe { &mut *(lparam.0 as *mut WindowSearch) };
    let mut owner = 0u32;
    // SAFETY: `window` was enumerated by Windows and `owner` is writable.
    unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
    if owner == search.pid {
        search.found = true;
        // SAFETY: the window belongs to the target process; a failure to post
        // only falls back to the forced pass after the graceful wait.
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    windows::core::BOOL::from(true)
}

#[cfg(windows)]
fn force_terminate(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};

    // SAFETY: `OpenProcess` returns an owned handle or an error; the handle is
    // closed before returning.
    if let Ok(process) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
        // SAFETY: the handle has PROCESS_TERMINATE access for this call.
        let _ = unsafe { TerminateProcess(process, 1) };
        // SAFETY: closes the handle opened above.
        let _ = unsafe { CloseHandle(process) };
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn list_processes() -> Vec<RunningProcess> {
    Vec::new()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn process_alive(_pid: u32) -> bool {
    false
}

#[cfg(not(any(target_os = "linux", windows)))]
fn request_terminate(_pid: u32) {}

#[cfg(not(any(target_os = "linux", windows)))]
fn force_terminate(_pid: u32) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    fn spawn_named(dir: &Path, name: &str) -> Child {
        let path = dir.join(name);
        fs::copy("/bin/sleep", &path).expect("copy sleep");
        let mut permissions = fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod");
        // Another test thread may fork while the copy's write handle is open
        // and briefly pass a writable descriptor to the new process, which
        // makes execve report ETXTBSY until that child execs.
        for _ in 0..100 {
            match Command::new(&path)
                .arg("60")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => return child,
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("spawn sleep: {error}"),
            }
        }
        panic!("spawn sleep: executable stayed busy");
    }

    fn wait_for_find(target: &Path) -> Vec<RunningProcess> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let found = find(&[target.to_path_buf()]);
            if !found.is_empty() || Instant::now() >= deadline {
                return found;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn stop(mut child: Child) {
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn finds_a_process_by_target_name() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("warp-demo-find");
        let child = spawn_named(tmp.path(), "warp-demo-find");
        let found = wait_for_find(&target);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].pid, child.id());
        assert_eq!(found[0].name, "warp-demo-find");
        stop(child);
    }

    #[test]
    fn never_returns_the_installer_helper() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("warp-installer");
        let child = spawn_named(tmp.path(), "warp-installer");
        std::thread::sleep(Duration::from_millis(200));
        assert!(find(&[target]).is_empty());
        stop(child);
    }

    #[test]
    fn declining_leaves_the_process_running() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("warp-demo-decline");
        let child = spawn_named(tmp.path(), "warp-demo-decline");
        assert_eq!(wait_for_find(&target).len(), 1);
        let mut ask = |_: &str| Ok(false);
        let error = close_running(&[target], &mut ClosePrompt::Ask(&mut ask))
            .expect_err("declined confirmation");
        assert!(error.to_string().contains("left running"), "{error}");
        assert!(process_alive(child.id()));
        stop(child);
    }

    #[test]
    fn approving_closes_the_process() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("warp-demo-approve");
        let mut child = spawn_named(tmp.path(), "warp-demo-approve");
        assert_eq!(wait_for_find(&target).len(), 1);
        let mut ask = |_: &str| Ok(true);
        let closed = close_running(&[target], &mut ClosePrompt::Ask(&mut ask)).expect("approved");
        assert_eq!(closed.len(), 1);
        assert!(!process_alive(child.id()));
        let _ = child.wait();
    }

    #[test]
    fn yes_closes_without_asking() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("warp-demo-yes");
        let mut child = spawn_named(tmp.path(), "warp-demo-yes");
        assert_eq!(wait_for_find(&target).len(), 1);
        let closed = close_running(&[target], &mut ClosePrompt::Yes).expect("yes");
        assert_eq!(closed.len(), 1);
        assert!(!process_alive(child.id()));
        let _ = child.wait();
    }
}

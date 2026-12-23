//! Launching and interrogating a sibling suite app.
//!
//! The suite's app registry (`~/.warp/apps.json`) is the one source of truth
//! for where a sibling lives. This module reads it; it never scans `PATH` or
//! guesses from `current_exe()`. A probe ([`installed`], [`version`]) is a
//! read only. When a launcher needs an app that is missing or stale, it may
//! ask the `warp-installer` helper shipped with the bundle to repair the
//! registry; the app itself never writes the file.
//!
//! Std only, so the headless crates can carry it too.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long a sibling gets to answer `--version`.
const VERSION_DEADLINE: Duration = Duration::from_secs(2);

/// A miss may ask the helper to repair the registry once per process; the
/// helper's `ensure` fills every app it can see, so a second spawn would add
/// nothing to the same bundle.
static ENSURE_ATTEMPTED: AtomicBool = AtomicBool::new(false);

/// The executable's file name on this platform.
pub fn exe_name(app: &str) -> String {
    #[cfg(windows)]
    {
        format!("{app}.exe")
    }
    #[cfg(not(windows))]
    {
        app.to_string()
    }
}

/// Where a sibling's binary is, if the registry names a valid one.
///
/// `app` is the binary stem (`warp-station`, `warp-notes`, …), not the display
/// name. This is a pure read: it never repairs the registry and never falls
/// back to `PATH` or a neighbouring file. Launchers use [`launch_path`].
pub fn binary(app: &str) -> Option<PathBuf> {
    crate::registry::resolve(app)
}

/// Resolve a sibling for launching. A valid registry entry wins; when the
/// entry is missing or stale, the bundle's helper gets one chance to `ensure`
/// it before the registry is read again. Only suite apps trigger the helper.
pub fn launch_path(app: &str) -> Option<PathBuf> {
    if let Some(path) = binary(app) {
        return Some(path);
    }
    if !crate::registry::is_suite_app(app) {
        return None;
    }
    if !ensure_bundle() {
        return None;
    }
    binary(app)
}

/// Whether this app can offer "Open <sibling>" at all. A pure registry read:
/// probes run from render or background scan paths and must not spawn help.
pub fn installed(app: &str) -> bool {
    binary(app).is_some()
}

/// The facts a sibling prints for `--version`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionInfo {
    pub version: String,
    pub commit: String,
    pub channel: String,
}

/// Ask an installed sibling for its version line.
///
/// Every suite app answers `--version` as `<name> <version> (<commit>) · <channel>`
/// before it opens a window, so this is the one fact source that works for a
/// binary this process did not compile. `None` means missing, a failed exit or
/// an unreadable line — or a child whose first line never arrives before the
/// deadline. A child that prints it is stopped as soon as the line arrives, so
/// it does not have to exit on its own.
pub fn version(app: &str) -> Option<VersionInfo> {
    version_from(&binary(app)?)
}

/// Ask the helper next to this bundle (or an ancestor) to fill missing or
/// stale registry entries. The helper is the only writer. This runs at most
/// once per process; launchers call it implicitly, and an app may call it at
/// startup before a render-only readiness gate reads the registry.
pub fn ensure_bundle() -> bool {
    if ENSURE_ATTEMPTED.swap(true, Ordering::AcqRel) {
        return false;
    }
    let Some(helper) = helper_path() else {
        tracing::debug!("no warp-installer helper next to this app");
        return false;
    };
    let mut command = command(&helper);
    command
        .arg("ensure")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            tracing::debug!("could not run {}: {err}", helper.display());
            return false;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return true,
            Ok(Some(status)) => {
                tracing::debug!("warp-installer ensure failed: {status}");
                return false;
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                tracing::debug!("warp-installer ensure timed out");
                return false;
            }
            Err(err) => {
                tracing::debug!("could not wait for warp-installer ensure: {err}");
                return false;
            }
        }
    }
}

/// The helper next to the app, then its ancestors: the Linux/dev flat bin, the
/// installed suite's root, and the portable bundle's root all work.
fn helper_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?;
    // Bundles published during the rename carry both names; old app builds
    // only know the legacy one.
    let names = [exe_name("warp-installer"), exe_name("warp-suite")];
    for _ in 0..4 {
        for name in &names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        dir = dir.parent()?;
    }
    None
}

fn version_from(binary: &Path) -> Option<VersionInfo> {
    let mut child = command(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + VERSION_DEADLINE;
    // Read stdout on its own thread. A descendant that inherits the pipe keeps
    // writing it after the child is gone, so waiting for EOF here would block
    // forever; the thread sends what it reads and this side stops at the
    // deadline.
    let mut pipe = child.stdout.take()?;
    let (sender, reader) = std::sync::mpsc::channel();
    let _ = std::thread::spawn(move || {
        use std::io::Read as _;

        let mut buffer = [0u8; 1024];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if sender.send(buffer[..read].to_vec()).is_err() {
                        break;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    let mut stdout = Vec::new();
    loop {
        // The answer is the line, not the exit: stop the child as soon as a
        // complete line arrives, so a launcher that prints and then keeps
        // running (or opens a window) costs one line, not the deadline.
        match reader.recv_timeout(Duration::from_millis(10)) {
            Ok(bytes) => {
                stdout.extend_from_slice(&bytes);
                if stdout.contains(&b'\n') {
                    let _ = child.kill();
                    let _ = child.wait();
                    return first_line(&stdout);
                }
            }
            // EOF: the last line may have no terminator, so parse what arrived
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let _ = child.kill();
                let _ = child.wait();
                return first_line(&stdout);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => {}
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    // The child is gone, so the bytes it wrote are all there is; wait only for
    // its first line, not for the pipe to close.
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match reader.recv_timeout(remaining) {
            Ok(bytes) => {
                stdout.extend_from_slice(&bytes);
                if stdout.contains(&b'\n') {
                    break;
                }
            }
            // EOF: the last line may have no terminator, so parse what arrived
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    first_line(&stdout)
}

/// The child's first line, parsed.
fn first_line(stdout: &[u8]) -> Option<VersionInfo> {
    let stdout = String::from_utf8_lossy(stdout);
    parse_version_line(stdout.lines().next()?)
}

fn parse_version_line(line: &str) -> Option<VersionInfo> {
    let version = line.split_whitespace().find(|token| is_version(token))?;
    // The current line carries `(<commit>)`; an older install may still say
    // `(build 42 · <commit>)`, so the commit is the last segment in the parens.
    let commit = line
        .find('(')
        .and_then(|open| {
            let rest = &line[open + 1..];
            let close = rest.find(')')?;
            Some(rest[..close].rsplit('·').next().unwrap_or_default().trim())
        })
        .filter(|commit| !commit.is_empty())
        .unwrap_or("unknown");
    let channel = line
        .rsplit_once('·')
        .map(|(_, channel)| channel.trim())
        .filter(|channel| !channel.is_empty())
        .unwrap_or("dev");
    Some(VersionInfo {
        version: version.to_string(),
        commit: commit.to_string(),
        channel: channel.to_string(),
    })
}

fn is_version(token: &str) -> bool {
    let core = token.split(['-', '+']).next().unwrap_or(token);
    let mut parts = core.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    [major, minor, patch]
        .into_iter()
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn command(binary: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(binary);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    {
        Command::new(binary)
    }
}

/// Spawns a sibling detached: the window outlives the app that opened it.
///
/// Windows gets `CREATE_NO_WINDOW` so a GUI that is really a console binary
/// leaves no console behind.
pub fn open(app: &str) -> Result<(), String> {
    open_with_args(app, &[])
}

/// Spawns a sibling detached with arguments (for example a deep-link path).
///
/// The arguments are passed to the app's own command line; a running
/// single-instance app receives them through its door.
pub fn open_with_args(app: &str, args: &[&OsStr]) -> Result<(), String> {
    let Some(binary) = launch_path(app) else {
        return Err(format!(
            "{app} is not registered; run the suite installer or `warp-installer register`"
        ));
    };
    command(&binary)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("could not start {app}: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_executable_name_carries_the_platform_suffix() {
        let name = exe_name("warp-notes");
        if cfg!(windows) {
            assert_eq!(name, "warp-notes.exe");
        } else {
            assert_eq!(name, "warp-notes");
        }
    }

    #[test]
    fn an_app_nobody_installed_is_not_found() {
        assert!(!installed("warp-suite-definitely-not-installed"));
        assert!(version("warp-suite-definitely-not-installed").is_none());
        assert!(open("warp-suite-definitely-not-installed").is_err());
    }

    #[test]
    fn the_version_line_yields_the_app_facts() {
        assert_eq!(
            parse_version_line("Warp Station 0.1.51 (51c13d0) · dev"),
            Some(VersionInfo {
                version: "0.1.51".into(),
                commit: "51c13d0".into(),
                channel: "dev".into(),
            })
        );
        assert_eq!(
            parse_version_line("warp-snapit 0.1.4 (abc1234) · stable"),
            Some(VersionInfo {
                version: "0.1.4".into(),
                commit: "abc1234".into(),
                channel: "stable".into(),
            })
        );
        assert_eq!(parse_version_line("not a version line"), None);
        assert_eq!(parse_version_line("Warp Notes 1.2 (abc) · dev"), None);
        assert_eq!(
            parse_version_line("Warp Station 0.1.8 (build 42 · d904edc) · dev"),
            Some(VersionInfo {
                version: "0.1.8".into(),
                commit: "d904edc".into(),
                channel: "dev".into(),
            })
        );
        assert_eq!(
            parse_version_line("Warp Notes 0.1.4"),
            Some(VersionInfo {
                version: "0.1.4".into(),
                commit: "unknown".into(),
                channel: "dev".into(),
            })
        );
    }

    #[test]
    fn a_version_token_is_three_numeric_parts() {
        assert!(is_version("0.1.51"));
        assert!(is_version("0.2.0-rc.1"));
        assert!(!is_version("0.1"));
        assert!(!is_version("0.1.x"));
        assert!(!is_version("v0.1.51"));
    }

    #[cfg(unix)]
    #[test]
    fn an_installed_script_answers_its_version_line() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("warp-fake");
        std::fs::write(
            &path,
            "#!/bin/sh\nprintf 'Warp Fake 1.2.3 (abc1234) · dev\\n'\n",
        )
        .expect("write script");
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("chmod");

        assert_eq!(
            version_from(&path),
            Some(VersionInfo {
                version: "1.2.3".into(),
                commit: "abc1234".into(),
                channel: "dev".into(),
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_holder_after_the_child_exits_does_not_block_the_probe() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("warp-fake");
        // the shell is done at once, but the background sleep inherits stdout
        // and keeps the pipe open: waiting for EOF would take the whole sleep
        std::fs::write(&path, "#!/bin/sh\nsleep 30 &\nprintf 'line\\n'\n").expect("write script");
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("chmod");

        let started = Instant::now();
        // "line" is not a version line, but it must be read and rejected
        // rather than waiting on the pipe holder
        assert_eq!(version_from(&path), None);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the probe waited on the pipe holder for {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_launcher_that_prints_and_keeps_running_is_stopped_after_its_line() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("warp-fake");
        // the line is the answer; the sleep must not hold the probe to the
        // deadline, and killing the shell's `exec` target leaves no orphan
        std::fs::write(
            &path,
            "#!/bin/sh\nprintf 'Warp Fake 1.2.3 (abc1234) · dev\\n'\nexec sleep 30\n",
        )
        .expect("write script");
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("chmod");

        let started = Instant::now();
        assert_eq!(
            version_from(&path),
            Some(VersionInfo {
                version: "1.2.3".into(),
                commit: "abc1234".into(),
                channel: "dev".into(),
            })
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the probe waited for the launcher to exit for {:?}",
            started.elapsed()
        );
    }
}

//! Companion CLI resolution and on-demand start for the warp-agent door.
//!
//! The headless runtime is `warp-agent-cli serve`; it is a companion binary in
//! the same directory as the installed `warp-agent` GUI, never a suite app of
//! its own. This module resolves it only from the registry-recorded, verified
//! `warp-agent` executable, probes the published door without starting
//! anything, and offers an explicit blocking start helper for actions that
//! want a runtime.
//!
//! Passive callers (watchers, settings probes, status reads) use [`probe`] /
//! [`probe_in`], which never spawns a process. Only explicit actions call
//! [`ensure_started`] / [`ensure_started_in`]; those block until a protocol-4
//! door answers or the deadline expires and must be called off a UI thread.
//! Neither helper ever launches the GUI.

use crate::door::{self, MAX_LINE};
use crate::registry;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long [`ensure_started`] waits for a protocol-4 host by default.
pub const START_DEADLINE: Duration = Duration::from_secs(15);

/// The registered GUI whose directory holds the companion CLI.
const HOST_APP: &str = "warp-agent";
/// The companion console binary's executable stem.
const COMPANION_APP: &str = "warp-agent-cli";
/// Bound on one passive probe's connect, write and read.
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
/// Poll cadence after the companion has been spawned.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Every timeout passed to std's socket or sleep APIs must be positive.
const MIN_TIMEOUT: Duration = Duration::from_millis(1);
/// A passive probe skips unsolicited push frames while waiting for `ping`.
const MAX_SKIPPED_FRAMES: usize = 64;
/// The request id of the start helper's only command.
const PING_ID: u64 = 1;
/// A freshly replaced executable can be transiently busy on Unix while a
/// sibling fork/exec is closing its inherited descriptor.
const SPAWN_ATTEMPTS: usize = 5;
/// Delay between transient busy-executable spawn attempts.
const SPAWN_RETRY_DELAY: Duration = Duration::from_millis(20);

struct Flight {
    result: Mutex<Option<Result<(), AgentError>>>,
    done: Condvar,
}

/// Publishes a flight's terminal result on normal completion and on unwind,
/// so a panicking leader can never leave followers waiting on a None result.
struct FlightGuard {
    key: PathBuf,
    flight: Arc<Flight>,
    finished: bool,
}

impl FlightGuard {
    fn new(key: PathBuf, flight: Arc<Flight>) -> Self {
        Self {
            key,
            flight,
            finished: false,
        }
    }

    fn finish(&mut self, result: Result<(), AgentError>) {
        if self.finished {
            return;
        }
        self.finished = true;
        // During unwinding a panic from a poisoned lock would abort the
        // process; publishing the terminal error is still the right action.
        *lock_recover(&self.flight.result) = Some(result);
        lock_recover(&FLIGHTS).remove(&self.key);
        self.flight.done.notify_all();
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.finish(Err(AgentError::Aborted));
        }
    }
}

fn lock_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One in-flight start per endpoint directory: concurrent callers join the
/// same attempt instead of spawning a second companion.
static FLIGHTS: Mutex<BTreeMap<PathBuf, Arc<Flight>>> = Mutex::new(BTreeMap::new());

/// Named failures from companion resolution and the blocking start helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentError {
    /// No executable `warp-agent-cli` sits beside the verified, registered
    /// `warp-agent` executable. There is no `PATH`, `current_exe()` or
    /// neighbouring-file fallback.
    MissingCompanion,
    /// The resolved companion could not be spawned.
    SpawnFailed { path: PathBuf, message: String },
    /// A live door answered with an old protocol version (for example a v3
    /// GUI), did not identify itself as `warp-agent`, or answered with a
    /// malformed/non-JSON frame.
    OldDoor { version: Option<u32> },
    /// A live listener explicitly refused the token with an `ok:false`
    /// handshake answer. Malformed, non-JSON or identity-mismatched answers
    /// are classified as an unknown owner: [`AgentError::OldDoor`] with
    /// `version: None`.
    AuthRefused,
    /// No protocol-4 door answered before the deadline.
    Timeout { waited: Duration },
    /// The in-flight start attempt ended without a result (for example a
    /// panic in the helper); followers receive this instead of waiting
    /// forever.
    Aborted,
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingCompanion => write!(
                f,
                "warp-agent-cli is missing beside the registered warp-agent executable; reinstall the suite"
            ),
            Self::SpawnFailed { path, message } => {
                write!(f, "could not start {}: {message}", path.display())
            }
            Self::OldDoor {
                version: Some(version),
            } => write!(
                f,
                "an old Warp Agent door speaks protocol {version}; restart or update Warp Agent"
            ),
            Self::OldDoor { version: None } => write!(
                f,
                "an unknown process owns the Warp Agent door; restart or update Warp Agent"
            ),
            Self::AuthRefused => write!(f, "the Warp Agent door refused the token"),
            Self::Timeout { waited } => write!(
                f,
                "no protocol-4 Warp Agent door answered within {:.1} s",
                waited.as_secs_f64()
            ),
            Self::Aborted => write!(f, "the Warp Agent start attempt was aborted"),
        }
    }
}

impl std::error::Error for AgentError {}

/// The passive outcome of looking at the published door endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorProbe {
    /// An authenticated `ping` answered protocol 4.
    Ready,
    /// No endpoint was published, or nothing is listening at it.
    NotRunning,
    /// A live door answered, but not as a protocol-4 `warp-agent` host.
    OldDoor { version: Option<u32> },
    /// A live listener explicitly refused the token with an `ok:false`
    /// handshake answer; malformed or non-JSON answers are
    /// [`DoorProbe::OldDoor`] with `version: None`.
    AuthRefused,
}

/// Resolve the companion CLI next to the active registry's `warp-agent`.
///
/// # Errors
///
/// [`AgentError::MissingCompanion`] when the registry is unreadable or names no
/// executable `warp-agent`, or when no executable `warp-agent-cli` sits beside
/// it.
pub fn companion_path() -> Result<PathBuf, AgentError> {
    companion_path_in(&registry::file())
}

/// Resolve the companion CLI from an explicit registry file.
///
/// This is the test seam for [`companion_path`]: it reads the same registry
/// document and applies the same no-fallback rule.
///
/// # Errors
///
/// [`AgentError::MissingCompanion`] when the registry is unreadable or names no
/// executable `warp-agent`, or when no executable `warp-agent-cli` sits beside
/// it.
pub fn companion_path_in(registry_file: &Path) -> Result<PathBuf, AgentError> {
    let apps = registry::read_at(registry_file).map_err(|_| AgentError::MissingCompanion)?;
    let host = apps.path(HOST_APP).ok_or(AgentError::MissingCompanion)?;
    if !host.is_absolute() {
        return Err(AgentError::MissingCompanion);
    }
    let directory = host.parent().ok_or(AgentError::MissingCompanion)?;
    let companion = directory.join(crate::sibling::exe_name(COMPANION_APP));
    if registry::is_executable(&companion) {
        Ok(companion)
    } else {
        Err(AgentError::MissingCompanion)
    }
}

/// Passively probe the active door endpoint; this never spawns anything.
///
/// Blocking network work with bounded socket timeouts, suitable for a
/// watcher or a background probe — never for a UI render path.
pub fn probe() -> DoorProbe {
    probe_in(&crate::paths::app_dir("agent"))
}

/// Passively probe the door endpoint in `agent_dir`; this never spawns.
///
/// Blocking network work with bounded socket timeouts. Callers on a UI thread
/// should move the probe to a worker.
pub fn probe_in(agent_dir: &Path) -> DoorProbe {
    probe_with_timeout(agent_dir, PROBE_TIMEOUT)
}

/// Ensure a protocol-4 warp-agent host is answering at the active endpoint.
///
/// **This function blocks and must be called off a UI thread.** It returns
/// immediately when a current host already answers; rejects an old/unknown
/// owner without killing it; otherwise spawns the resolved companion with
/// `serve`, waits boundedly for an authenticated protocol-4 `ping`, and
/// single-flights concurrent callers. Passive callers must use [`probe`]
/// instead and never trigger a start.
///
/// # Errors
///
/// [`AgentError::MissingCompanion`], [`AgentError::SpawnFailed`],
/// [`AgentError::OldDoor`], [`AgentError::AuthRefused`] or
/// [`AgentError::Timeout`]. [`AgentError::Aborted`] is published to waiters
/// when an in-flight attempt unwinds unexpectedly.
pub fn ensure_started() -> Result<(), AgentError> {
    ensure_started_in(&crate::paths::app_dir("agent"), &registry::file())
}

/// Ensure a host is answering at `agent_dir`, resolving the companion through
/// an explicit registry file.
///
/// **This function blocks and must be called off a UI thread.** It is the
/// test seam for [`ensure_started`] and never touches the process's real
/// `$HOME`.
///
/// # Errors
///
/// See [`ensure_started`].
pub fn ensure_started_in(agent_dir: &Path, registry_file: &Path) -> Result<(), AgentError> {
    ensure_started_within(agent_dir, registry_file, START_DEADLINE)
}

/// Ensure a host is answering at `agent_dir` within an explicit deadline.
///
/// **This function blocks and must be called off a UI thread.** Concurrent
/// callers for the same `agent_dir` share one in-flight attempt.
///
/// # Errors
///
/// See [`ensure_started`].
pub fn ensure_started_within(
    agent_dir: &Path,
    registry_file: &Path,
    timeout: Duration,
) -> Result<(), AgentError> {
    let started = Instant::now();
    let budget = timeout.max(MIN_TIMEOUT);
    single_flight(agent_dir, started, budget, || {
        ensure_once(agent_dir, registry_file, started, budget)
    })
}

fn single_flight(
    agent_dir: &Path,
    started: Instant,
    budget: Duration,
    run: impl FnOnce() -> Result<(), AgentError>,
) -> Result<(), AgentError> {
    enum Role {
        Leader(Arc<Flight>),
        Follower(Arc<Flight>),
    }
    let role = {
        let mut flights = FLIGHTS.lock().expect("agent start flights poisoned");
        match flights.entry(agent_dir.to_path_buf()) {
            Entry::Occupied(entry) => Role::Follower(Arc::clone(entry.get())),
            Entry::Vacant(entry) => {
                let flight = Arc::new(Flight {
                    result: Mutex::new(None),
                    done: Condvar::new(),
                });
                entry.insert(Arc::clone(&flight));
                Role::Leader(flight)
            }
        }
    };
    match role {
        Role::Follower(flight) => wait_for_flight(&flight, started, budget),
        Role::Leader(flight) => {
            let mut guard = FlightGuard::new(agent_dir.to_path_buf(), Arc::clone(&flight));
            let result = run();
            guard.finish(result.clone());
            result
        }
    }
}

fn wait_for_flight(flight: &Flight, started: Instant, budget: Duration) -> Result<(), AgentError> {
    let mut result = flight.result.lock().expect("agent start flight poisoned");
    loop {
        if let Some(result) = result.as_ref() {
            return result.clone();
        }
        let elapsed = started.elapsed();
        if elapsed >= budget {
            return Err(AgentError::Timeout { waited: elapsed });
        }
        let remaining = budget - elapsed;
        let (guard, _) = flight
            .done
            .wait_timeout(result, remaining)
            .expect("agent start flight poisoned");
        result = guard;
    }
}

fn ensure_once(
    agent_dir: &Path,
    registry_file: &Path,
    started: Instant,
    budget: Duration,
) -> Result<(), AgentError> {
    let mut saw_auth_refusal = false;
    loop {
        let elapsed = started.elapsed();
        if elapsed >= budget {
            return Err(timeout_error(saw_auth_refusal, elapsed));
        }
        let remaining = budget - elapsed;
        let probe_timeout = remaining.min(PROBE_TIMEOUT).max(MIN_TIMEOUT);
        match probe_with_timeout(agent_dir, probe_timeout) {
            DoorProbe::Ready => return Ok(()),
            DoorProbe::OldDoor { version } => return Err(AgentError::OldDoor { version }),
            // A fresh endpoint can race a token rotation. Keep re-reading and
            // probing, but never spawn while a live listener keeps refusing:
            // only a NotRunning result (the old owner is gone) may spawn.
            DoorProbe::AuthRefused => saw_auth_refusal = true,
            DoorProbe::NotRunning => break,
        }
        let elapsed = started.elapsed();
        if elapsed >= budget {
            return Err(timeout_error(saw_auth_refusal, elapsed));
        }
        std::thread::sleep(POLL_INTERVAL.min(budget - elapsed));
    }
    if started.elapsed() >= budget {
        return Err(AgentError::Timeout {
            waited: started.elapsed(),
        });
    }
    let companion = companion_path_in(registry_file)?;
    spawn_host(&companion)?;
    let mut saw_auth_refusal = false;
    loop {
        let elapsed = started.elapsed();
        if elapsed >= budget {
            return Err(timeout_error(saw_auth_refusal, elapsed));
        }
        let remaining = budget - elapsed;
        let probe_timeout = remaining.min(PROBE_TIMEOUT).max(MIN_TIMEOUT);
        match probe_with_timeout(agent_dir, probe_timeout) {
            DoorProbe::Ready => return Ok(()),
            DoorProbe::OldDoor { version } => return Err(AgentError::OldDoor { version }),
            DoorProbe::AuthRefused => saw_auth_refusal = true,
            DoorProbe::NotRunning => saw_auth_refusal = false,
        }
        let elapsed = started.elapsed();
        if elapsed >= budget {
            return Err(timeout_error(saw_auth_refusal, elapsed));
        }
        std::thread::sleep(POLL_INTERVAL.min(budget - elapsed));
    }
}

fn timeout_error(saw_auth_refusal: bool, waited: Duration) -> AgentError {
    if saw_auth_refusal {
        AgentError::AuthRefused
    } else {
        AgentError::Timeout { waited }
    }
}

fn probe_with_timeout(agent_dir: &Path, timeout: Duration) -> DoorProbe {
    let Some((port, token)) = door::read_endpoint_in(agent_dir) else {
        return DoorProbe::NotRunning;
    };
    // Re-read the files on every call: a host rotates its token each launch.
    let timeout = timeout.max(MIN_TIMEOUT);
    let deadline = Instant::now() + timeout;
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = match TcpStream::connect_timeout(&address, timeout) {
        Ok(stream) => stream,
        Err(_) => return DoorProbe::NotRunning,
    };
    let _ = stream.set_nodelay(true);
    if stream.set_read_timeout(Some(timeout)).is_err()
        || stream.set_write_timeout(Some(timeout)).is_err()
    {
        return DoorProbe::NotRunning;
    }
    probe_stream(stream, &token, deadline)
}

fn probe_stream(stream: TcpStream, token: &str, deadline: Instant) -> DoorProbe {
    let mut reader = BufReader::new(stream);
    let auth = json!({"auth": token});
    if write_frame_within(&mut reader, &auth, deadline).is_err() {
        return DoorProbe::NotRunning;
    }
    let line = match read_frame_within(&mut reader, deadline) {
        Ok(Some(line)) => line,
        Ok(None) | Err(_) => return DoorProbe::NotRunning,
    };
    let Ok(welcome) = serde_json::from_str::<Value>(line.trim()) else {
        return DoorProbe::OldDoor { version: None };
    };
    if welcome.get("ok").and_then(Value::as_bool) != Some(true) {
        return DoorProbe::AuthRefused;
    }
    let ping = door::request_frame(PING_ID, door::cmd::PING, json!({}));
    if write_frame_within(&mut reader, &ping, deadline).is_err() {
        return DoorProbe::NotRunning;
    }
    for _ in 0..MAX_SKIPPED_FRAMES {
        let line = match read_frame_within(&mut reader, deadline) {
            Ok(Some(line)) => line,
            Ok(None) | Err(_) => return DoorProbe::NotRunning,
        };
        let Ok(frame) = serde_json::from_str::<Value>(line.trim()) else {
            return DoorProbe::OldDoor { version: None };
        };
        if frame.get("id").and_then(Value::as_u64) != Some(PING_ID) {
            continue;
        }
        if frame.get("ok").and_then(Value::as_bool) != Some(true) {
            return DoorProbe::OldDoor { version: None };
        }
        let version = frame
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|version| u32::try_from(version).ok());
        let app = frame.get("app").and_then(Value::as_str);
        return if version == Some(door::PROTOCOL) && app == Some(HOST_APP) {
            DoorProbe::Ready
        } else if version == Some(door::PROTOCOL) {
            DoorProbe::OldDoor { version: None }
        } else {
            DoorProbe::OldDoor { version }
        };
    }
    DoorProbe::OldDoor { version: None }
}

fn read_frame_within(
    reader: &mut BufReader<TcpStream>,
    deadline: Instant,
) -> io::Result<Option<String>> {
    let remaining = remaining_until(deadline)?;
    reader.get_mut().set_read_timeout(Some(remaining))?;
    read_frame_line(reader)
}

fn write_frame_within(
    reader: &mut BufReader<TcpStream>,
    frame: &Value,
    deadline: Instant,
) -> io::Result<()> {
    let remaining = remaining_until(deadline)?;
    reader.get_mut().set_write_timeout(Some(remaining))?;
    write_frame(reader.get_mut(), frame)
}

fn remaining_until(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "probe deadline reached",
        ));
    }
    Ok(remaining)
}

fn write_frame(stream: &mut TcpStream, frame: &Value) -> io::Result<()> {
    let mut raw = serde_json::to_vec(frame)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    raw.push(b'\n');
    stream.write_all(&raw)?;
    stream.flush()
}

fn read_frame_line(reader: &mut BufReader<TcpStream>) -> io::Result<Option<String>> {
    let mut limited = (&mut *reader).take(MAX_LINE as u64 + 1);
    let mut line = String::new();
    let read = limited.read_line(&mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if line.len() > MAX_LINE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "door frame exceeds MAX_LINE",
        ));
    }
    Ok(Some(line))
}

fn spawn_host(companion: &Path) -> Result<(), AgentError> {
    let mut command = Command::new(companion);
    command
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Its own process group so terminal signals to this process do not
        // take the background host down with it.
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut attempts = 0;
    let mut child = loop {
        attempts += 1;
        match command.spawn() {
            Ok(child) => break child,
            Err(error)
                if error.kind() == io::ErrorKind::ExecutableFileBusy
                    && attempts < SPAWN_ATTEMPTS =>
            {
                std::thread::sleep(SPAWN_RETRY_DELAY);
            }
            Err(error) => {
                return Err(AgentError::SpawnFailed {
                    path: companion.to_path_buf(),
                    message: error.to_string(),
                });
            }
        }
    };
    // The host outlives this process. Reap it in the background so it does
    // not become a zombie on Unix, and never wait for it here.
    if let Err(error) = std::thread::Builder::new()
        .name("warp-agent-reaper".to_string())
        .spawn(move || {
            let _ = child.wait();
        })
    {
        tracing::warn!("could not spawn the warp-agent reaper thread: {error}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door;
    use crate::registry::{self, AppsFile};
    use serde_json::{Value, json};
    use std::io::BufReader;
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    const HOST_APP: &str = "warp-agent";
    const COMPANION_APP: &str = "warp-agent-cli";

    fn sh_quote(path: &Path) -> String {
        format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
    }

    fn executable(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, content).expect("write fake executable");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).expect("chmod");
        }
    }

    fn registry_file(root: &Path, agent: &Path) -> PathBuf {
        let path = root.join("apps.json");
        let mut apps = AppsFile::default();
        apps.set(HOST_APP, agent);
        registry::write_at(&path, &apps).expect("write apps.json");
        path
    }

    fn spawn_count(marker: &Path) -> usize {
        std::fs::read_to_string(marker)
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }

    #[cfg(unix)]
    fn read_marker(marker: &Path) -> String {
        std::fs::read_to_string(marker).unwrap_or_default()
    }

    struct Scratch {
        root: tempfile::TempDir,
        bin: PathBuf,
        agent_dir: PathBuf,
        registry: PathBuf,
        gui_marker: PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            let root = tempfile::tempdir().expect("tempdir");
            let bin = root.path().join("bin");
            std::fs::create_dir_all(&bin).expect("bin dir");
            let gui_marker = bin.join("gui-launched");
            let gui = bin.join(crate::sibling::exe_name(HOST_APP));
            executable(
                &gui,
                &format!(
                    "#!/bin/sh\nprintf 'gui\\n' >> {}\nexit 0\n",
                    sh_quote(&gui_marker)
                ),
            );
            let registry = registry_file(root.path(), &gui);
            let agent_dir = root.path().join("agent");
            std::fs::create_dir_all(&agent_dir).expect("agent dir");
            Self {
                root,
                bin,
                agent_dir,
                registry,
                gui_marker,
            }
        }

        fn companion(&self, body: &str) -> PathBuf {
            let path = self.bin.join(crate::sibling::exe_name(COMPANION_APP));
            executable(&path, &format!("#!/bin/sh\n{body}"));
            path
        }

        fn spawn_marker(&self) -> PathBuf {
            self.root.path().join("companion-spawned")
        }

        fn trap_companion(&self) -> PathBuf {
            let marker = self.spawn_marker();
            self.companion(&format!(
                "printf 'spawned\\n' >> {}\nexit 0\n",
                sh_quote(&marker)
            ));
            marker
        }

        fn assert_gui_never_launched(&self) {
            assert!(
                !self.gui_marker.exists(),
                "the helper must never launch the GUI"
            );
        }
    }

    #[derive(Clone, Copy)]
    enum FakeAnswer {
        Protocol(u32),
        MissingVersion,
        ForeignApp,
        MissingApp,
    }

    struct FakeDoor {
        port: u16,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    }

    impl FakeDoor {
        fn start(token: &str, answer: FakeAnswer) -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind fake door");
            let port = listener.local_addr().expect("fake door addr").port();
            listener
                .set_nonblocking(true)
                .expect("nonblocking fake door");
            let stop = Arc::new(AtomicBool::new(false));
            let stop_thread = Arc::clone(&stop);
            let token = token.to_string();
            let handle = thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let token = token.clone();
                            thread::spawn(move || serve_connection(stream, &token, answer));
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                port,
                stop,
                handle: Some(handle),
            }
        }

        fn publish(&self, dir: &Path, token: &str) {
            std::fs::create_dir_all(dir).expect("agent dir");
            door::write_private(&door::token_file_in(dir), &format!("{token}\n"))
                .expect("write token");
            door::write_private(&door::port_file_in(dir), &format!("{}\n", self.port))
                .expect("write port");
        }
    }

    impl Drop for FakeDoor {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn write_frame(stream: &mut TcpStream, frame: &Value) -> std::io::Result<()> {
        let mut raw = serde_json::to_vec(frame).expect("serialize frame");
        raw.push(b'\n');
        stream.write_all(&raw)?;
        stream.flush()
    }

    fn serve_connection(mut stream: TcpStream, token: &str, answer: FakeAnswer) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let auth: Value = match serde_json::from_str(line.trim()) {
            Ok(auth) => auth,
            Err(_) => return,
        };
        let provided = auth.get("auth").and_then(Value::as_str).unwrap_or_default();
        if !door::token_matches(provided, token) {
            let _ = write_frame(&mut stream, &json!({"ok": false, "error": "unauthorized"}));
            return;
        }
        if write_frame(&mut stream, &json!({"ok": true})).is_err() {
            return;
        }
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let Ok(request) = serde_json::from_str::<Value>(line.trim()) else {
                return;
            };
            if request.get("cmd").and_then(Value::as_str) != Some(door::cmd::PING) {
                continue;
            }
            let id = request.get("id").and_then(Value::as_u64).unwrap_or(0);
            let frame = match answer {
                FakeAnswer::Protocol(version) => {
                    json!({"id": id, "ok": true, "version": version, "app": "warp-agent"})
                }
                FakeAnswer::MissingVersion => json!({"id": id, "ok": true}),
                FakeAnswer::ForeignApp => {
                    json!({"id": id, "ok": true, "version": 4, "app": "warp-station"})
                }
                FakeAnswer::MissingApp => json!({"id": id, "ok": true, "version": 4}),
            };
            if write_frame(&mut stream, &frame).is_err() {
                return;
            }
        }
    }

    #[test]
    fn resolver_only_uses_the_companion_beside_the_registered_agent() {
        let root = tempfile::tempdir().expect("tempdir");
        let installed = root.path().join("installed");
        std::fs::create_dir_all(&installed).expect("installed dir");
        let agent = installed.join(crate::sibling::exe_name(HOST_APP));
        executable(&agent, "#!/bin/sh\nexit 0\n");
        let companion = installed.join(crate::sibling::exe_name(COMPANION_APP));
        executable(&companion, "#!/bin/sh\nexit 0\n");
        let registry = registry_file(root.path(), &agent);

        assert_eq!(companion_path_in(&registry), Ok(companion));
    }

    #[test]
    fn resolver_never_falls_back_to_neighbours_path_or_current_exe_dir() {
        let root = tempfile::tempdir().expect("tempdir");
        let installed = root.path().join("installed");
        let other = root.path().join("other");
        std::fs::create_dir_all(&installed).expect("installed dir");
        std::fs::create_dir_all(&other).expect("other dir");
        let agent = installed.join(crate::sibling::exe_name(HOST_APP));
        executable(&agent, "#!/bin/sh\nexit 0\n");

        // Every nearby shape a fallback might try, but not the exact companion
        // beside the registered agent.
        let companion_name = crate::sibling::exe_name(COMPANION_APP);
        for decoy in [
            root.path().join(&companion_name),
            other.join(&companion_name),
            installed.join("bin").join(&companion_name),
            installed.join(format!("{companion_name}-old")),
        ] {
            executable(&decoy, "#!/bin/sh\nexit 0\n");
        }

        let registry = registry_file(root.path(), &agent);
        assert_eq!(
            companion_path_in(&registry),
            Err(AgentError::MissingCompanion)
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolver_rejects_a_companion_without_the_executable_bit() {
        let root = tempfile::tempdir().expect("tempdir");
        let installed = root.path().join("installed");
        std::fs::create_dir_all(&installed).expect("installed dir");
        let agent = installed.join(crate::sibling::exe_name(HOST_APP));
        executable(&agent, "#!/bin/sh\nexit 0\n");
        let companion = installed.join(crate::sibling::exe_name(COMPANION_APP));
        std::fs::write(&companion, "#!/bin/sh\nexit 0\n").expect("write companion");
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut permissions = std::fs::metadata(&companion)
                .expect("metadata")
                .permissions();
            permissions.set_mode(0o644);
            std::fs::set_permissions(&companion, permissions).expect("chmod");
        }
        let registry = registry_file(root.path(), &agent);

        assert_eq!(
            companion_path_in(&registry),
            Err(AgentError::MissingCompanion)
        );
    }

    #[test]
    fn resolver_rejects_a_companion_that_is_not_a_file() {
        let root = tempfile::tempdir().expect("tempdir");
        let installed = root.path().join("installed");
        std::fs::create_dir_all(&installed).expect("installed dir");
        let agent = installed.join(crate::sibling::exe_name(HOST_APP));
        executable(&agent, "#!/bin/sh\nexit 0\n");
        std::fs::create_dir(installed.join(crate::sibling::exe_name(COMPANION_APP)))
            .expect("directory decoy");
        let registry = registry_file(root.path(), &agent);

        assert_eq!(
            companion_path_in(&registry),
            Err(AgentError::MissingCompanion)
        );
    }

    #[test]
    fn resolver_requires_a_verified_registered_agent() {
        let root = tempfile::tempdir().expect("tempdir");
        let installed = root.path().join("installed");
        std::fs::create_dir_all(&installed).expect("installed dir");
        let companion = installed.join(crate::sibling::exe_name(COMPANION_APP));
        executable(&companion, "#!/bin/sh\nexit 0\n");

        let registry = root.path().join("apps.json");
        assert_eq!(
            companion_path_in(&registry),
            Err(AgentError::MissingCompanion),
            "an absent registry has no verified agent"
        );

        let agent = installed.join(crate::sibling::exe_name(HOST_APP));
        let registry = registry_file(root.path(), &agent);
        assert_eq!(
            companion_path_in(&registry),
            Err(AgentError::MissingCompanion),
            "a registered path that does not exist is stale"
        );

        std::fs::create_dir(&agent).expect("directory agent");
        assert_eq!(
            companion_path_in(&registry),
            Err(AgentError::MissingCompanion),
            "a directory is not a verified executable agent"
        );

        std::fs::write(&registry, "not a registry").expect("write broken registry");
        assert_eq!(
            companion_path_in(&registry),
            Err(AgentError::MissingCompanion),
            "an unreadable registry has no verified agent"
        );
    }

    #[test]
    fn passive_probe_reports_not_running_without_spawning_or_launching_the_gui() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();

        assert_eq!(probe_in(&scratch.agent_dir), DoorProbe::NotRunning);
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn passive_probe_reports_ready_for_protocol_4_without_spawning() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::Protocol(4));
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(probe_in(&scratch.agent_dir), DoorProbe::Ready);
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn passive_probe_reports_an_old_v3_door_without_spawning() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::Protocol(3));
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(
            probe_in(&scratch.agent_dir),
            DoorProbe::OldDoor { version: Some(3) }
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn passive_probe_reports_an_unknown_owner_as_an_old_door() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::MissingVersion);
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(
            probe_in(&scratch.agent_dir),
            DoorProbe::OldDoor { version: None }
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn passive_probe_rejects_a_protocol_4_answer_from_another_app() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::ForeignApp);
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(
            probe_in(&scratch.agent_dir),
            DoorProbe::OldDoor { version: None }
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn passive_probe_requires_the_agent_app_field() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::MissingApp);
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(
            probe_in(&scratch.agent_dir),
            DoorProbe::OldDoor { version: None }
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn passive_probe_reports_auth_refusal_without_spawning() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("right-token", FakeAnswer::Protocol(4));
        door.publish(&scratch.agent_dir, "wrong-token");

        assert_eq!(probe_in(&scratch.agent_dir), DoorProbe::AuthRefused);
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn passive_probe_reports_a_stale_endpoint_as_not_running() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        door::write_private(&door::token_file_in(&scratch.agent_dir), "token\n")
            .expect("write token");
        // Port 0 is never a listening door endpoint: a stale publication.
        door::write_private(&door::port_file_in(&scratch.agent_dir), "0\n").expect("write port");

        assert_eq!(probe_in(&scratch.agent_dir), DoorProbe::NotRunning);
        assert_eq!(
            spawn_count(&marker),
            0,
            "the passive probe must never spawn"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_returns_immediately_for_a_protocol_4_door() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::Protocol(4));
        door.publish(&scratch.agent_dir, "token");

        let started = Instant::now();
        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.registry,
                Duration::from_secs(1)
            ),
            Ok(())
        );
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "a ready door must return immediately, took {:?}",
            started.elapsed()
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "a ready door must not be started again"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_needs_no_companion_when_the_door_is_already_ready() {
        let scratch = Scratch::new();
        let door = FakeDoor::start("token", FakeAnswer::Protocol(4));
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.root.path().join("missing-apps.json"),
                Duration::from_secs(1),
            ),
            Ok(()),
            "a current host answers without resolving a companion"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_reports_missing_companion_without_launching_the_gui() {
        let scratch = Scratch::new();

        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.registry,
                Duration::from_millis(500),
            ),
            Err(AgentError::MissingCompanion)
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_rejects_a_v3_door_without_spawning_or_killing_it() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::Protocol(3));
        door.publish(&scratch.agent_dir, "token");

        let started = Instant::now();
        let error = ensure_started_within(
            &scratch.agent_dir,
            &scratch.registry,
            Duration::from_secs(2),
        )
        .expect_err("a v3 door must be rejected");
        assert_eq!(error, AgentError::OldDoor { version: Some(3) });
        assert!(
            started.elapsed() < Duration::from_millis(800),
            "a v3 door must be rejected promptly, took {:?}",
            started.elapsed()
        );
        assert_eq!(spawn_count(&marker), 0, "a v3 door must not be replaced");
        assert_eq!(
            probe_in(&scratch.agent_dir),
            DoorProbe::OldDoor { version: Some(3) },
            "the old owner must still be answering"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_rejects_an_unknown_door_owner_without_spawning() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::MissingVersion);
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.registry,
                Duration::from_secs(2)
            ),
            Err(AgentError::OldDoor { version: None })
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "an unknown owner must not be replaced"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_rejects_a_foreign_protocol_4_app_without_spawning() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("token", FakeAnswer::ForeignApp);
        door.publish(&scratch.agent_dir, "token");

        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.registry,
                Duration::from_secs(1)
            ),
            Err(AgentError::OldDoor { version: None })
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "another app owning the door must not be replaced"
        );
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_keeps_polling_a_live_door_refusing_the_token_until_the_deadline() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("right-token", FakeAnswer::Protocol(4));
        door.publish(&scratch.agent_dir, "wrong-token");

        let started = Instant::now();
        let error = ensure_started_within(
            &scratch.agent_dir,
            &scratch.registry,
            Duration::from_millis(350),
        )
        .expect_err("a live door refusing the token must not be spawned against");
        let elapsed = started.elapsed();
        assert_eq!(error, AgentError::AuthRefused);
        assert!(
            elapsed >= Duration::from_millis(300),
            "a persistent auth refusal must be retried until the deadline, returned after {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "the auth-refusal deadline was not bounded: {elapsed:?}"
        );
        assert_eq!(spawn_count(&marker), 0, "a live listener must not be raced");
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn ensure_started_waits_for_an_initial_token_refusal_to_rotate() {
        let scratch = Scratch::new();
        let marker = scratch.trap_companion();
        let door = FakeDoor::start("right-token", FakeAnswer::Protocol(4));
        door.publish(&scratch.agent_dir, "wrong-token");
        let token_file = door::token_file_in(&scratch.agent_dir);
        let rotator = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            door::write_private(&token_file, "right-token\n").expect("rotate token");
        });

        let started = Instant::now();
        let result = ensure_started_within(
            &scratch.agent_dir,
            &scratch.registry,
            Duration::from_secs(2),
        );
        rotator.join().expect("rotator");
        assert_eq!(
            result,
            Ok(()),
            "a transient pre-spawn auth refusal must be retried with fresh endpoint reads"
        );
        assert!(
            started.elapsed() >= Duration::from_millis(150),
            "returned before the token rotated: {:?}",
            started.elapsed()
        );
        assert_eq!(
            spawn_count(&marker),
            0,
            "a live door rotating its token must not be raced"
        );
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_started_spawns_the_companion_with_serve_and_waits_for_a_protocol_4_ping() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        let door = FakeDoor::start("fresh-token", FakeAnswer::Protocol(4));
        let script = format!(
            "[ \"$1\" = serve ] || {{ printf 'bad-args:%s\\n' \"$*\" >> {marker}; exit 9; }}\n\
             printf 'spawned\\n' >> {marker}\n\
             printf '%s\\n' '{token}' > {token_file}\n\
             printf '%s\\n' '{port}' > {port_file}\n",
            marker = sh_quote(&marker),
            token_file = sh_quote(&door::token_file_in(&scratch.agent_dir)),
            port_file = sh_quote(&door::port_file_in(&scratch.agent_dir)),
            token = "fresh-token",
            port = door.port,
        );
        scratch.companion(&script);

        let started = Instant::now();
        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.registry,
                Duration::from_secs(3)
            ),
            Ok(())
        );
        assert_eq!(
            read_marker(&marker),
            "spawned\n",
            "the companion must receive exactly `serve`"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the start waited too long: {:?}",
            started.elapsed()
        );
        assert_eq!(probe_in(&scratch.agent_dir), DoorProbe::Ready);
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_started_spawns_after_an_old_refusing_listener_disappears() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        let old_door = FakeDoor::start("old-right-token", FakeAnswer::Protocol(4));
        old_door.publish(&scratch.agent_dir, "stale-token");
        let new_door = FakeDoor::start("new-token", FakeAnswer::Protocol(4));
        let script = format!(
            "[ \"$1\" = serve ] || exit 9\n\
             printf 'spawned\\n' >> {marker}\n\
             printf '%s\\n' 'new-token' > {token_file}\n\
             printf '%s\\n' '{port}' > {port_file}\n",
            marker = sh_quote(&marker),
            token_file = sh_quote(&door::token_file_in(&scratch.agent_dir)),
            port_file = sh_quote(&door::port_file_in(&scratch.agent_dir)),
            port = new_door.port,
        );
        scratch.companion(&script);
        let agent_dir = scratch.agent_dir.clone();
        let remover = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            let _ = std::fs::remove_file(door::token_file_in(&agent_dir));
            let _ = std::fs::remove_file(door::port_file_in(&agent_dir));
        });

        let result = ensure_started_within(
            &scratch.agent_dir,
            &scratch.registry,
            Duration::from_secs(2),
        );
        remover.join().expect("remover");
        assert_eq!(
            result,
            Ok(()),
            "once the old owner is gone (NotRunning), the start may proceed"
        );
        assert_eq!(spawn_count(&marker), 1);
        assert_eq!(probe_in(&scratch.agent_dir), DoorProbe::Ready);
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_started_rereads_the_endpoint_files_across_token_rotation() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        let door = FakeDoor::start("new-token", FakeAnswer::Protocol(4));
        let script = format!(
            "[ \"$1\" = serve ] || exit 9\n\
             printf 'spawned\\n' >> {marker}\n\
             printf '%s\\n' 'old-token' > {token_file}\n\
             printf '%s\\n' '{port}' > {port_file}\n\
             sleep 0.3\n\
             printf '%s\\n' 'new-token' > {token_file}\n",
            marker = sh_quote(&marker),
            token_file = sh_quote(&door::token_file_in(&scratch.agent_dir)),
            port_file = sh_quote(&door::port_file_in(&scratch.agent_dir)),
            port = door.port,
        );
        scratch.companion(&script);

        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.registry,
                Duration::from_secs(4)
            ),
            Ok(()),
            "each poll must re-read the port and token files"
        );
        assert_eq!(spawn_count(&marker), 1);
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_started_reports_auth_refusal_when_the_spawned_host_never_accepts_the_token() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        let door = FakeDoor::start("right-token", FakeAnswer::Protocol(4));
        let script = format!(
            "[ \"$1\" = serve ] || exit 9\n\
             printf 'spawned\\n' >> {marker}\n\
             printf '%s\\n' 'wrong-token' > {token_file}\n\
             printf '%s\\n' '{port}' > {port_file}\n",
            marker = sh_quote(&marker),
            token_file = sh_quote(&door::token_file_in(&scratch.agent_dir)),
            port_file = sh_quote(&door::port_file_in(&scratch.agent_dir)),
            port = door.port,
        );
        scratch.companion(&script);

        assert_eq!(
            ensure_started_within(
                &scratch.agent_dir,
                &scratch.registry,
                Duration::from_millis(600)
            ),
            Err(AgentError::AuthRefused)
        );
        assert_eq!(spawn_count(&marker), 1);
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_started_reports_spawn_failure() {
        let scratch = Scratch::new();
        let companion = scratch.bin.join(crate::sibling::exe_name(COMPANION_APP));
        executable(&companion, "#!/definitely/not/a/real/interpreter\n");

        let error = ensure_started_within(
            &scratch.agent_dir,
            &scratch.registry,
            Duration::from_millis(500),
        )
        .expect_err("a broken companion must fail to spawn");
        match error {
            AgentError::SpawnFailed { path, .. } => assert_eq!(path, companion),
            other => panic!("expected SpawnFailed, got {other:?}"),
        }
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_started_times_out_boundedly_when_the_companion_never_publishes() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        scratch.companion(&format!(
            "[ \"$1\" = serve ] || exit 9\nprintf 'spawned\\n' >> {}\nexit 0\n",
            sh_quote(&marker)
        ));

        let started = Instant::now();
        let error = ensure_started_within(
            &scratch.agent_dir,
            &scratch.registry,
            Duration::from_millis(250),
        )
        .expect_err("a host that never answers must time out");
        let elapsed = started.elapsed();
        assert!(
            matches!(error, AgentError::Timeout { .. }),
            "expected Timeout, got {error:?}"
        );
        assert_eq!(spawn_count(&marker), 1);
        assert!(
            elapsed >= Duration::from_millis(200),
            "returned before the deadline: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "the deadline was not bounded: {elapsed:?}"
        );
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_started_is_single_flight_for_concurrent_callers() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        let door = FakeDoor::start("token", FakeAnswer::Protocol(4));
        let script = format!(
            "[ \"$1\" = serve ] || exit 9\n\
             printf 'spawned\\n' >> {marker}\n\
             printf '%s\\n' 'token' > {token_file}\n\
             printf '%s\\n' '{port}' > {port_file}\n",
            marker = sh_quote(&marker),
            token_file = sh_quote(&door::token_file_in(&scratch.agent_dir)),
            port_file = sh_quote(&door::port_file_in(&scratch.agent_dir)),
            port = door.port,
        );
        scratch.companion(&script);

        let barrier = Arc::new(std::sync::Barrier::new(4));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let agent_dir = scratch.agent_dir.clone();
            let registry = scratch.registry.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                ensure_started_within(&agent_dir, &registry, Duration::from_secs(3))
            }));
        }
        for handle in handles {
            assert_eq!(handle.join().expect("caller thread"), Ok(()));
        }
        assert_eq!(
            spawn_count(&marker),
            1,
            "concurrent callers must spawn the companion at most once"
        );
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_callers_share_one_failed_start_attempt() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        scratch.companion(&format!(
            "[ \"$1\" = serve ] || exit 9\nprintf 'spawned\\n' >> {}\nexit 0\n",
            sh_quote(&marker)
        ));

        let barrier = Arc::new(std::sync::Barrier::new(3));
        let mut handles = Vec::new();
        for _ in 0..3 {
            let agent_dir = scratch.agent_dir.clone();
            let registry = scratch.registry.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                ensure_started_within(&agent_dir, &registry, Duration::from_millis(800))
            }));
        }
        for handle in handles {
            let result = handle.join().expect("caller thread");
            assert!(
                matches!(result, Err(AgentError::Timeout { .. })),
                "expected a shared Timeout, got {result:?}"
            );
        }
        assert_eq!(
            spawn_count(&marker),
            1,
            "concurrent callers must share one in-flight spawn attempt"
        );
        scratch.assert_gui_never_launched();
    }

    #[cfg(unix)]
    #[test]
    fn a_follower_times_out_at_its_own_deadline_behind_a_longer_leader() {
        let scratch = Scratch::new();
        let marker = scratch.spawn_marker();
        scratch.companion(&format!(
            "[ \"$1\" = serve ] || exit 9\nprintf 'spawned\\n' >> {}\nexit 0\n",
            sh_quote(&marker)
        ));
        let agent_dir = scratch.agent_dir.clone();
        let registry = scratch.registry.clone();
        let leader = thread::spawn(move || {
            ensure_started_within(&agent_dir, &registry, Duration::from_millis(900))
        });
        let wait_started = Instant::now();
        while spawn_count(&marker) == 0 {
            assert!(
                wait_started.elapsed() < Duration::from_millis(500),
                "the leader never spawned its companion"
            );
            thread::sleep(Duration::from_millis(10));
        }

        let follower_started = Instant::now();
        let follower = ensure_started_within(
            &scratch.agent_dir,
            &scratch.registry,
            Duration::from_millis(200),
        );
        let follower_elapsed = follower_started.elapsed();
        assert!(
            matches!(follower, Err(AgentError::Timeout { .. })),
            "expected the follower's own Timeout, got {follower:?}"
        );
        assert!(
            follower_elapsed >= Duration::from_millis(150),
            "the follower returned before its own deadline: {follower_elapsed:?}"
        );
        assert!(
            follower_elapsed < Duration::from_millis(550),
            "the follower waited for the leader instead of its own deadline: {follower_elapsed:?}"
        );
        let leader_result = leader.join().expect("leader thread");
        assert!(
            matches!(leader_result, Err(AgentError::Timeout { .. })),
            "expected the leader's Timeout, got {leader_result:?}"
        );
        assert_eq!(spawn_count(&marker), 1);
        scratch.assert_gui_never_launched();
    }

    #[test]
    fn a_panicking_leader_releases_followers_with_an_aborted_error_and_clears_the_flight() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key = dir.path().join("agent");
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let leader_key = key.clone();
        let leader = thread::spawn(move || {
            single_flight(&leader_key, Instant::now(), Duration::from_secs(2), || {
                entered_tx.send(()).expect("signal entry");
                let _ = release_rx.recv();
                panic!("intentional leader panic");
            })
        });
        entered_rx.recv().expect("leader entered its flight");

        let follower_key = key.clone();
        let (result_tx, result_rx) = std::sync::mpsc::channel();
        let follower = thread::spawn(move || {
            let result = single_flight(
                &follower_key,
                Instant::now(),
                Duration::from_secs(2),
                || Ok(()),
            );
            let _ = result_tx.send(result);
        });
        thread::sleep(Duration::from_millis(100));
        release_tx.send(()).expect("release leader");
        assert!(
            leader.join().is_err(),
            "the leader's panic must still propagate to its caller"
        );
        let follower_result = result_rx
            .recv_timeout(Duration::from_millis(800))
            .expect("a follower must not wait for a panicked leader");
        follower.join().expect("follower thread");
        assert_eq!(
            follower_result,
            Err(AgentError::Aborted),
            "followers receive a named error when the leader unwinds"
        );

        let ran = Arc::new(AtomicBool::new(false));
        let ran_in_flight = Arc::clone(&ran);
        let result = single_flight(&key, Instant::now(), Duration::from_secs(1), move || {
            ran_in_flight.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert!(
            ran.load(Ordering::SeqCst),
            "the aborted flight must be removed so the next caller can start"
        );
    }
}

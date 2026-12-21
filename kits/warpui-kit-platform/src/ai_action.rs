//! Shared one-key inline AI actions over Warp Agent's protocol-4 door.
//!
//! An inline action is an explicit user action that sends a bounded, labeled
//! prompt to Warp Agent's headless runtime and returns the final answer text.
//! The runner writes no Notes or Flow content; the calling app owns whatever it
//! does with the answer. Warp Agent stays the only AI engine and the only
//! owner of harness processes, models and run state.
//!
//! The blocking door session is intentionally std-only: callers run it on a
//! background executor thread, never on a UI thread. It needs no gpui, tokio or
//! new dependency. `ensure_started` is called only on this explicit action and
//! never launches the GUI.

use crate::agent::{self, AgentError, START_DEADLINE};
use crate::door;
use serde_json::{Value, json};
use std::fmt;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Appended once by the runner. Protocol 4 has no hard tool-free field, so
/// this is the same best-effort guard Station's wands use.
pub const NO_TOOLS_SUFFIX: &str = "\n\nThe input above is complete — do not use any tools; reply with the final answer text directly.";

/// The most the runner sends in one prompt, including [`NO_TOOLS_SUFFIX`].
pub const MAX_INLINE_PROMPT: usize = 64 * 1024;

/// The default whole-action deadline, including starting the headless host.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(150);

/// One app's identity for a piece of context. Identity only: never put prompt
/// text, selection text or answers in it. It is not logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextRef {
    Note { path: PathBuf },
    FlowRun { issue: PathBuf },
}

/// What the calling app will do with the answer. The runner itself writes no
/// app content; `ReadOnly` is an app-level promise, not a guarantee that
/// Agent's model executes no tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionEffect {
    ReadOnly,
    ReversibleWrite,
}

/// The app-owned descriptor for one inline action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub effect: ActionEffect,
}

/// Whether an action can be offered, without starting or probing a host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Ready,
    Unavailable(&'static str),
}

/// Passive install availability plus the app's own context check.
///
/// The check is deliberately only [`agent::companion_path`]: it reads the app
/// registry and checks the companion beside the registered GUI. It never opens
/// a socket and never starts a host. A live host without its companion is
/// treated as an incomplete install; an old or refusing door is reported when
/// the action is actually invoked.
#[must_use]
pub fn availability(context_ok: Result<(), &'static str>) -> Availability {
    availability_in(&crate::registry::file(), context_ok)
}

fn availability_in(registry_file: &Path, context_ok: Result<(), &'static str>) -> Availability {
    if let Err(reason) = context_ok {
        return Availability::Unavailable(reason);
    }
    match agent::companion_path_in(registry_file) {
        Ok(_) => Availability::Ready,
        Err(AgentError::MissingCompanion) => {
            Availability::Unavailable("Warp Agent is not installed")
        }
        Err(_) => Availability::Unavailable("Warp Agent's companion is unavailable"),
    }
}

/// One explicit inline action request. The app builds `body` with its
/// instruction and visibly labeled, bounded context; the runner appends
/// [`NO_TOOLS_SUFFIX`] once.
#[derive(Clone, Debug)]
pub struct InlineRequest {
    pub action: &'static ActionDescriptor,
    pub context: ContextRef,
    pub body: String,
    /// `None` generates a process-unique key. A caller-supplied key is reused
    /// across every retry and resubmit of this request.
    pub idempotency: Option<String>,
    /// `None` uses [`DEFAULT_TIMEOUT`]; the deadline includes starting the host.
    pub timeout: Option<Duration>,
}

/// The completed answer. `text` is returned verbatim; the app decides how to
/// apply it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineAnswer {
    pub context: ContextRef,
    pub run: String,
    pub text: String,
}

/// A cloneable cancellation signal. The runner checks it at poll and sleep
/// boundaries; canceling a started run sends `cancel {run}` and waits up to
/// the graceful-cancel window. No result may be applied after cancellation.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// One failed inline action. Display strings never include prompt, context or
/// answer content; the caller shows them as a named failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineError {
    /// Host resolution/start or a door identity failure.
    Agent(AgentError),
    /// The built body plus the no-tools suffix is over [`MAX_INLINE_PROMPT`].
    PromptTooLong { bytes: usize, max: usize },
    /// The door refused the command before a run existed (for example
    /// `disabled:`, `unknown:` or `invalid:`).
    Refused(String),
    /// The run reached failed/interrupted.
    Failed(String),
    /// The run completed without any answer text.
    EmptyAnswer,
    /// The harness asked for a permission or answer. Inline actions have no
    /// approval UI, so the runner cancels the run and reports this.
    NeedsAttention { run: String },
    /// The whole-action deadline expired.
    Timeout { waited: Duration },
    /// The caller canceled. No answer is returned.
    Cancelled,
    /// The door connection was lost or malformed.
    Transport(String),
}

impl fmt::Display for InlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl InlineError {
    /// A bounded user-facing sentence that never echoes a host-supplied
    /// failure detail. A buggy or hostile host could put prompt/context text
    /// in `Failed` or `Refused`; the UI shows this message instead.
    pub fn user_message(&self) -> String {
        match self {
            Self::Agent(error) => match error {
                crate::agent::AgentError::MissingCompanion => {
                    "Warp Agent's companion is missing; reinstall the suite.".to_owned()
                }
                crate::agent::AgentError::OldDoor {
                    version: Some(version),
                } => {
                    format!("Warp Agent speaks an old protocol ({version}); restart or update it.")
                }
                crate::agent::AgentError::OldDoor { version: None } => {
                    "Warp Agent's door did not identify as the current protocol-4 host.".to_owned()
                }
                crate::agent::AgentError::AuthRefused => {
                    "Warp Agent refused the local connection token.".to_owned()
                }
                crate::agent::AgentError::Timeout { .. } => {
                    "Warp Agent did not start in time.".to_owned()
                }
                crate::agent::AgentError::SpawnFailed { .. } => {
                    "Warp Agent's companion could not be started.".to_owned()
                }
                crate::agent::AgentError::Aborted => {
                    "Warp Agent's start attempt was aborted.".to_owned()
                }
            },
            Self::PromptTooLong { .. } => "The request is too long to send.".to_owned(),
            Self::Refused(reason) => {
                let reason = reason.trim_start();
                if reason.starts_with("disabled:") {
                    "Warp Agent has no enabled harness for this request.".to_owned()
                } else if reason.starts_with("invalid:") {
                    "Warp Agent rejected the request as invalid.".to_owned()
                } else if reason.starts_with("unavailable:") {
                    "Warp Agent is unavailable for this request.".to_owned()
                } else if reason.starts_with("unsupported:") {
                    "Warp Agent does not support this request.".to_owned()
                } else if reason.starts_with("gui-required:") {
                    "Warp Agent needs its GUI for this request.".to_owned()
                } else {
                    "Warp Agent refused the request.".to_owned()
                }
            }
            Self::Failed(_) => "Warp Agent could not finish the request.".to_owned(),
            Self::EmptyAnswer => "The model returned no text.".to_owned(),
            Self::NeedsAttention { run } => {
                format!("Agent needed a response; the request was canceled ({run}).")
            }
            Self::Timeout { waited } => format!(
                "The request timed out after {:.0} seconds.",
                waited.as_secs_f64()
            ),
            Self::Cancelled => "The request was canceled.".to_owned(),
            Self::Transport(_) => "Lost the connection to Warp Agent.".to_owned(),
        }
    }
}

impl std::error::Error for InlineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Agent(error) => Some(error),
            _ => None,
        }
    }
}

/// Run one explicit inline action against the active Warp Agent door.
///
/// This function blocks and must be called off a UI thread. It validates the
/// prompt before any I/O, starts the headless host if needed, sends protocol-4
/// `run-prompt` with `workspace: "general"` and `background: true`, and polls
/// `run` until the answer. It never launches the GUI and never logs prompt or
/// answer text.
///
/// # Errors
///
/// Returns the named [`InlineError`] for an oversized prompt, a missing/old or
/// refusing Agent, a refused/failed/empty run, a harness ask, a timeout, a
/// cancellation or a lost connection.
pub fn run(
    request: InlineRequest,
    on_progress: impl FnMut(&str),
    cancel: &CancelToken,
) -> Result<InlineAnswer, InlineError> {
    run_in(
        &crate::paths::app_dir("agent"),
        &crate::registry::file(),
        request,
        on_progress,
        cancel,
    )
}

/// [`run`] against an explicit endpoint directory and registry file.
///
/// This is the test seam: tests point it at a temporary `ipc.port`/`ipc.token`
/// and a fake protocol-4 door instead of the real `~/.warp`. Production callers
/// use [`run`].
///
/// # Errors
///
/// See [`run`].
pub fn run_in(
    agent_dir: &Path,
    registry_file: &Path,
    request: InlineRequest,
    mut on_progress: impl FnMut(&str),
    cancel: &CancelToken,
) -> Result<InlineAnswer, InlineError> {
    let started = Instant::now();
    let timeout = request.timeout.unwrap_or(DEFAULT_TIMEOUT).max(MIN_WAIT);
    let deadline = started + timeout;

    let bytes = request.body.len().saturating_add(NO_TOOLS_SUFFIX.len());
    if bytes > MAX_INLINE_PROMPT {
        return Err(InlineError::PromptTooLong {
            bytes,
            max: MAX_INLINE_PROMPT,
        });
    }
    let prompt = format!("{}{}", request.body, NO_TOOLS_SUFFIX);
    let idempotency = request
        .idempotency
        .clone()
        .unwrap_or_else(|| new_idempotency(request.action.id));
    let context = request.context;

    if cancel.is_cancelled() {
        return Err(InlineError::Cancelled);
    }

    let ensure_budget = remaining(deadline, started)?
        .min(START_DEADLINE)
        .max(MIN_WAIT);
    match agent::ensure_started_within(agent_dir, registry_file, ensure_budget) {
        Ok(()) => {}
        Err(AgentError::Timeout { .. }) if Instant::now() >= deadline => {
            return Err(InlineError::Timeout {
                waited: started.elapsed(),
            });
        }
        Err(error) => return Err(InlineError::Agent(error)),
    }
    if cancel.is_cancelled() {
        return Err(InlineError::Cancelled);
    }

    let mut conn: Option<DoorConnection> = None;
    let mut run_id: Option<String> = None;
    let mut last_progress: Option<String> = None;
    let mut next_poll = Instant::now();
    let mut needs_ensure = false;

    loop {
        if (cancel.is_cancelled() || Instant::now() >= deadline)
            && run_id.is_some()
            && conn.is_none()
            && let Ok(connection) = connect(
                agent_dir,
                Instant::now() + Duration::from_millis(500),
                started,
            )
        {
            conn = Some(connection);
        }
        if cancel.is_cancelled() {
            if let Some(id) = run_id.as_deref() {
                cancel_and_wait(conn.as_mut(), id, deadline, started);
            }
            return Err(InlineError::Cancelled);
        }
        if Instant::now() >= deadline {
            if let Some(id) = run_id.as_deref() {
                best_effort_cancel(conn.as_mut(), id, started);
            }
            return Err(InlineError::Timeout {
                waited: started.elapsed(),
            });
        }

        if conn.is_none() {
            if needs_ensure {
                let budget = remaining(deadline, started)?
                    .min(START_DEADLINE)
                    .max(MIN_WAIT);
                match agent::ensure_started_within(agent_dir, registry_file, budget) {
                    Ok(()) => needs_ensure = false,
                    Err(_) if Instant::now() >= deadline => {
                        return Err(InlineError::Timeout {
                            waited: started.elapsed(),
                        });
                    }
                    Err(error) => return Err(InlineError::Agent(error)),
                }
                if cancel.is_cancelled() {
                    return Err(InlineError::Cancelled);
                }
            }
            match connect(agent_dir, deadline, started) {
                Ok(connection) => {
                    conn = Some(connection);
                    next_poll = Instant::now();
                }
                Err(InlineError::Timeout { .. }) => {
                    return Err(InlineError::Timeout {
                        waited: started.elapsed(),
                    });
                }
                Err(InlineError::Agent(error)) => return Err(InlineError::Agent(error)),
                Err(InlineError::Transport(_)) => {
                    needs_ensure = true;
                    if !sleep_until(deadline, cancel, Instant::now() + RECONNECT_BACKOFF) {
                        continue;
                    }
                    continue;
                }
                Err(error) => return Err(error),
            }
        }

        if cancel.is_cancelled() {
            if let Some(id) = run_id.as_deref() {
                cancel_and_wait(conn.as_mut(), id, deadline, started);
            }
            return Err(InlineError::Cancelled);
        }

        if run_id.is_none() {
            let connection = conn.as_mut().expect("the connection was just ensured");
            let params = json!({
                "workspace": "general",
                "prompt": prompt,
                "background": true,
                "idempotency": idempotency,
            });
            match call(connection, door::cmd::RUN_PROMPT, params, deadline, started) {
                Ok(answer) => {
                    let id = answer
                        .get("run")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if id.is_empty() {
                        return Err(InlineError::Transport(
                            "Warp Agent did not return a durable run id".to_owned(),
                        ));
                    }
                    run_id = Some(id);
                    next_poll = Instant::now();
                }
                Err(InlineError::Refused(reason)) => return Err(InlineError::Refused(reason)),
                Err(InlineError::Agent(error)) => return Err(InlineError::Agent(error)),
                Err(InlineError::Timeout { .. }) => {
                    return Err(InlineError::Timeout {
                        waited: started.elapsed(),
                    });
                }
                Err(InlineError::Cancelled) => return Err(InlineError::Cancelled),
                Err(_) => {
                    conn = None;
                    needs_ensure = true;
                    if !sleep_until(deadline, cancel, Instant::now() + RECONNECT_BACKOFF) {
                        continue;
                    }
                    continue;
                }
            }
        }

        let Some(id) = run_id.clone() else {
            continue;
        };
        if Instant::now() >= next_poll {
            let connection = conn.as_mut().expect("the connection was ensured");
            match call(
                connection,
                door::cmd::RUN,
                json!({"run": id}),
                deadline,
                started,
            ) {
                Ok(snapshot) => {
                    if cancel.is_cancelled() {
                        cancel_and_wait(conn.as_mut(), &id, deadline, started);
                        return Err(InlineError::Cancelled);
                    }
                    if snapshot.get("run").and_then(Value::as_str) != Some(id.as_str()) {
                        return Err(InlineError::Transport(
                            "Warp Agent answered for a different run".to_owned(),
                        ));
                    }
                    if let Some(progress) = snapshot
                        .get("last_progress")
                        .and_then(Value::as_str)
                        .filter(|progress| !progress.is_empty())
                        && last_progress.as_deref() != Some(progress)
                    {
                        last_progress = Some(progress.to_owned());
                        on_progress(progress);
                    }
                    match snapshot.get("state").and_then(Value::as_str) {
                        Some("completed") => {
                            let text = snapshot
                                .get("result")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            if text.trim().is_empty() {
                                return Err(InlineError::EmptyAnswer);
                            }
                            return Ok(InlineAnswer {
                                context,
                                run: id,
                                text,
                            });
                        }
                        Some("failed") | Some("interrupted") => {
                            let reason = snapshot
                                .get("error")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|reason| !reason.is_empty())
                                .unwrap_or("the run did not complete")
                                .to_owned();
                            return Err(InlineError::Failed(reason));
                        }
                        Some("cancelled") => return Err(InlineError::Cancelled),
                        Some("waiting") => {
                            cancel_and_wait(conn.as_mut(), &id, deadline, started);
                            return Err(InlineError::NeedsAttention { run: id });
                        }
                        Some("queued" | "running") => {}
                        _ => {
                            return Err(InlineError::Transport(
                                "Warp Agent returned an unknown run state".to_owned(),
                            ));
                        }
                    }
                    next_poll = Instant::now() + POLL_INTERVAL;
                }
                Err(InlineError::Refused(reason)) if reason.starts_with("not-found:") => {
                    // The host no longer knows this durable id. Resubmit the
                    // exact request with the same idempotency key.
                    run_id = None;
                    next_poll = Instant::now();
                }
                Err(InlineError::Refused(reason)) => return Err(InlineError::Refused(reason)),
                Err(InlineError::Agent(error)) => return Err(InlineError::Agent(error)),
                Err(InlineError::Timeout { .. }) => {
                    best_effort_cancel(conn.as_mut(), &id, started);
                    return Err(InlineError::Timeout {
                        waited: started.elapsed(),
                    });
                }
                Err(InlineError::Cancelled) => return Err(InlineError::Cancelled),
                Err(_) => {
                    if cancel.is_cancelled() {
                        cancel_and_wait(conn.as_mut(), &id, deadline, started);
                        return Err(InlineError::Cancelled);
                    }
                    if Instant::now() >= deadline {
                        best_effort_cancel(conn.as_mut(), &id, started);
                        return Err(InlineError::Timeout {
                            waited: started.elapsed(),
                        });
                    }
                    conn = None;
                    needs_ensure = true;
                    if !sleep_until(deadline, cancel, Instant::now() + RECONNECT_BACKOFF) {
                        continue;
                    }
                    continue;
                }
            }
        }

        if !sleep_until(deadline, cancel, next_poll) {
            continue;
        }
    }
}

/// The host's app id expected in the protocol-4 ping.
const HOST_APP: &str = "warp-agent";
/// How long one poll's `run` answer may take before the connection is treated
/// as lost. A live door answers immediately; this only bounds cancellation and
/// reconnect latency.
const READ_SLICE: Duration = Duration::from_secs(2);
/// How long a connect attempt may take before a retry.
const CONNECT_SLICE: Duration = Duration::from_secs(5);
/// How long to wait after a lost connection before reconnecting.
const RECONNECT_BACKOFF: Duration = Duration::from_millis(100);
/// Poll cadence while a run is active.
#[cfg(test)]
const POLL_INTERVAL: Duration = Duration::from_millis(10);
#[cfg(not(test))]
const POLL_INTERVAL: Duration = Duration::from_millis(250);
/// How long a cancel request waits for the run to settle.
#[cfg(test)]
const CANCEL_GRACE: Duration = Duration::from_millis(80);
#[cfg(not(test))]
const CANCEL_GRACE: Duration = Duration::from_secs(5);
/// The longest one sleep slice may hold before re-checking cancel/deadline.
const SLEEP_SLICE: Duration = Duration::from_millis(25);
/// Unsolicited frames skipped while waiting for an answer with our id.
const MAX_SKIPPED_FRAMES: usize = 256;
/// Every timeout passed to std's socket or sleep APIs must be positive.
const MIN_WAIT: Duration = Duration::from_millis(1);

fn new_idempotency(action_id: &str) -> String {
    use std::sync::atomic::AtomicU64;

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = NEXT.fetch_add(1, Ordering::SeqCst);
    format!("warp-ai-{action_id}-{}-{nanos}-{seq}", std::process::id())
}

fn remaining(deadline: Instant, started: Instant) -> Result<Duration, InlineError> {
    let now = Instant::now();
    if now >= deadline {
        Err(InlineError::Timeout {
            waited: started.elapsed(),
        })
    } else {
        Ok(deadline - now)
    }
}

fn transport(message: impl Into<String>) -> InlineError {
    InlineError::Transport(message.into())
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// Sleep until `wake`, returning early when cancel or the deadline is seen.
/// Returns true when the full wait elapsed.
fn sleep_until(deadline: Instant, cancel: &CancelToken, wake: Instant) -> bool {
    let wake = wake.min(deadline);
    loop {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            return false;
        }
        let now = Instant::now();
        if now >= wake {
            return true;
        }
        let left = wake - now;
        std::thread::sleep(left.min(SLEEP_SLICE).max(MIN_WAIT));
    }
}

struct DoorConnection {
    reader: BufReader<TcpStream>,
    next_id: u64,
}

impl DoorConnection {
    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

fn connect(
    agent_dir: &Path,
    deadline: Instant,
    started: Instant,
) -> Result<DoorConnection, InlineError> {
    let Some((port, token)) = door::read_endpoint_in(agent_dir) else {
        return Err(transport("Warp Agent's door endpoint is not published"));
    };
    let timeout = remaining(deadline, started)?
        .min(CONNECT_SLICE)
        .max(MIN_WAIT);
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = TcpStream::connect_timeout(&address, timeout)
        .map_err(|error| transport(format!("connecting to Warp Agent failed: {error}")))?;
    let _ = stream.set_nodelay(true);
    let mut conn = DoorConnection {
        reader: BufReader::new(stream),
        next_id: 1,
    };

    write_frame(&mut conn, &json!({"auth": token}), deadline, started)?;
    let welcome = read_frame(&mut conn, deadline, started)?;
    if welcome.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(InlineError::Agent(AgentError::AuthRefused));
    }

    let id = conn.alloc_id();
    write_frame(
        &mut conn,
        &door::request_frame(id, door::cmd::PING, json!({})),
        deadline,
        started,
    )?;
    for _ in 0..MAX_SKIPPED_FRAMES {
        let frame = read_frame(&mut conn, deadline, started)?;
        if frame.get("id").and_then(Value::as_u64) != Some(id) {
            continue;
        }
        if frame.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(InlineError::Agent(AgentError::OldDoor { version: None }));
        }
        let version = frame
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|version| u32::try_from(version).ok());
        let app = frame.get("app").and_then(Value::as_str);
        if version == Some(door::PROTOCOL) && app == Some(HOST_APP) {
            return Ok(conn);
        }
        if version == Some(door::PROTOCOL) {
            return Err(InlineError::Agent(AgentError::OldDoor { version: None }));
        }
        return Err(InlineError::Agent(AgentError::OldDoor { version }));
    }
    Err(transport("Warp Agent sent no ping answer"))
}

fn read_frame(
    conn: &mut DoorConnection,
    deadline: Instant,
    started: Instant,
) -> Result<Value, InlineError> {
    let timeout = remaining(deadline, started)?.min(READ_SLICE).max(MIN_WAIT);
    conn.reader
        .get_mut()
        .set_read_timeout(Some(timeout))
        .map_err(|error| transport(format!("setting the door read timeout failed: {error}")))?;
    let mut line = String::new();
    let mut limited = (&mut conn.reader).take(door::MAX_LINE as u64 + 1);
    match limited.read_line(&mut line) {
        Ok(0) => Err(transport("Warp Agent closed the door connection")),
        Ok(_) if line.len() > door::MAX_LINE => {
            Err(transport("Warp Agent sent a frame larger than MAX_LINE"))
        }
        Ok(_) => serde_json::from_str(line.trim())
            .map_err(|error| transport(format!("Warp Agent sent an invalid frame: {error}"))),
        Err(error) if is_timeout(&error) => {
            if Instant::now() >= deadline {
                Err(InlineError::Timeout {
                    waited: started.elapsed(),
                })
            } else {
                Err(transport("timed out waiting for a Warp Agent answer"))
            }
        }
        Err(error) => Err(transport(format!(
            "reading from Warp Agent failed: {error}"
        ))),
    }
}

fn write_frame(
    conn: &mut DoorConnection,
    frame: &Value,
    deadline: Instant,
    started: Instant,
) -> Result<(), InlineError> {
    let timeout = remaining(deadline, started)?.min(READ_SLICE).max(MIN_WAIT);
    conn.reader
        .get_mut()
        .set_write_timeout(Some(timeout))
        .map_err(|error| transport(format!("setting the door write timeout failed: {error}")))?;
    let mut raw = serde_json::to_vec(frame)
        .map_err(|error| transport(format!("serializing a door frame failed: {error}")))?;
    raw.push(b'\n');
    let stream = conn.reader.get_mut();
    stream
        .write_all(&raw)
        .and_then(|()| stream.flush())
        .map_err(|error| transport(format!("writing to Warp Agent failed: {error}")))
}

/// One request/answer pair. Door `ok:false` answers become [`InlineError::Refused`]
/// so the caller can special-case `not-found:` on a `run` query.
fn call(
    conn: &mut DoorConnection,
    command: &str,
    params: Value,
    deadline: Instant,
    started: Instant,
) -> Result<Value, InlineError> {
    let id = conn.alloc_id();
    write_frame(
        conn,
        &door::request_frame(id, command, params),
        deadline,
        started,
    )?;
    for _ in 0..MAX_SKIPPED_FRAMES {
        let frame = read_frame(conn, deadline, started)?;
        if frame.get("id").and_then(Value::as_u64) != Some(id) {
            continue;
        }
        if frame.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(frame);
        }
        let error = frame
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown error")
            .to_owned();
        return Err(InlineError::Refused(error));
    }
    Err(transport("Warp Agent sent no answer for the request"))
}

fn best_effort_cancel(conn: Option<&mut DoorConnection>, run: &str, started: Instant) {
    let Some(connection) = conn else {
        return;
    };
    let id = connection.alloc_id();
    // The whole-action deadline has expired; only try to put the frame on the
    // wire. A response, if any, is irrelevant.
    let _ = write_frame(
        connection,
        &door::request_frame(id, door::cmd::CANCEL, json!({"run": run})),
        Instant::now() + Duration::from_millis(500),
        started,
    );
}

/// Cancel a run and wait, boundedly, for a terminal snapshot. The caller
/// decides what error to return; this function never returns a result from a
/// run that settled after the cancel.
fn cancel_and_wait(
    conn: Option<&mut DoorConnection>,
    run: &str,
    deadline: Instant,
    started: Instant,
) {
    let grace_deadline = (Instant::now() + CANCEL_GRACE).min(deadline);
    let Some(connection) = conn else {
        return;
    };
    let _ = call(
        connection,
        door::cmd::CANCEL,
        json!({"run": run}),
        grace_deadline,
        started,
    );
    while Instant::now() < grace_deadline {
        match call(
            connection,
            door::cmd::RUN,
            json!({"run": run}),
            grace_deadline,
            started,
        ) {
            Ok(snapshot) => {
                if matches!(
                    snapshot.get("state").and_then(Value::as_str),
                    Some("completed" | "failed" | "cancelled" | "interrupted")
                ) {
                    return;
                }
            }
            Err(_) => return,
        }
        sleep_until(
            grace_deadline,
            &CancelToken::new(),
            Instant::now() + SLEEP_SLICE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::BufReader;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};

    static ACTION: ActionDescriptor = ActionDescriptor {
        id: "test.rewrite",
        label: "Rewrite",
        effect: ActionEffect::ReversibleWrite,
    };

    fn context() -> ContextRef {
        ContextRef::Note {
            path: PathBuf::from("notes/example.md"),
        }
    }

    fn request(body: &str) -> InlineRequest {
        InlineRequest {
            action: &ACTION,
            context: context(),
            body: body.to_owned(),
            idempotency: None,
            timeout: None,
        }
    }

    // A fake door. Its script is a Vec of state answers for `run` queries. It
    // records every command/idempotency key for assertions.
    #[derive(Clone)]
    enum Mode {
        Complete(String),
        Fail(String),
        Empty,
        Waiting,
        RunningForever,
        Refuse(String),
        LoseSubmitThenComplete,
        NotFoundThenComplete,
        OldVersion(u32),
        HoldPoll,
    }

    struct FakeDoor {
        dir: tempfile::TempDir,
        registry: PathBuf,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
        commands: Arc<Mutex<Vec<Value>>>,
        idempotency: Arc<Mutex<Vec<String>>>,
    }

    impl FakeDoor {
        fn start(mode: Mode) -> Self {
            let dir = tempfile::tempdir().expect("temp agent dir");
            let token = "test-token".to_owned();
            std::fs::write(dir.path().join("ipc.port"), "0").ok();
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind fake door");
            let port = listener.local_addr().expect("fake address").port();
            std::fs::write(dir.path().join("ipc.port"), port.to_string()).expect("write port");
            std::fs::write(dir.path().join("ipc.token"), &token).expect("write token");
            let registry = dir.path().join("apps.json");
            // A live fake door needs no companion; still give ensure a valid
            // registry in case a reconnect path checks it.
            std::fs::write(&registry, "{\"schema_version\":1,\"apps\":{}}").expect("registry");

            let stop = Arc::new(AtomicBool::new(false));
            let commands = Arc::new(Mutex::new(Vec::new()));
            let idempotency = Arc::new(Mutex::new(Vec::new()));
            let not_found_once = Arc::new(AtomicBool::new(false));
            let lose_submit_once = Arc::new(AtomicBool::new(false));
            let stop_thread = Arc::clone(&stop);
            let handle_commands = Arc::clone(&commands);
            let handle_idempotency = Arc::clone(&idempotency);
            let handle_not_found = Arc::clone(&not_found_once);
            let handle_lose_submit = Arc::clone(&lose_submit_once);
            let token_thread = token.clone();
            let handle = thread::spawn(move || {
                listener
                    .set_nonblocking(true)
                    .expect("nonblocking fake door");
                while !stop_thread.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let mode = mode.clone();
                            let token = token_thread.clone();
                            let commands = Arc::clone(&handle_commands);
                            let idempotency = Arc::clone(&handle_idempotency);
                            let not_found_once = Arc::clone(&handle_not_found);
                            let lose_submit_once = Arc::clone(&handle_lose_submit);
                            thread::spawn(move || {
                                serve(
                                    stream,
                                    &token,
                                    mode,
                                    commands,
                                    idempotency,
                                    not_found_once,
                                    lose_submit_once,
                                );
                            });
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                dir,
                registry,
                stop,
                handle: Some(handle),
                commands,
                idempotency,
            }
        }

        fn agent_dir(&self) -> &Path {
            self.dir.path()
        }

        fn commands(&self) -> Vec<Value> {
            self.commands.lock().expect("commands").clone()
        }

        fn idempotency_keys(&self) -> Vec<String> {
            self.idempotency.lock().expect("idempotency").clone()
        }
    }

    impl Drop for FakeDoor {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn serve(
        stream: TcpStream,
        token: &str,
        mode: Mode,
        commands: Arc<Mutex<Vec<Value>>>,
        idempotency: Arc<Mutex<Vec<String>>>,
        not_found_once: Arc<AtomicBool>,
        lose_submit_once: Arc<AtomicBool>,
    ) {
        let _ = stream.set_nonblocking(false);
        let mut reader = BufReader::new(stream);
        let mut write = reader.get_ref().try_clone().expect("clone stream");
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let Ok(auth) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        if auth.get("auth").and_then(Value::as_str) != Some(token) {
            let _ = writeln!(write, "{}", json!({"ok": false, "error": "bad token"}));
            return;
        }
        let _ = writeln!(write, "{}", json!({"ok": true}));
        let mut next_run = 1u64;
        let mut runs: Vec<String> = Vec::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let Ok(frame) = serde_json::from_str::<Value>(line.trim()) else {
                return;
            };
            let id = frame.get("id").and_then(Value::as_u64).unwrap_or(0);
            let command = frame.get("cmd").and_then(Value::as_str).unwrap_or("");
            commands.lock().expect("commands").push(json!({
                "cmd": command,
                "idempotency": frame.get("idempotency"),
                "prompt": frame.get("prompt"),
            }));
            let reply = match command {
                "ping" => {
                    let version = match mode {
                        Mode::OldVersion(version) => version,
                        _ => door::PROTOCOL,
                    };
                    json!({"id": id, "ok": true, "version": version, "app": HOST_APP})
                }
                "run-prompt" => {
                    if let Some(key) = frame.get("idempotency").and_then(Value::as_str) {
                        idempotency
                            .lock()
                            .expect("idempotency")
                            .push(key.to_owned());
                    }
                    match &mode {
                        Mode::Refuse(error) => json!({"id": id, "ok": false, "error": error}),
                        Mode::LoseSubmitThenComplete => {
                            // Lose the first submit's answer by closing this
                            // connection; the retry on a new connection sees
                            // the run.
                            let run = format!("run-{}", next_run);
                            runs.push(run);
                            if !lose_submit_once.swap(true, Ordering::SeqCst) {
                                // Close without answering the first submit.
                                return;
                            }
                            let run = runs.last().cloned().unwrap_or_default();
                            json!({"id": id, "ok": true, "run": run, "state": "queued"})
                        }
                        _ => {
                            let run = format!("run-{}", next_run);
                            next_run += 1;
                            runs.push(run.clone());
                            json!({"id": id, "ok": true, "run": run, "state": "queued"})
                        }
                    }
                }
                "run" => {
                    let run = frame.get("run").and_then(Value::as_str).unwrap_or("");
                    if matches!(mode, Mode::HoldPoll) {
                        // Hold the poll answer long enough for the caller to
                        // cancel while it is in flight.
                        std::thread::sleep(Duration::from_millis(300));
                    }
                    let first_not_found = mode_is_not_found(&mode)
                        && runs.last().is_some_and(|key| key == run)
                        && !not_found_once.swap(true, Ordering::SeqCst);
                    if first_not_found {
                        json!({"id": id, "ok": false, "error": "not-found: run"})
                    } else {
                        run_snapshot(id, run, &mode)
                    }
                }
                "cancel" => {
                    let run = frame.get("run").and_then(Value::as_str).unwrap_or("");
                    json!({"id": id, "ok": true, "run": run, "state": "cancelled"})
                }
                _ => json!({"id": id, "ok": false, "error": "unknown: command"}),
            };
            if writeln!(write, "{}", reply).is_err() {
                return;
            }
        }
    }

    fn mode_is_not_found(mode: &Mode) -> bool {
        matches!(mode, Mode::NotFoundThenComplete)
    }

    fn run_snapshot(id: u64, run: &str, mode: &Mode) -> Value {
        match mode {
            Mode::Complete(text) => {
                json!({"id": id, "ok": true, "run": run, "state": "completed", "result": text})
            }
            Mode::Fail(error) => {
                json!({"id": id, "ok": true, "run": run, "state": "failed", "error": error})
            }
            Mode::Empty => {
                json!({"id": id, "ok": true, "run": run, "state": "completed", "result": ""})
            }
            Mode::Waiting => {
                json!({"id": id, "ok": true, "run": run, "state": "waiting"})
            }
            Mode::RunningForever => {
                json!({"id": id, "ok": true, "run": run, "state": "running"})
            }
            Mode::Refuse(_)
            | Mode::LoseSubmitThenComplete
            | Mode::NotFoundThenComplete
            | Mode::OldVersion(_)
            | Mode::HoldPoll => {
                json!({"id": id, "ok": true, "run": run, "state": "completed", "result": "ok"})
            }
        }
    }

    fn run_with(
        mode: Mode,
        request: InlineRequest,
        cancel: CancelToken,
    ) -> Result<InlineAnswer, InlineError> {
        let door = FakeDoor::start(mode);
        let answer = run_in(door.agent_dir(), &door.registry, request, |_| {}, &cancel);
        // Keep the door alive until the run finishes; Drop stops it.
        drop(door);
        answer
    }

    #[test]
    fn availability_checks_context_then_install() {
        assert_eq!(
            availability(Err("select text first")),
            Availability::Unavailable("select text first")
        );
        // A real registry is not required for the context-only path.
    }

    #[test]
    fn a_prompt_over_the_limit_is_rejected_before_io() {
        let body = "x".repeat(MAX_INLINE_PROMPT);
        let error = run_with(
            Mode::Complete("unused".to_owned()),
            request(&body),
            CancelToken::new(),
        )
        .expect_err("the oversized prompt must fail");
        assert!(
            matches!(error, InlineError::PromptTooLong { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn a_completed_run_returns_the_answer_verbatim() {
        let answer = run_with(
            Mode::Complete("  rewritten  ".to_owned()),
            request("rewrite me"),
            CancelToken::new(),
        )
        .expect("completed run");
        assert_eq!(answer.text, "  rewritten  ");
        assert_eq!(answer.context, context());
        assert!(answer.run.starts_with("run-"));
    }

    #[test]
    fn empty_failed_waiting_and_refused_runs_are_named() {
        assert_eq!(
            run_with(Mode::Empty, request("x"), CancelToken::new()),
            Err(InlineError::EmptyAnswer)
        );
        match run_with(
            Mode::Fail("gate failed".to_owned()),
            request("x"),
            CancelToken::new(),
        ) {
            Err(InlineError::Failed(reason)) => assert_eq!(reason, "gate failed"),
            other => panic!("unexpected: {other:?}"),
        }
        match run_with(Mode::Waiting, request("x"), CancelToken::new()) {
            Err(InlineError::NeedsAttention { run }) => assert!(run.starts_with("run-")),
            other => panic!("unexpected: {other:?}"),
        }
        assert!(matches!(
            run_with(Mode::Refuse("disabled: no harness".to_owned()), request("x"), CancelToken::new()),
            Err(InlineError::Refused(reason)) if reason == "disabled: no harness"
        ));
    }

    #[test]
    fn user_messages_never_echo_host_details() {
        let errors = [
            InlineError::Agent(crate::agent::AgentError::SpawnFailed {
                path: "secret-path".into(),
                message: "secret prompt text".to_owned(),
            }),
            InlineError::Failed("secret answer text".to_owned()),
            InlineError::Refused("secret context text".to_owned()),
            InlineError::Transport("secret path text".to_owned()),
        ];
        for error in errors {
            let message = error.user_message();
            assert!(!message.contains("secret"), "{message}");
            assert!(!message.is_empty());
            let displayed = error.to_string();
            assert!(!displayed.contains("secret"), "{displayed}");
            assert_eq!(displayed, message);
        }
        assert!(
            InlineError::Agent(crate::agent::AgentError::OldDoor { version: Some(3) })
                .user_message()
                .contains("protocol")
        );
        assert!(
            InlineError::Refused("disabled: no harness".to_owned())
                .user_message()
                .contains("harness")
        );
    }

    #[test]
    fn cancel_before_start_returns_cancelled_without_io() {
        let token = CancelToken::new();
        token.cancel();
        let door = FakeDoor::start(Mode::Complete("unused".to_owned()));
        let error = run_in(
            door.agent_dir(),
            &door.registry,
            request("x"),
            |_| {},
            &token,
        )
        .expect_err("cancel must win");
        assert_eq!(error, InlineError::Cancelled);
    }

    #[test]
    fn cancel_during_a_run_returns_cancelled_and_never_the_result() {
        let door = FakeDoor::start(Mode::RunningForever);
        let token = CancelToken::new();
        let cancel = token.clone();
        let agent_dir = door.agent_dir().to_path_buf();
        let registry = door.registry.clone();
        let handle =
            thread::spawn(move || run_in(&agent_dir, &registry, request("x"), |_| {}, &cancel));
        // Wait until the runner has actually submitted, then cancel.
        let submitted = (0..200).any(|_| {
            if door
                .commands()
                .iter()
                .any(|command| command.get("cmd").and_then(Value::as_str) == Some("run-prompt"))
            {
                true
            } else {
                thread::sleep(Duration::from_millis(5));
                false
            }
        });
        assert!(submitted, "the runner submitted the prompt");
        token.cancel();
        let outcome = handle.join().expect("runner thread");
        assert_eq!(outcome, Err(InlineError::Cancelled));
        assert!(
            door.commands()
                .iter()
                .any(|command| command.get("cmd").and_then(Value::as_str) == Some("cancel")),
            "the runner sends cancel"
        );
    }

    #[test]
    fn cancel_during_an_in_flight_poll_never_returns_the_result() {
        let door = FakeDoor::start(Mode::HoldPoll);
        let token = CancelToken::new();
        let cancel = token.clone();
        let agent_dir = door.agent_dir().to_path_buf();
        let registry = door.registry.clone();
        let handle =
            thread::spawn(move || run_in(&agent_dir, &registry, request("x"), |_| {}, &cancel));
        let polling = (0..200).any(|_| {
            if door
                .commands()
                .iter()
                .any(|command| command.get("cmd").and_then(Value::as_str) == Some("run"))
            {
                true
            } else {
                thread::sleep(Duration::from_millis(5));
                false
            }
        });
        assert!(polling, "the runner started polling the run");
        token.cancel();
        let outcome = handle.join().expect("runner thread");
        assert_eq!(
            outcome,
            Err(InlineError::Cancelled),
            "a cancel during the poll answer wins over a completed snapshot"
        );
    }

    #[test]
    fn a_lost_submit_answer_resubmits_the_same_idempotency_key() {
        let door = FakeDoor::start(Mode::LoseSubmitThenComplete);
        let answer = run_in(
            door.agent_dir(),
            &door.registry,
            request("x"),
            |_| {},
            &CancelToken::new(),
        )
        .expect("the resubmit should complete");
        assert_eq!(answer.text, "ok");
        let keys = door.idempotency_keys();
        assert!(keys.len() >= 2, "submit happened more than once");
        assert!(
            keys.iter().all(|key| key == &keys[0]),
            "the same key is reused"
        );
    }

    #[test]
    fn a_not_found_run_resubmits_the_same_idempotency_key() {
        let door = FakeDoor::start(Mode::NotFoundThenComplete);
        let answer = run_in(
            door.agent_dir(),
            &door.registry,
            request("x"),
            |_| {},
            &CancelToken::new(),
        )
        .expect("the resubmit should complete");
        assert_eq!(answer.text, "ok");
        let keys = door.idempotency_keys();
        assert!(keys.len() >= 2, "submit happened more than once");
        assert!(
            keys.iter().all(|key| key == &keys[0]),
            "the same key is reused"
        );
    }

    #[test]
    fn an_old_door_is_refused_by_the_handshake() {
        let door = FakeDoor::start(Mode::OldVersion(3));
        let error = run_in(
            door.agent_dir(),
            &door.registry,
            request("x"),
            |_| {},
            &CancelToken::new(),
        )
        .expect_err("an old door must fail");
        assert!(
            matches!(
                error,
                InlineError::Agent(AgentError::OldDoor { version: Some(3) })
            ),
            "{error:?}"
        );
    }

    #[test]
    fn no_tools_suffix_is_appended_once_and_the_prompt_is_not_logged() {
        let door = FakeDoor::start(Mode::Complete("ok".to_owned()));
        let answer = run_in(
            door.agent_dir(),
            &door.registry,
            request("just this"),
            |_| {},
            &CancelToken::new(),
        )
        .expect("completed");
        assert_eq!(answer.text, "ok");
        let commands = door.commands();
        let submit = commands
            .iter()
            .find(|command| command.get("cmd").and_then(Value::as_str) == Some("run-prompt"))
            .expect("run-prompt");
        let prompt = submit
            .get("prompt")
            .and_then(Value::as_str)
            .expect("prompt recorded");
        assert!(prompt.starts_with("just this"));
        assert_eq!(
            prompt.matches("do not use any tools").count(),
            1,
            "the suffix is appended exactly once"
        );
    }

    #[test]
    fn timeout_is_reported_and_the_run_is_asked_to_cancel() {
        let door = FakeDoor::start(Mode::RunningForever);
        let mut prompt = request("x");
        prompt.timeout = Some(Duration::from_millis(500));
        let error = run_in(
            door.agent_dir(),
            &door.registry,
            prompt,
            |_| {},
            &CancelToken::new(),
        )
        .expect_err("the action must time out");
        assert!(matches!(error, InlineError::Timeout { .. }), "{error:?}");
        let cancelled = (0..100).any(|_| {
            if door
                .commands()
                .iter()
                .any(|command| command.get("cmd").and_then(Value::as_str) == Some("cancel"))
            {
                true
            } else {
                thread::sleep(Duration::from_millis(5));
                false
            }
        });
        assert!(
            cancelled,
            "a timed-out action makes a best-effort cancel: {:?}",
            door.commands()
        );
    }

    #[test]
    fn install_availability_reads_the_registry_and_companion() {
        use crate::registry::{self, AppsFile};

        let root = tempfile::tempdir().expect("temp registry");
        let bin = root.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin dir");
        let gui = bin.join(crate::sibling::exe_name(HOST_APP));
        let companion = bin.join(crate::sibling::exe_name("warp-agent-cli"));
        std::fs::write(&gui, "").expect("gui file");
        std::fs::write(&companion, "").expect("companion file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for path in [&gui, &companion] {
                let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
                permissions.set_mode(0o755);
                std::fs::set_permissions(path, permissions).expect("chmod");
            }
        }
        let registry = root.path().join("apps.json");
        let mut apps = AppsFile::default();
        apps.set(HOST_APP, &gui);
        registry::write_at(&registry, &apps).expect("write apps.json");
        assert_eq!(availability_in(&registry, Ok(())), Availability::Ready);
        std::fs::remove_file(&companion).expect("remove companion");
        assert!(matches!(
            availability_in(&registry, Ok(())),
            Availability::Unavailable(_)
        ));
    }
}

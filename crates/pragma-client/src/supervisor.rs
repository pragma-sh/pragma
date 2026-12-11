//! When a native client may start, wait for, or replace the managed server.
//!
//! Replacing `pragma-server` kills every terminal and agent the user has open,
//! so this module is the only place a client does it, and it does so only on
//! positive evidence:
//!
//! - **Stale.** The server sent a hello this client decoded, and that hello
//!   names another protocol, or another build of a bundled release. This is
//!   the routine replacement, after a desktop update.
//! - **Unresponsive for a long time.** The server whose pid is recorded in this
//!   channel's lock has not greeted a single connection for
//!   [`Timing::unresponsive_grace`]. This is the last resort for a wedged
//!   accept loop. A server that hangs up — before its hello or after it — is
//!   never replaced for it: its accept loop is alive, and that is a listener it
//!   repairs in place (`pragma-server`'s `listener` module). The client cannot
//!   judge that better than the server can.
//!
//! Anything else is transient and gets bounded retry with backoff, then a
//! typed [`ServerUnavailable`]. That includes a hello that timed out (a busy,
//! swapping, or just-woken machine), a connection closed before or after its
//! hello (a listener being replaced), and a refused connection while the lock
//! holder is alive (a full backlog, or a server still starting).
//!
//! Every replacement:
//!
//! - targets only the pid this channel's lock names, re-checked as a running
//!   `pragma-server` just before the kill. A process is never found by name.
//!   That would also kill the servers of other channels (the dev app and the
//!   installed app each have their own) and of other users.
//! - is rate-limited to one per [`Timing::replace_interval`] per channel per
//!   client process. A flapping condition therefore cannot kill a server every
//!   few seconds. An explicit restart is exempt.
//! - is appended, with a timestamp and the reason, to the server log. Without
//!   that, a lost session leaves nothing behind to explain it.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pragma_constants::CONSTANTS;
use pragma_platform::ipc::{self, LocalStream};
use pragma_platform::process;
use pragma_protocol::{executable_build_id, read_json_frame, HelloFrame, ServerFrame};
use thiserror::Error;

use crate::{
    configure_stream, hello_is_current, is_hang_up, sidecar_executable, spawn_wait, ClientEndpoint,
    ClientError, ClientResult, LocalServerConfig, PragmaClient,
};

/// How long a server gets to send its hello on a fresh connection.
const HELLO_TIMEOUT: Duration = Duration::from_secs(2);
/// First pause between attempts; it doubles up to [`RETRY_MAX`].
const RETRY_INITIAL: Duration = Duration::from_millis(100);
/// Longest pause between two attempts.
const RETRY_MAX: Duration = Duration::from_secs(1);
/// How long a request keeps being resent to a server that greets and then
/// hangs up. The server replaces a broken listener after three aborted accepts
/// within a second plus a one-second cooldown, so this is several times longer.
const HANG_UP_WINDOW: Duration = Duration::from_secs(8);
/// How long one connect keeps retrying a server that is running but not greeting.
const UNRESPONSIVE_WAIT: Duration = Duration::from_secs(10);
/// How long a server must have greeted nothing before it may be replaced.
const UNRESPONSIVE_GRACE: Duration = Duration::from_secs(30);
/// Failed attempts, within [`UNRESPONSIVE_GRACE`], that replacement also needs.
const UNRESPONSIVE_MIN_PROBES: u32 = 3;
/// Minimum spacing of two automatic replacements for one channel.
const REPLACE_INTERVAL: Duration = Duration::from_mins(10);
/// How long a killed server gets to exit and release its lock.
const EXIT_WAIT: Duration = Duration::from_secs(3);
/// Pause between two checks that a killed server has exited.
const EXIT_POLL: Duration = Duration::from_millis(50);
/// Minimum spacing of two "still hanging up" log lines for one channel.
const HANG_UP_REPORT_INTERVAL: Duration = Duration::from_mins(1);

/// Why a managed server could not be used, while it was left running.
///
/// Carried as the source of a [`ClientError::Io`], so existing exhaustive
/// matches on [`ClientError`] keep compiling. Read it with
/// [`ClientError::server_unavailable`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ServerUnavailable {
    /// The server is running but has not greeted a connection in time.
    #[error("pragma-server is running but did not answer within {waited:?} ({detail}); it was left running")]
    Unresponsive {
        /// How long this call waited.
        waited: Duration,
        /// What the last attempt saw.
        detail: String,
    },
    /// The server speaks another protocol and was not replaced.
    #[error("pragma-server speaks protocol {found}, but this client needs {expected}; it was not replaced: {reason}")]
    Incompatible {
        /// Protocol the server advertised.
        found: String,
        /// Protocol this client speaks.
        expected: String,
        /// Why it was left running.
        reason: String,
    },
}

impl From<ServerUnavailable> for ClientError {
    fn from(error: ServerUnavailable) -> Self {
        let kind = match error {
            ServerUnavailable::Unresponsive { .. } => std::io::ErrorKind::TimedOut,
            ServerUnavailable::Incompatible { .. } => std::io::ErrorKind::InvalidData,
        };
        Self::Io(std::io::Error::new(kind, error))
    }
}

impl ClientError {
    /// The reason a server could not be used, when this error means it was
    /// left running rather than replaced.
    #[must_use]
    pub fn server_unavailable(&self) -> Option<&ServerUnavailable> {
        let (Self::Io(error) | Self::Protocol(pragma_protocol::ProtocolError::Io(error))) = self
        else {
            return None;
        };
        error.get_ref()?.downcast_ref()
    }
}

/// The waits and limits [`PragmaClient`] supervises its server with.
///
/// Fixed in production; tests shorten them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    pub(crate) hello_timeout: Duration,
    pub(crate) retry_initial: Duration,
    pub(crate) retry_max: Duration,
    pub(crate) hang_up_window: Duration,
    pub(crate) unresponsive_wait: Duration,
    pub(crate) unresponsive_grace: Duration,
    pub(crate) unresponsive_min_probes: u32,
    pub(crate) replace_interval: Duration,
    pub(crate) exit_wait: Duration,
    /// How long a spawned release server gets to start accepting connections.
    pub(crate) spawn_wait: Duration,
    /// The same for a debug server, which `cargo run` may compile first.
    pub(crate) debug_spawn_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            hello_timeout: HELLO_TIMEOUT,
            retry_initial: RETRY_INITIAL,
            retry_max: RETRY_MAX,
            hang_up_window: HANG_UP_WINDOW,
            unresponsive_wait: UNRESPONSIVE_WAIT,
            unresponsive_grace: UNRESPONSIVE_GRACE,
            unresponsive_min_probes: UNRESPONSIVE_MIN_PROBES,
            replace_interval: REPLACE_INTERVAL,
            exit_wait: EXIT_WAIT,
            spawn_wait: spawn_wait(false),
            debug_spawn_wait: spawn_wait(true),
        }
    }
}

/// The operating-system side of supervising a server, behind a seam so tests
/// never inspect, kill, or start a real process.
pub(crate) trait ServerHost: Send + Sync {
    /// Whether `pid` is alive and still a `pragma-server` (pids get recycled).
    fn is_server(&self, pid: u32) -> bool;
    /// The server started for `config`, identified by the channel and data
    /// directory its launcher gave it. Only consulted when the lock file
    /// cannot be read: Windows file locks are mandatory, so the running
    /// server's own lock keeps every other process from reading its pid.
    fn find_server(&self, config: &LocalServerConfig) -> Option<u32>;
    /// Kills `pid` and everything it spawned.
    fn kill_tree(&self, pid: u32);
    /// Starts a detached server for `client`.
    fn spawn(&self, client: &PragmaClient) -> ClientResult<()>;
    /// Build id of the `pragma-server` beside this binary as it is on disk now.
    fn bundled_build_on_disk(&self) -> Option<String>;
}

/// The real [`ServerHost`].
pub(crate) struct OsServerHost;

impl ServerHost for OsServerHost {
    fn is_server(&self, pid: u32) -> bool {
        process::is_running(pid, "pragma-server") || process::is_running(pid, "pragma-daemon")
    }

    fn find_server(&self, config: &LocalServerConfig) -> Option<u32> {
        let identity = [
            ("PRAGMA_SERVER_CHANNEL", OsStr::new(&config.channel)),
            ("PRAGMA_APP_DATA_DIR", config.app_data_dir.as_os_str()),
        ];
        match process::find_by_environment("pragma-server", &identity).as_slice() {
            [pid] => Some(*pid),
            // None, or more than one claiming the same identity: nothing
            // here is certain enough to kill.
            _ => None,
        }
    }

    fn kill_tree(&self, pid: u32) {
        let _ = process::kill_process_tree(pid);
    }

    fn spawn(&self, client: &PragmaClient) -> ClientResult<()> {
        client.spawn_server()
    }

    fn bundled_build_on_disk(&self) -> Option<String> {
        executable_build_id(&sidecar_executable("pragma-server")).ok()
    }
}

/// What one connection attempt found at the socket.
pub(crate) enum Probe {
    /// A server this client keeps, positioned after its hello.
    Current(LocalStream),
    /// A decoded hello from a server this client would replace.
    Stale {
        stream: LocalStream,
        hello: HelloFrame,
    },
    /// Nothing accepted the connection.
    Absent,
    /// Something accepted the connection but sent no usable hello: a timeout,
    /// or a frame that is not a hello.
    Silent(String),
    /// The connection was closed before its hello. A live server does this
    /// when its listener aborts the accept, so its accept loop is running.
    HungUp(String),
}

/// Why one connect attempt failed, kept to report when the call gives up.
enum Failure {
    NotReachable,
    Unresponsive(String),
}

impl Failure {
    fn into_error(self, waited: Duration) -> ClientError {
        match self {
            Self::NotReachable => {
                ClientError::Server("server did not become reachable".to_string())
            }
            Self::Unresponsive(detail) => ServerUnavailable::Unresponsive { waited, detail }.into(),
        }
    }
}

/// Who asked for a replacement.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Replace {
    /// The client decided on its own; rate-limited.
    Automatic,
    /// The user asked for a restart; not rate-limited.
    Requested,
}

/// Supervision state of one channel, shared by every client in this process.
#[derive(Default)]
struct ChannelState {
    /// Since when the lock holder has failed to greet.
    unresponsive: Option<Unresponsive>,
    /// When this process last replaced the channel's server.
    last_replaced: Option<Instant>,
    /// When this process last started a server, which may still be starting.
    spawned_at: Option<Instant>,
    /// A build id accepted although it is not the one hashed at start-up,
    /// because the bundled binary on disk has since become that build.
    accepted_build: Option<String>,
    /// When a server that keeps hanging up was last reported to the log.
    hang_up_reported: Option<Instant>,
}

struct Unresponsive {
    pid: u32,
    since: Instant,
    probes: u32,
}

/// Hang-ups seen while sending one request; see
/// [`PragmaClient::recover_from_hang_up`].
#[derive(Default)]
pub(crate) struct HangUps {
    first: Option<Instant>,
    delay: Duration,
}

impl PragmaClient {
    /// Runs `f` on this channel's supervision state.
    fn channel_state<T>(&self, f: impl FnOnce(&mut ChannelState) -> T) -> T {
        static STATES: OnceLock<Mutex<HashMap<PathBuf, ChannelState>>> = OnceLock::new();
        let mut states = STATES
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        f(states.entry(self.lock_path()).or_default())
    }

    /// How long a freshly spawned server gets to start accepting connections.
    fn spawn_wait(&self) -> Duration {
        match &self.endpoint {
            ClientEndpoint::ManagedLocal(config) if config.debug => self.timing.debug_spawn_wait,
            ClientEndpoint::ManagedLocal(_) | ClientEndpoint::Socket(_) => self.timing.spawn_wait,
        }
    }

    /// Connects once and reads the hello, without acting on the result.
    pub(crate) fn probe(&self) -> Probe {
        let Ok(mut stream) = ipc::connect(&self.socket_path()) else {
            return Probe::Absent;
        };
        let configured = configure_stream(&stream).and_then(|()| {
            ipc::set_read_timeout(&stream, Some(self.timing.hello_timeout))
                .map_err(ClientError::from)
        });
        if let Err(error) = configured {
            return Probe::Silent(error.to_string());
        }
        match read_json_frame::<ServerFrame>(&mut stream) {
            Ok(ServerFrame::Hello(hello)) if self.keeps(&hello) => {
                match configure_stream(&stream) {
                    Ok(()) => Probe::Current(stream),
                    Err(error) => Probe::Silent(error.to_string()),
                }
            }
            Ok(ServerFrame::Hello(hello)) => Probe::Stale { stream, hello },
            Ok(_) => Probe::Silent("the first frame was not a hello".to_string()),
            Err(error) => {
                let error = ClientError::from(error);
                if is_hang_up(&error) {
                    Probe::HungUp(error.to_string())
                } else {
                    Probe::Silent(error.to_string())
                }
            }
        }
    }

    /// Whether a hello is from a server this client keeps using.
    fn keeps(&self, hello: &HelloFrame) -> bool {
        let protocol = &CONSTANTS.daemon.protocol_version;
        hello_is_current(hello, protocol, self.expected_build_id())
            || (hello.protocol_version == *protocol
                && hello.build_id.is_some()
                && self.channel_state(|state| state.accepted_build == hello.build_id))
    }

    /// Connects to this client's managed server, starting one when none is
    /// running and replacing one only as this module's rules allow.
    pub(crate) fn connect_managed(&self) -> ClientResult<LocalStream> {
        let started = Instant::now();
        // The call's hard limit. Waiting for a server to start moves the
        // deadline below, but never past this: a server that keeps dying
        // before it listens must still end the call, so the terminal can
        // offer a retry instead of hanging.
        let limit = started + self.timing.unresponsive_wait + self.spawn_wait();
        let extend = |deadline: Instant, until: Instant| deadline.max(until).min(limit);
        let mut deadline = started + self.timing.unresponsive_wait;
        let mut backoff = self.timing.retry_initial;
        loop {
            let failure = match self.probe() {
                Probe::Current(stream) => {
                    self.channel_state(|state| state.unresponsive = None);
                    return Ok(stream);
                }
                Probe::Stale { stream, hello } => {
                    if let Some(stream) = self.on_stale(stream, &hello)? {
                        return Ok(stream);
                    }
                    // Replaced: the next attempt finds the socket empty and
                    // starts the successor.
                    deadline = extend(deadline, Instant::now() + self.spawn_wait());
                    continue;
                }
                Probe::Absent => {
                    if let Some(pid) = self.running_server_pid() {
                        self.on_unresponsive(pid, "it is running but refused the connection")?
                    } else {
                        self.channel_state(|state| state.unresponsive = None);
                        // Anchored to when that server was spawned, not to
                        // now: waiting on a start already underway must not
                        // keep moving the deadline.
                        if let Some(spawned_at) = self.start_if_absent()? {
                            deadline = extend(deadline, spawned_at + self.spawn_wait());
                        }
                        Some(Failure::NotReachable)
                    }
                }
                Probe::Silent(detail) => match self.running_server_pid() {
                    Some(pid) => self.on_unresponsive(pid, &detail)?,
                    // Something answered that is not this channel's lock
                    // holder, or whose pid cannot be read: never ours to kill.
                    None => Some(Failure::Unresponsive(detail)),
                },
                // Its accept loop is alive and replacing a broken listener;
                // that never counts toward replacing the server.
                Probe::HungUp(detail) => {
                    self.channel_state(|state| state.unresponsive = None);
                    Some(Failure::Unresponsive(detail))
                }
            };
            let Some(failure) = failure else {
                deadline = extend(deadline, Instant::now() + self.spawn_wait());
                continue;
            };
            let now = Instant::now();
            if now >= deadline {
                return Err(failure.into_error(started.elapsed()));
            }
            thread::sleep(backoff.min(deadline - now));
            backoff = backoff.saturating_mul(2).min(self.timing.retry_max);
        }
    }

    /// Handles a decoded hello from a server this client would not keep.
    ///
    /// Returns the stream when the server is kept after all, or `None` once it
    /// has been replaced.
    fn on_stale(
        &self,
        stream: LocalStream,
        hello: &HelloFrame,
    ) -> ClientResult<Option<LocalStream>> {
        let expected = &CONSTANTS.daemon.protocol_version;
        let compatible = hello.protocol_version == *expected;
        let _guard = self.launch_lock.lock()?;
        let refusal = match self.running_server_pid() {
            None => format!(
                "no running pragma-server is recorded in {}",
                self.lock_path().display()
            ),
            Some(pid) => match self.check_replace(pid, Replace::Automatic) {
                Err(refusal) => refusal,
                Ok(()) if compatible && self.bundled_build_became(hello) => {
                    return keep(stream);
                }
                Ok(()) => {
                    let reason = stale_reason(hello, expected, self.expected_build_id());
                    match self.replace_server(pid, &reason, Replace::Automatic) {
                        Ok(()) => return Ok(None),
                        Err(refusal) => refusal,
                    }
                }
            },
        };
        if compatible {
            // Another build of the same protocol still serves correctly.
            return keep(stream);
        }
        Err(ServerUnavailable::Incompatible {
            found: hello.protocol_version.clone(),
            expected: expected.clone(),
            reason: refusal,
        }
        .into())
    }

    /// Whether the bundled server on disk is now the build `hello` names.
    ///
    /// The build this client expects was hashed when it started. If the app
    /// was updated in place since, a server it spawned runs the new binary,
    /// and replacing that would only start the same binary again — forever.
    fn bundled_build_became(&self, hello: &HelloFrame) -> bool {
        let Some(build) = &hello.build_id else {
            return false;
        };
        if self.host.bundled_build_on_disk().as_ref() != Some(build) {
            return false;
        }
        self.channel_state(|state| state.accepted_build = Some(build.clone()));
        true
    }

    /// Records a failed attempt against the running lock holder `pid`, and
    /// replaces it once it has been unresponsive past the grace period.
    ///
    /// Returns `None` once it has been replaced.
    fn on_unresponsive(&self, pid: u32, detail: &str) -> ClientResult<Option<Failure>> {
        let (since, probes) = self.channel_state(|state| {
            let entry = match &mut state.unresponsive {
                Some(entry) if entry.pid == pid => entry,
                slot => slot.insert(Unresponsive {
                    pid,
                    since: Instant::now(),
                    probes: 0,
                }),
            };
            entry.probes += 1;
            (entry.since, entry.probes)
        });
        let stalled = since.elapsed();
        if stalled >= self.timing.unresponsive_grace
            && probes >= self.timing.unresponsive_min_probes
        {
            let _guard = self.launch_lock.lock()?;
            if self.running_server_pid() == Some(pid) {
                let reason = format!(
                    "it has not answered a connection for {}s ({probes} attempts; last: {detail})",
                    stalled.as_secs()
                );
                if self
                    .replace_server(pid, &reason, Replace::Automatic)
                    .is_ok()
                {
                    return Ok(None);
                }
            }
        }
        Ok(Some(Failure::Unresponsive(detail.to_string())))
    }

    /// Starts a server unless one is running or already starting.
    ///
    /// Returns when the server on its way was spawned — by this call or by
    /// one already underway — so the caller waits for it, or `None` when none
    /// is starting.
    fn start_if_absent(&self) -> ClientResult<Option<Instant>> {
        let _guard = self.launch_lock.lock()?;
        let spawn_wait = self.spawn_wait();
        let underway =
            self.channel_state(|state| state.spawned_at.filter(|at| at.elapsed() < spawn_wait));
        if underway.is_some() {
            return Ok(underway);
        }
        // Re-checked under the lock: another caller may have started one, and
        // spawning beside a live server only fails with "already running".
        if self.running_server_pid().is_some() || ipc::connect(&self.socket_path()).is_ok() {
            return Ok(None);
        }
        self.start_server("no server is running for this channel")
            .map(Some)
    }

    /// Spawns a server and records it, so concurrent callers wait for it.
    ///
    /// Returns when it was spawned.
    fn start_server(&self, reason: &str) -> ClientResult<Instant> {
        self.log_event(&format!("starting pragma-server: {reason}"));
        self.host.spawn(self)?;
        let spawned_at = Instant::now();
        self.channel_state(|state| state.spawned_at = Some(spawned_at));
        Ok(spawned_at)
    }

    /// Kills the managed server and starts a new one, at the user's request.
    pub(crate) fn restart_managed(&self) -> ClientResult<()> {
        {
            let _guard = self.launch_lock.lock()?;
            if let Some(pid) = self.running_server_pid() {
                if let Err(refusal) =
                    self.replace_server(pid, "a restart was requested", Replace::Requested)
                {
                    self.log_event(&format!("not replacing pragma-server pid {pid}: {refusal}"));
                }
            }
            self.start_server("a restart was requested")?;
        }
        self.connect_managed().map(drop)
    }

    /// Whether `pid` may be replaced now.
    fn check_replace(&self, pid: u32, mode: Replace) -> Result<(), String> {
        if !matches!(self.endpoint, ClientEndpoint::ManagedLocal(_)) {
            return Err("this client does not manage that server".to_string());
        }
        if !self.host.is_server(pid) {
            return Err(format!("pid {pid} is no longer a running pragma-server"));
        }
        let last = self.channel_state(|state| state.last_replaced);
        match last {
            Some(at)
                if mode == Replace::Automatic && at.elapsed() < self.timing.replace_interval =>
            {
                Err(format!(
                    "a server for this channel was already replaced {}s ago, and this client \
                     replaces at most one every {}s",
                    at.elapsed().as_secs(),
                    self.timing.replace_interval.as_secs()
                ))
            }
            _ => Ok(()),
        }
    }

    /// Kills the lock holder `pid` and every process it spawned, logging why.
    fn replace_server(&self, pid: u32, reason: &str, mode: Replace) -> Result<(), String> {
        self.check_replace(pid, mode)?;
        self.channel_state(|state| {
            state.last_replaced = Some(Instant::now());
            state.unresponsive = None;
            state.spawned_at = None;
            state.accepted_build = None;
        });
        if let Ok(mut pool) = self.request_pool.lock() {
            pool.clear();
        }
        self.log_event(&format!("replacing pragma-server pid {pid}: {reason}"));
        self.host.kill_tree(pid);
        // Neither the socket nor the lock file is removed: the killed process
        // releases its lock, and its successor takes over the socket only
        // after taking that same lock.
        let deadline = Instant::now() + self.timing.exit_wait;
        while self.host.is_server(pid) && Instant::now() < deadline {
            thread::sleep(EXIT_POLL);
        }
        Ok(())
    }

    /// Decides whether to send a request again after the server hung up on
    /// the fresh connection it was sent on.
    ///
    /// A hello proves only that the server accepted the connection. A server
    /// whose listening socket lost its receive side still greets every
    /// connection and then hangs up without reading it (#225), so the request
    /// was never processed and is safe to send again. The server replaces
    /// such a listener in place within a couple of seconds, so the request is
    /// resent with backoff for [`Timing::hang_up_window`] and then the hang-up
    /// is returned. The server is never replaced for it: it is alive, and
    /// killing it would end every session to fix new connections.
    pub(crate) fn recover_from_hang_up(&self, hang_ups: &mut HangUps) -> bool {
        let first = *hang_ups.first.get_or_insert_with(Instant::now);
        let elapsed = first.elapsed();
        if elapsed >= self.timing.hang_up_window {
            self.report_hang_ups(elapsed);
            return false;
        }
        hang_ups.delay = if hang_ups.delay.is_zero() {
            self.timing.retry_initial
        } else {
            hang_ups.delay.saturating_mul(2).min(self.timing.retry_max)
        };
        thread::sleep(
            hang_ups
                .delay
                .min(self.timing.hang_up_window.saturating_sub(elapsed)),
        );
        true
    }

    /// Notes in the server log, at most once a minute, that a managed server
    /// keeps hanging up and is being left running.
    fn report_hang_ups(&self, elapsed: Duration) {
        if !matches!(self.endpoint, ClientEndpoint::ManagedLocal(_)) {
            return;
        }
        let due = self.channel_state(|state| {
            let due = state
                .hang_up_reported
                .is_none_or(|at| at.elapsed() >= HANG_UP_REPORT_INTERVAL);
            if due {
                state.hang_up_reported = Some(Instant::now());
            }
            due
        });
        if due {
            self.log_event(&format!(
                "pragma-server greeted but hung up on every request for {}s; it was left \
                 running because it is alive and repairs its own listener",
                elapsed.as_secs()
            ));
        }
    }

    /// The pid this channel's server recorded in its lock file, while that
    /// process is still a running `pragma-server`.
    pub(crate) fn running_server_pid(&self) -> Option<u32> {
        let ClientEndpoint::ManagedLocal(config) = &self.endpoint else {
            return None;
        };
        match std::fs::read_to_string(self.lock_path()) {
            Ok(contents) => contents
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|pid| self.host.is_server(*pid)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            // On Windows the holder's lock makes the file unreadable to
            // everyone else.
            Err(_) => self
                .host
                .find_server(config)
                .filter(|pid| self.host.is_server(*pid)),
        }
    }

    /// Appends a timestamped line to the server log, where the server's own
    /// output goes, so its restarts can be told apart.
    pub(crate) fn log_event(&self, message: &str) {
        let line = format!(
            "[{}] pragma-client (pid {}): {message}\n",
            chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
            std::process::id()
        );
        eprint!("{line}");
        append_line(&self.log_path(), &line);
    }
}

/// Positions a kept stale stream for ordinary requests.
fn keep(stream: LocalStream) -> ClientResult<Option<LocalStream>> {
    configure_stream(&stream)?;
    Ok(Some(stream))
}

/// Says what made a hello stale, for the log.
fn stale_reason(hello: &HelloFrame, expected: &str, expected_build: Option<&str>) -> String {
    let build = hello.build_id.as_deref().unwrap_or("none");
    if hello.protocol_version == expected {
        format!(
            "it is build {build}, but this client bundles build {}",
            expected_build.unwrap_or("unknown")
        )
    } else {
        format!(
            "it speaks protocol {}, but this client needs {expected}",
            hello.protocol_version
        )
    }
}

fn append_line(path: &Path, line: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use pragma_constants::CONSTANTS;
    use pragma_platform::ipc::{self, LocalListener, LocalStream};
    use pragma_protocol::{
        read_json_frame, write_json_frame, HelloFrame, RequestFrame, ResponseFrame, ServerFrame,
    };

    use super::{ServerHost, ServerUnavailable, Timing};
    use crate::{is_hang_up, ClientResult, LocalServerConfig, PragmaClient};

    /// What a scripted server does with one connection.
    #[derive(Clone, Copy, Debug)]
    enum Conn {
        /// Greets and answers every request.
        Answer,
        /// Greets, then hangs up unread: a broken listener (#225).
        HangUp,
        /// Hangs up before greeting: an aborted accept.
        Close,
        /// Accepts and never greets: a busy or wedged server.
        Mute,
        /// Greets with another protocol.
        Foreign,
    }

    const FOREIGN_PROTOCOL: &str = "0.0.0-foreign";

    fn hello(protocol: &str) -> ServerFrame {
        ServerFrame::Hello(HelloFrame {
            protocol_version: protocol.to_string(),
            build_id: None,
        })
    }

    fn answer(mut stream: LocalStream) {
        if write_json_frame(&mut stream, &hello(&CONSTANTS.daemon.protocol_version)).is_err() {
            return;
        }
        while let Ok(request) = read_json_frame::<RequestFrame>(&mut stream) {
            let response = ServerFrame::Response(ResponseFrame {
                request_id: request.request_id,
                ok: true,
                error: None,
            });
            if write_json_frame(&mut stream, &response).is_err() {
                return;
            }
        }
    }

    /// Serves `script`, one connection per step, then repeats `then` forever
    /// (or stops when it is `None`). Returns the count of accepted connections.
    fn serve(listener: LocalListener, script: Vec<Conn>, then: Option<Conn>) -> Arc<AtomicUsize> {
        let served = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&served);
        thread::spawn(move || {
            let mut held = Vec::new();
            let mut script = script.into_iter();
            while let Some(conn) = script.next().or(then) {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                count.fetch_add(1, Ordering::SeqCst);
                match conn {
                    Conn::Answer => {
                        thread::spawn(move || answer(stream));
                    }
                    Conn::HangUp => {
                        let _ = write_json_frame(
                            &mut stream,
                            &hello(&CONSTANTS.daemon.protocol_version),
                        );
                    }
                    Conn::Close => {}
                    Conn::Mute => held.push(stream),
                    Conn::Foreign => {
                        let _ = write_json_frame(&mut stream, &hello(FOREIGN_PROTOCOL));
                    }
                }
            }
        });
        served
    }

    /// Stands in for the operating system: knows which pids are servers and
    /// records kills and spawns instead of performing them.
    #[derive(Default)]
    struct FakeHost {
        servers: Mutex<HashSet<u32>>,
        kills: Mutex<Vec<u32>>,
        spawns: AtomicUsize,
        /// A spawn binds a server that answers, after this delay.
        serve_on_spawn: Option<Duration>,
    }

    impl FakeHost {
        fn with_servers(pids: &[u32]) -> Self {
            Self {
                servers: Mutex::new(pids.iter().copied().collect()),
                ..Self::default()
            }
        }

        fn kills(&self) -> Vec<u32> {
            self.kills.lock().expect("kills").clone()
        }

        fn spawns(&self) -> usize {
            self.spawns.load(Ordering::SeqCst)
        }
    }

    impl ServerHost for FakeHost {
        fn is_server(&self, pid: u32) -> bool {
            self.servers.lock().expect("servers").contains(&pid)
        }

        fn find_server(&self, _config: &LocalServerConfig) -> Option<u32> {
            None
        }

        fn kill_tree(&self, pid: u32) {
            self.kills.lock().expect("kills").push(pid);
            self.servers.lock().expect("servers").remove(&pid);
        }

        fn spawn(&self, client: &PragmaClient) -> ClientResult<()> {
            self.spawns.fetch_add(1, Ordering::SeqCst);
            if let Some(delay) = self.serve_on_spawn {
                let path = client.socket_path();
                thread::spawn(move || {
                    thread::sleep(delay);
                    serve(
                        ipc::bind(&path).expect("bind the spawned server"),
                        Vec::new(),
                        Some(Conn::Answer),
                    );
                });
            }
            Ok(())
        }

        fn bundled_build_on_disk(&self) -> Option<String> {
            None
        }
    }

    fn fast() -> Timing {
        Timing {
            hello_timeout: Duration::from_millis(300),
            retry_initial: Duration::from_millis(10),
            retry_max: Duration::from_millis(50),
            hang_up_window: Duration::from_secs(5),
            unresponsive_wait: Duration::from_secs(1),
            unresponsive_grace: Duration::from_hours(1),
            unresponsive_min_probes: 3,
            replace_interval: Duration::from_hours(1),
            exit_wait: Duration::from_millis(100),
            spawn_wait: Duration::from_secs(5),
            debug_spawn_wait: Duration::from_secs(5),
        }
    }

    /// A managed client in a directory of its own, supervised through `host`.
    struct Fixture {
        _dir: tempfile::TempDir,
        client: PragmaClient,
        host: Arc<FakeHost>,
        /// Outside `_dir` on Linux, where `XDG_RUNTIME_DIR` holds the socket.
        server_dir: PathBuf,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.server_dir);
        }
    }

    impl Fixture {
        fn new(host: FakeHost, timing: Timing) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = tempfile::tempdir().expect("temp dir");
            // Short, and unique per test: the socket path has a length limit,
            // and supervision state is per channel.
            let channel = format!(
                "t{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            );
            let mut client = PragmaClient::new_local(LocalServerConfig::new(
                dir.path().to_path_buf(),
                channel,
                dir.path().to_path_buf(),
                true,
                None,
            ));
            let host = Arc::new(host);
            client.host = Arc::clone(&host) as Arc<dyn ServerHost>;
            client.timing = timing;
            let server_dir = client
                .socket_path()
                .parent()
                .expect("socket directory")
                .to_path_buf();
            Self {
                _dir: dir,
                client,
                host,
                server_dir,
            }
        }

        fn listen(&self) -> LocalListener {
            ipc::bind(&self.client.socket_path()).expect("bind the test server")
        }

        /// Writes `pid` to the lock file, as a running server does.
        fn record_lock(&self, pid: u32) {
            std::fs::create_dir_all(&self.server_dir).expect("server directory");
            std::fs::write(self.client.lock_path(), format!("{pid}\n")).expect("lock file");
        }

        fn log(&self) -> String {
            std::fs::read_to_string(self.client.log_path()).unwrap_or_default()
        }
    }

    #[test]
    fn a_hello_timeout_is_waited_out_and_never_kills() {
        let fixture = Fixture::new(FakeHost::with_servers(&[4242]), fast());
        fixture.record_lock(4242);
        serve(fixture.listen(), Vec::new(), Some(Conn::Mute));

        let error = fixture
            .client
            .connect_with_spawn()
            .expect_err("a server that never greets cannot be used");

        assert!(
            matches!(
                error.server_unavailable(),
                Some(ServerUnavailable::Unresponsive { .. })
            ),
            "unexpected error: {error}"
        );
        assert_eq!(fixture.host.kills(), Vec::<u32>::new());
        assert_eq!(fixture.host.spawns(), 0);
    }

    #[test]
    fn a_hang_up_after_the_hello_is_retried_until_the_listener_is_repaired() {
        let fixture = Fixture::new(FakeHost::with_servers(&[4242]), fast());
        fixture.record_lock(4242);
        let served = serve(
            fixture.listen(),
            vec![Conn::HangUp, Conn::HangUp, Conn::HangUp, Conn::Answer],
            None,
        );

        fixture
            .client
            .resize("tab".into(), 80, 24)
            .expect("the repaired listener answers");

        assert_eq!(served.load(Ordering::SeqCst), 4);
        assert_eq!(fixture.host.kills(), Vec::<u32>::new());
        assert_eq!(fixture.host.spawns(), 0);
    }

    #[test]
    fn a_connection_closed_before_its_hello_is_retried_without_a_kill() {
        let fixture = Fixture::new(FakeHost::with_servers(&[4242]), fast());
        fixture.record_lock(4242);
        let served = serve(
            fixture.listen(),
            vec![Conn::Close, Conn::Close, Conn::Close, Conn::Answer],
            None,
        );

        fixture
            .client
            .resize("tab".into(), 80, 24)
            .expect("the server answers once its listener recovers");

        assert_eq!(served.load(Ordering::SeqCst), 4);
        assert_eq!(fixture.host.kills(), Vec::<u32>::new());
        assert_eq!(fixture.host.spawns(), 0);
    }

    #[test]
    fn a_server_that_keeps_hanging_up_is_reported_and_left_running() {
        let timing = Timing {
            hang_up_window: Duration::from_millis(300),
            ..fast()
        };
        let fixture = Fixture::new(FakeHost::with_servers(&[4242]), timing);
        fixture.record_lock(4242);
        let served = serve(fixture.listen(), Vec::new(), Some(Conn::HangUp));

        let error = fixture
            .client
            .attach_stream("tab".into(), Some((80, 24)), None)
            .expect_err("every connection hangs up");

        assert!(is_hang_up(&error), "unexpected error: {error}");
        assert!(served.load(Ordering::SeqCst) >= 2);
        assert_eq!(fixture.host.kills(), Vec::<u32>::new());
        assert!(fixture.log().contains("left running"), "{}", fixture.log());
    }

    #[test]
    fn a_socket_endpoint_that_keeps_hanging_up_surfaces_the_hang_up() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("host").join("daemon.sock");
        let served = serve(
            ipc::bind(&path).expect("bind"),
            Vec::new(),
            Some(Conn::HangUp),
        );
        let mut client = PragmaClient::new_socket(path);
        client.timing = Timing {
            hang_up_window: Duration::from_millis(300),
            ..fast()
        };

        let error = client
            .attach_stream("tab".into(), Some((80, 24)), None)
            .expect_err("every connection hangs up");

        assert!(is_hang_up(&error), "unexpected error: {error}");
        assert!(served.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn a_foreign_protocol_replaces_exactly_the_lock_file_pid() {
        let fixture = Fixture::new(FakeHost::with_servers(&[4242, 777]), fast());
        fixture.record_lock(4242);
        serve(fixture.listen(), vec![Conn::Foreign, Conn::Answer], None);

        fixture
            .client
            .connect_with_spawn()
            .expect("the successor answers");

        assert_eq!(fixture.host.kills(), [4242]);
        let log = fixture.log();
        assert!(log.contains("replacing pragma-server pid 4242"), "{log}");
        assert!(log.contains(FOREIGN_PROTOCOL), "{log}");
    }

    #[test]
    fn a_foreign_server_with_no_recorded_pid_is_never_killed() {
        let fixture = Fixture::new(FakeHost::with_servers(&[777]), fast());
        serve(fixture.listen(), Vec::new(), Some(Conn::Foreign));

        let error = fixture
            .client
            .connect_with_spawn()
            .expect_err("an unidentified foreign server cannot be used");

        assert!(
            matches!(
                error.server_unavailable(),
                Some(ServerUnavailable::Incompatible { .. })
            ),
            "unexpected error: {error}"
        );
        assert_eq!(fixture.host.kills(), Vec::<u32>::new());
        assert_eq!(fixture.host.spawns(), 0);
    }

    #[test]
    fn automatic_replacements_are_rate_limited() {
        let fixture = Fixture::new(FakeHost::with_servers(&[4242, 4243]), fast());
        fixture.record_lock(4242);
        serve(
            fixture.listen(),
            vec![Conn::Foreign, Conn::Answer, Conn::Foreign],
            None,
        );
        fixture
            .client
            .connect_with_spawn()
            .expect("the first replacement goes through");
        fixture.record_lock(4243);

        let error = fixture
            .client
            .connect_with_spawn()
            .expect_err("a second replacement inside the interval is refused");

        match error.server_unavailable() {
            Some(ServerUnavailable::Incompatible { reason, .. }) => {
                assert!(reason.contains("already replaced"), "{reason}");
            }
            other => panic!("unexpected error: {error} ({other:?})"),
        }
        assert_eq!(fixture.host.kills(), [4242]);
    }

    #[test]
    fn a_server_silent_past_the_grace_period_is_replaced_once() {
        let timing = Timing {
            hello_timeout: Duration::from_millis(50),
            unresponsive_grace: Duration::from_millis(150),
            unresponsive_min_probes: 2,
            unresponsive_wait: Duration::from_millis(600),
            spawn_wait: Duration::from_millis(300),
            debug_spawn_wait: Duration::from_millis(300),
            ..fast()
        };
        let fixture = Fixture::new(FakeHost::with_servers(&[4242, 4243]), timing);
        fixture.record_lock(4242);
        serve(fixture.listen(), Vec::new(), Some(Conn::Mute));

        let first = fixture.client.connect_with_spawn().expect_err("still mute");
        assert!(first.server_unavailable().is_some(), "{first}");
        assert_eq!(fixture.host.kills(), [4242]);
        assert!(
            fixture.log().contains("has not answered a connection"),
            "{}",
            fixture.log()
        );

        // Its successor is just as silent, but the interval has not passed.
        fixture.record_lock(4243);
        let second = fixture.client.connect_with_spawn().expect_err("still mute");
        assert!(second.server_unavailable().is_some(), "{second}");
        assert_eq!(fixture.host.kills(), [4242]);
    }

    #[test]
    fn a_server_aborting_every_accept_is_never_replaced() {
        let timing = Timing {
            unresponsive_grace: Duration::from_millis(100),
            unresponsive_min_probes: 2,
            unresponsive_wait: Duration::from_millis(500),
            ..fast()
        };
        let fixture = Fixture::new(FakeHost::with_servers(&[4242]), timing);
        fixture.record_lock(4242);
        let served = serve(fixture.listen(), Vec::new(), Some(Conn::Close));

        let error = fixture
            .client
            .connect_with_spawn()
            .expect_err("every connection closes before its hello");

        assert!(error.server_unavailable().is_some(), "{error}");
        assert!(served.load(Ordering::SeqCst) >= 3);
        assert_eq!(fixture.host.kills(), Vec::<u32>::new());
        assert_eq!(fixture.host.spawns(), 0);
    }

    #[test]
    fn a_live_lock_holder_is_waited_for_instead_of_respawned() {
        let fixture = Fixture::new(FakeHost::with_servers(&[4242]), fast());
        // Running, but not accepting yet (still starting, or a full backlog).
        fixture.record_lock(4242);

        let error = fixture
            .client
            .connect_with_spawn()
            .expect_err("nothing accepts");

        assert!(
            matches!(
                error.server_unavailable(),
                Some(ServerUnavailable::Unresponsive { .. })
            ),
            "unexpected error: {error}"
        );
        assert_eq!(fixture.host.spawns(), 0);
        assert_eq!(fixture.host.kills(), Vec::<u32>::new());
    }

    #[test]
    fn a_server_that_never_listens_ends_the_call() {
        // Every spawn "starts" a server that dies before binding its socket.
        let timing = Timing {
            unresponsive_wait: Duration::from_millis(300),
            spawn_wait: Duration::from_millis(200),
            debug_spawn_wait: Duration::from_millis(200),
            ..fast()
        };
        let fixture = Fixture::new(FakeHost::default(), timing);
        let client = fixture.client.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let _ = sender.send(client.connect_with_spawn().map(drop));
        });

        let result = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("the call ends instead of re-spawning forever");

        assert!(result.is_err(), "nothing ever listened");
        let spawns = fixture.host.spawns();
        assert!((1..=3).contains(&spawns), "spawned {spawns} times");
    }

    #[test]
    fn concurrent_callers_start_a_missing_server_once() {
        let host = FakeHost {
            serve_on_spawn: Some(Duration::from_millis(200)),
            ..FakeHost::default()
        };
        let fixture = Fixture::new(host, fast());

        let callers: Vec<_> = (0..4)
            .map(|_| {
                let client = fixture.client.clone();
                thread::spawn(move || client.connect_with_spawn().map(drop))
            })
            .collect();
        for caller in callers {
            caller
                .join()
                .expect("caller thread")
                .expect("the started server answers");
        }

        assert_eq!(fixture.host.spawns(), 1);
        assert!(
            fixture.log().contains("starting pragma-server"),
            "{}",
            fixture.log()
        );
    }

    #[test]
    fn a_requested_restart_is_not_rate_limited() {
        let host = FakeHost {
            serve_on_spawn: Some(Duration::ZERO),
            ..FakeHost::with_servers(&[4242])
        };
        let fixture = Fixture::new(host, fast());
        fixture.record_lock(4242);
        fixture
            .client
            .channel_state(|state| state.last_replaced = Some(Instant::now()));

        fixture.client.restart().expect("restart");

        assert_eq!(fixture.host.kills(), [4242]);
        assert_eq!(fixture.host.spawns(), 1);
        assert!(
            fixture.log().contains("a restart was requested"),
            "{}",
            fixture.log()
        );
    }
}

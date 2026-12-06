//! The server's listening socket, kept able to serve for the whole run.
//!
//! On macOS a listening socket can lose its receive side while the process
//! keeps running (#221, #225). XNU then fails every `accept` on an empty
//! queue with `ECONNABORTED`, and because `sonewconn` copies the listener's
//! state into each connection it creates, every connection it does hand out
//! is born unable to receive: the server writes its hello, reads end-of-file
//! at once, and hangs up. Clients see a good hello followed by a broken pipe,
//! so new terminals fail to start until the server is restarted, while the
//! sessions already attached keep working.
//!
//! [`ServerListener`] answers it by binding a fresh socket and renaming it
//! over the old path, which keeps every live session instead of restarting
//! the server. Deciding *when* is the delicate part, because a replacement
//! drops whatever was queued on the old socket:
//!
//! - With a [`Probe`] (production), a **watchdog** thread connects to the
//!   socket every [`PROBE_INTERVAL`] — and at once after the first
//!   `ECONNABORTED` — and performs a real request round trip. Only the
//!   signature of a broken socket (the connection is lost after, or instead
//!   of, the hello, or the socket path is gone) requests a replacement; a
//!   timeout or a refused connection is logged and left alone, so a busy but
//!   healthy listener is never replaced. A broken listener is replaced within
//!   milliseconds of its first aborted accept, and one that breaks silently
//!   (no aborts, just failing connections) within one probe interval.
//! - Without a probe, a run of [`ABORT_LIMIT`] aborts (each within
//!   [`ABORT_WINDOW`] of the last) triggers it; with one, a run lasting
//!   [`ABORT_FALLBACK_WINDOW`] does, whatever the probe says. A healthy
//!   listener does not return `ECONNABORTED` in practice.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pragma_platform::ipc::{self, LocalListener, LocalStream};

use crate::diagnostics::{descriptor_usage, server_log};

/// Length of a run of aborted accepts that means the listener is broken when
/// no probe is available to confirm it.
const ABORT_LIMIT: u32 = 3;

/// Largest gap between two aborted accepts of the same run.
const ABORT_WINDOW: Duration = Duration::from_secs(1);

/// How long aborts may continue with a probe that has not confirmed the
/// listener broken before it is replaced anyway — the probe itself may be
/// what is failing. A healthy listener never aborts for this long.
const ABORT_FALLBACK_WINDOW: Duration = Duration::from_secs(5);

/// Pause after an aborted accept: short, since it is not a resource shortage,
/// but enough to keep a broken listener from spinning a core.
const ABORT_BACKOFF: Duration = Duration::from_millis(10);

/// Pause after any other accept failure, such as `EMFILE`: these clear only
/// once something else releases a resource.
const FAILURE_BACKOFF: Duration = Duration::from_millis(100);

/// How often a repeating accept failure is logged; the occurrences in between
/// are counted and reported with the next line.
const FAILURE_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// Minimum spacing between two replacements, so a process whose every new
/// socket is broken logs once a second instead of rebinding in a hot loop.
const REPLACE_COOLDOWN: Duration = Duration::from_secs(1);

/// How often the watchdog probes a listener nothing has complained about.
pub const PROBE_INTERVAL: Duration = Duration::from_secs(5);

/// How recent an aborted accept must be for a connection that closed before
/// its hello to count as the broken-listener signature rather than, say, a
/// server out of threads.
const RECENT_ABORT: Duration = Duration::from_secs(2);

/// File name of the staging socket, a sibling of the real one. Deliberately
/// shorter than any plausible socket name: appending a suffix to the live path
/// would overflow the OS `sun_path` limit for a path that only just fits.
const REPLACEMENT_NAME: &str = ".n";

/// File name of a second link to the listening socket, kept beside it so the
/// watchdog can still wake a blocked `accept` after something deletes the
/// served path (a connection is the only thing that wakes it). Short for the
/// same reason as [`REPLACEMENT_NAME`].
const WAKE_LINK_NAME: &str = ".w";

/// What one probe of the served socket found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// A full request round trip succeeded.
    Healthy,
    /// The server greeted the connection and then lost it before answering:
    /// the signature of a listener whose connections cannot receive.
    LostAfterHello(String),
    /// The connection was accepted but closed before any hello.
    ClosedBeforeHello(String),
    /// Nothing exists at the socket path any more.
    PathMissing,
    /// Timed out, refused, or otherwise unclear: never grounds to replace.
    Inconclusive(String),
}

/// A health check of the socket at a path, run off the accept thread.
pub type Probe = Arc<dyn Fn(&Path) -> ProbeOutcome + Send + Sync>;

/// State shared between the accept thread and the watchdog.
struct Watch {
    state: Mutex<WatchState>,
    wake: Condvar,
}

#[derive(Default)]
struct WatchState {
    /// Why the next probe should run now instead of at the next interval.
    probe_requested: Option<&'static str>,
    /// Set by the watchdog when a probe found the listener broken, with the
    /// [`generation`](Self::generation) it probed.
    replace_requested: Option<(u64, String)>,
    /// Bumped by every replacement, so a verdict about a socket that has
    /// already been replaced is discarded instead of replacing its successor.
    generation: u64,
    /// When the accept loop last saw `ECONNABORTED`.
    last_abort: Option<Instant>,
    stop: bool,
}

impl Watch {
    fn lock(&self) -> MutexGuard<'_, WatchState> {
        // Plain flags: a panic elsewhere cannot leave them inconsistent.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn request_probe(&self, reason: &'static str) {
        self.lock().probe_requested.get_or_insert(reason);
        self.wake.notify_all();
    }
}

/// The listening socket at `path`, replaced in place when it stops working.
pub struct ServerListener {
    path: PathBuf,
    listener: LocalListener,
    aborts: u32,
    first_abort: Option<Instant>,
    last_abort: Option<Instant>,
    last_replaced: Option<Instant>,
    replacements: u32,
    watch: Option<Arc<Watch>>,
    failures: FailureLog,
}

impl ServerListener {
    /// Wraps `listener`, which must be bound at `path`, with no probe: only a
    /// burst of aborted accepts can trigger a replacement.
    pub fn new(path: PathBuf, listener: LocalListener) -> Self {
        refresh_wake_link(&path);
        Self {
            path,
            listener,
            aborts: 0,
            first_abort: None,
            last_abort: None,
            last_replaced: None,
            replacements: 0,
            watch: None,
            failures: FailureLog::default(),
        }
    }

    /// Wraps `listener` and starts a watchdog thread that runs `probe` every
    /// `interval` and whenever an accept aborts. The watchdog stops when the
    /// listener is dropped.
    ///
    /// # Errors
    ///
    /// Fails if the watchdog thread cannot be created.
    pub fn with_probe(
        path: PathBuf,
        listener: LocalListener,
        probe: Probe,
        interval: Duration,
    ) -> io::Result<Self> {
        let watch = Arc::new(Watch {
            state: Mutex::new(WatchState::default()),
            wake: Condvar::new(),
        });
        let watched = Arc::clone(&watch);
        let watched_path = path.clone();
        thread::Builder::new()
            .name("listener-watchdog".to_string())
            .spawn(move || run_watchdog(&watched, &watched_path, &probe, interval))?;
        let mut server = Self::new(path, listener);
        server.watch = Some(watch);
        Ok(server)
    }

    /// Waits for the next connection. Accept failures are handled here, so
    /// this only ever returns a connection.
    pub fn accept(&mut self) -> LocalStream {
        loop {
            self.replace_if_requested();
            match self.listener.accept() {
                Ok((stream, _)) => return stream,
                Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => {
                    self.on_aborted(&error);
                }
                Err(error) => {
                    // Not fatal: one failed accept (e.g. EMFILE from fd
                    // exhaustion) must not take every connected terminal down
                    // with the process. It usually clears once connections
                    // close, so keep serving at a bounded retry rate.
                    self.failures.record(&error);
                    thread::sleep(FAILURE_BACKOFF);
                }
            }
        }
    }

    fn replace_if_requested(&mut self) {
        let Some(watch) = &self.watch else { return };
        let request = {
            let mut state = watch.lock();
            let generation = state.generation;
            state
                .replace_requested
                .take()
                .filter(|(probed, _)| *probed == generation)
        };
        if let Some((_, reason)) = request {
            self.replace(&reason);
        }
    }

    fn on_aborted(&mut self, error: &io::Error) {
        let now = Instant::now();
        // A run of aborts is one whose gaps stay within the window; a lone
        // abort long after the last one starts a new run.
        let continuing = self
            .last_abort
            .is_some_and(|last| now.duration_since(last) <= ABORT_WINDOW);
        if !continuing {
            self.first_abort = Some(now);
            self.aborts = 0;
        }
        self.aborts += 1;
        self.last_abort = Some(now);
        if let Some(watch) = &self.watch {
            watch.lock().last_abort = Some(now);
            if self.aborts == 1 {
                server_log!("accept failed: {error}; probing the listening socket");
            }
            watch.request_probe("an accept was aborted");
            // The probe decides; this fallback only covers a probe that
            // cannot reach a verdict while the aborts go on.
            let persisting = self
                .first_abort
                .is_some_and(|first| now.duration_since(first) >= ABORT_FALLBACK_WINDOW);
            if !persisting {
                thread::sleep(ABORT_BACKOFF);
                return;
            }
        } else if self.aborts < ABORT_LIMIT {
            thread::sleep(ABORT_BACKOFF);
            return;
        }
        self.replace(&format!("{} aborted accepts ({error})", self.aborts));
    }

    /// Binds a fresh socket over the path, keeping the current one if that
    /// fails.
    fn replace(&mut self, reason: &str) {
        if let Some(wait) = self
            .last_replaced
            .and_then(|last| REPLACE_COOLDOWN.checked_sub(last.elapsed()))
        {
            thread::sleep(wait);
        }
        self.aborts = 0;
        self.first_abort = None;
        self.last_abort = None;
        self.last_replaced = Some(Instant::now());
        match bind_replacement(&self.path) {
            Ok(listener) => {
                // Dropping the old socket also drops anything still queued on
                // it; those connections inherited its broken state anyway.
                self.listener = listener;
                self.replacements += 1;
                refresh_wake_link(&self.path);
                server_log!(
                    "listening socket stopped accepting connections ({reason}); \
                     replaced it at {} (replacement #{})",
                    self.path.display(),
                    self.replacements,
                );
                if let Some(watch) = &self.watch {
                    watch.lock().generation += 1;
                    watch.request_probe("verifying the replacement socket");
                }
            }
            Err(replace_error) => server_log!(
                "listening socket stopped accepting connections ({reason}); \
                 could not replace it: {replace_error}"
            ),
        }
    }
}

impl Drop for ServerListener {
    fn drop(&mut self) {
        if let Some(watch) = &self.watch {
            watch.lock().stop = true;
            watch.wake.notify_all();
        }
    }
}

/// Probes on a timer and on request, and asks the accept thread to replace
/// the listener when a probe shows the broken-socket signature.
fn run_watchdog(watch: &Watch, path: &Path, probe: &Probe, interval: Duration) {
    let mut last_outcome = ProbeOutcome::Healthy;
    loop {
        let (reason, generation) = {
            let state = watch.lock();
            let (mut state, _) = watch
                .wake
                .wait_timeout_while(state, interval, |state| {
                    !state.stop && state.probe_requested.is_none()
                })
                .unwrap_or_else(PoisonError::into_inner);
            if state.stop {
                return;
            }
            let reason = state.probe_requested.take().unwrap_or("periodic check");
            if state.replace_requested.is_some() {
                // A verdict is already waiting for the accept thread.
                continue;
            }
            (reason, state.generation)
        };
        let outcome = probe(path);
        let aborting = watch
            .lock()
            .last_abort
            .is_some_and(|at| at.elapsed() <= RECENT_ABORT);
        let broken = match &outcome {
            ProbeOutcome::LostAfterHello(detail) => Some(format!(
                "a probe lost its connection after the hello: {detail}"
            )),
            ProbeOutcome::PathMissing => Some("the socket path disappeared".to_string()),
            ProbeOutcome::ClosedBeforeHello(detail) if aborting => Some(format!(
                "a probe was closed before its hello while accepts abort: {detail}"
            )),
            // Without aborts, a connection closed before its hello is more
            // likely a server out of threads than a broken socket.
            ProbeOutcome::Healthy
            | ProbeOutcome::Inconclusive(_)
            | ProbeOutcome::ClosedBeforeHello(_) => None,
        };
        if let Some(reason) = broken {
            watch.lock().replace_requested = Some((generation, reason));
            // The accept thread may be blocked in `accept` on a socket that
            // aborts only when woken, or one nobody can reach because its path
            // was deleted; a connection wakes it, through the wake link if
            // need be. The accepted wake-up is served and closes at once.
            if ipc::connect(&path.with_file_name(WAKE_LINK_NAME)).is_err() {
                let _ = ipc::connect(path);
            }
        } else if outcome != last_outcome {
            match &outcome {
                ProbeOutcome::Healthy => server_log!("listening socket answers again ({reason})"),
                ProbeOutcome::Inconclusive(detail) | ProbeOutcome::ClosedBeforeHello(detail) => {
                    server_log!("listening socket probe was inconclusive ({reason}): {detail}");
                }
                _ => {}
            }
        }
        last_outcome = outcome;
    }
}

/// Rate-limited logging for accept failures other than aborts, with the
/// descriptor count for the one that matters most: `EMFILE`.
#[derive(Default)]
struct FailureLog {
    last_logged: Option<Instant>,
    suppressed: u32,
}

impl FailureLog {
    fn record(&mut self, error: &io::Error) {
        if self
            .last_logged
            .is_some_and(|at| at.elapsed() < FAILURE_LOG_INTERVAL)
        {
            self.suppressed += 1;
            return;
        }
        let repeats = std::mem::take(&mut self.suppressed);
        let repeats = if repeats == 0 {
            String::new()
        } else {
            format!(" ({repeats} more failures since the last report)")
        };
        server_log!("accept failed: {error}; {}{repeats}", descriptor_usage());
        self.last_logged = Some(Instant::now());
    }
}

/// Points the wake link at the socket now at `path`. Best effort: where the
/// platform cannot hard-link a socket, the watchdog falls back to connecting
/// to `path`, and only a deleted path then goes unrepaired.
fn refresh_wake_link(path: &Path) {
    let link = path.with_file_name(WAKE_LINK_NAME);
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::hard_link(path, &link);
}

/// Binds a fresh listener and renames it over `path`.
///
/// Binding beside the old socket and renaming it into place means a client
/// connecting during the swap reaches one socket or the other, never a missing
/// path. A missing path would read as "no server", and the client would start
/// a second one.
fn bind_replacement(path: &Path) -> io::Result<LocalListener> {
    let staging = path.with_file_name(REPLACEMENT_NAME);
    match std::fs::remove_file(&staging) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = ipc::bind(&staging)?;
    if let Err(error) = std::fs::rename(&staging, path) {
        let _ = std::fs::remove_file(&staging);
        return Err(error);
    }
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use pragma_platform::ipc::{self, LocalListener, LocalStream};

    use super::{ProbeOutcome, ServerListener};

    /// A miniature of the server's protocol: greet with `hello`, read a
    /// one-byte request, answer `ok`.
    fn serve(mut stream: LocalStream) {
        if stream.write_all(b"hello").is_err() {
            return;
        }
        let mut request = [0; 1];
        if stream.read_exact(&mut request).is_ok() {
            let _ = stream.write_all(b"ok");
        }
    }

    /// The probe production uses, for the miniature protocol above.
    fn probe(path: &Path) -> ProbeOutcome {
        let mut stream = match ipc::connect(path) {
            Ok(stream) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return ProbeOutcome::PathMissing;
            }
            Err(error) => return ProbeOutcome::Inconclusive(error.to_string()),
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut hello = [0; 5];
        if let Err(error) = stream.read_exact(&mut hello) {
            return ProbeOutcome::ClosedBeforeHello(error.to_string());
        }
        let _ = stream.write_all(b"?");
        let mut reply = [0; 2];
        match stream.read_exact(&mut reply) {
            Ok(()) => ProbeOutcome::Healthy,
            Err(error) => ProbeOutcome::LostAfterHello(error.to_string()),
        }
    }

    /// Runs `listener` the way `main` does until `stop` is set, returning how
    /// many replacements it made.
    struct Serving {
        stop: Arc<AtomicBool>,
        path: PathBuf,
        thread: std::thread::JoinHandle<u32>,
    }

    impl Serving {
        fn start(mut listener: ServerListener) -> Self {
            let stop = Arc::new(AtomicBool::new(false));
            let stopping = Arc::clone(&stop);
            let path = listener.path.clone();
            let thread = std::thread::spawn(move || {
                while !stopping.load(Ordering::SeqCst) {
                    let stream = listener.accept();
                    std::thread::spawn(move || serve(stream));
                }
                listener.replacements
            });
            Self { stop, path, thread }
        }

        fn finish(self) -> u32 {
            self.stop.store(true, Ordering::SeqCst);
            // Wake the accept loop so it sees the flag.
            let _ = ipc::connect(&self.path);
            self.thread.join().expect("serving thread")
        }
    }

    fn with_probe(path: &Path, listener: LocalListener) -> ServerListener {
        ServerListener::with_probe(
            path.to_path_buf(),
            listener,
            Arc::new(probe),
            Duration::from_millis(50),
        )
        .expect("watchdog")
    }

    #[test]
    fn a_healthy_listener_is_left_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("daemon.sock");
        let mut listener = ServerListener::new(path.clone(), ipc::bind(&path).expect("bind"));
        let client = std::thread::spawn(move || ipc::connect(&path).expect("connect"));
        let _accepted = listener.accept();
        let _client = client.join().expect("client thread");
        assert!(listener.last_replaced.is_none());
    }

    /// Many probe rounds against a working socket never replace it, so the
    /// watchdog cannot drop the queue of a healthy listener.
    #[test]
    fn a_probed_healthy_listener_is_never_replaced() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("daemon.sock");
        let serving = Serving::start(with_probe(&path, ipc::bind(&path).expect("bind")));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(probe(&path), ProbeOutcome::Healthy);
        assert_eq!(serving.finish(), 0);
    }

    /// An inconclusive probe (here: one that always times out) is logged,
    /// never acted on.
    #[test]
    fn an_inconclusive_probe_never_replaces_the_listener() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("daemon.sock");
        let listener = ServerListener::with_probe(
            path.clone(),
            ipc::bind(&path).expect("bind"),
            Arc::new(|_: &Path| ProbeOutcome::Inconclusive("timed out".to_string())),
            Duration::from_millis(10),
        )
        .expect("watchdog");
        let serving = Serving::start(listener);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(serving.finish(), 0);
    }

    /// Something deleting `daemon.sock` makes the server unreachable — and
    /// makes clients start a second one. The watchdog notices and rebinds the
    /// path, on every platform.
    #[test]
    fn a_deleted_socket_path_is_rebound() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("daemon.sock");
        let serving = Serving::start(with_probe(&path, ipc::bind(&path).expect("bind")));
        if !path.with_file_name(super::WAKE_LINK_NAME).exists() {
            // This platform cannot hard-link a socket, so nothing can wake an
            // accept blocked on an unreachable one; the repair is unavailable.
            eprintln!("skipped: sockets cannot be hard-linked here");
            assert_eq!(serving.finish(), 0);
            return;
        }
        std::fs::remove_file(&path).expect("delete the socket path");

        let deadline = Instant::now() + Duration::from_secs(10);
        while probe(&path) != ProbeOutcome::Healthy {
            assert!(Instant::now() < deadline, "the path was never rebound");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(serving.finish(), 1);
    }

    #[test]
    fn replacement_binds_when_the_path_is_near_the_socket_limit() {
        let dir = tempfile::tempdir().expect("temp dir");
        // Pad the directory so the socket path sits a couple of bytes under the
        // 104-byte macOS `sun_path` limit (the smallest of the supported OSes).
        let base = dir.path().as_os_str().len() + "/daemon.sock".len();
        let pad = 100usize.saturating_sub(base);
        let nested = dir.path().join("p".repeat(pad.max(1)));
        std::fs::create_dir_all(&nested).expect("nested dir");
        let path = nested.join("daemon.sock");
        let Ok(old) = ipc::bind(&path) else { return };
        drop(old);
        super::bind_replacement(&path).expect("replacement fits near the path limit");
    }

    #[cfg(target_os = "macos")]
    mod broken {
        use std::io::{Read, Write};
        use std::path::Path;
        use std::time::{Duration, Instant};

        use pragma_platform::ipc::{self, LocalListener};
        use socket2::{Domain, SockAddr, Socket, Type};

        use super::{probe, with_probe, ProbeOutcome, ServerListener, Serving};

        /// A listening socket in the state #225's servers were found in:
        /// bound, briefly connected to a throwaway peer that then hung up, and
        /// only then put into listening. That leaves its receive and send
        /// sides shut, which XNU lets a listener carry and copies into every
        /// connection it accepts. This is the real kernel state, not a
        /// stand-in for it.
        fn broken_listener(dir: &Path) -> LocalListener {
            let served = dir.join("daemon.sock");
            let peer_path = dir.join("peer.sock");
            let peer = ipc::bind(&peer_path).expect("throwaway peer");
            let socket = Socket::new(Domain::UNIX, Type::STREAM, None).expect("socket");
            socket
                .bind(&SockAddr::unix(&served).expect("served address"))
                .expect("bind the served path");
            socket
                .connect(&SockAddr::unix(&peer_path).expect("peer address"))
                .expect("connect to the throwaway peer");
            drop(peer.accept().expect("peer accepts"));
            drop(peer);
            std::thread::sleep(Duration::from_millis(20));
            socket
                .listen(16)
                .expect("a disconnected socket may still listen");
            socket.into()
        }

        #[test]
        fn the_broken_listener_fails_like_the_reported_server() {
            let dir = tempfile::tempdir().expect("temp dir");
            let listener = broken_listener(dir.path());
            let error = listener
                .accept()
                .expect_err("a broken listener accepts nothing");
            assert_eq!(error.kind(), std::io::ErrorKind::ConnectionAborted);
        }

        /// The probe sees the reported failure, not a healthy socket.
        #[test]
        fn the_probe_recognises_a_broken_listener() {
            let dir = tempfile::tempdir().expect("temp dir");
            let path = dir.path().join("daemon.sock");
            let listener = broken_listener(dir.path());
            let accepting = std::thread::spawn(move || {
                // Accept aborts while the queue is empty; once the probe's
                // connection is queued it is handed out despite the broken
                // state, inheriting that state.
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    if let Ok((stream, _)) = listener.accept() {
                        super::serve(stream);
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            assert!(matches!(
                probe(&path),
                ProbeOutcome::ClosedBeforeHello(_) | ProbeOutcome::LostAfterHello(_)
            ));
            accepting.join().expect("accept thread");
        }

        /// Without a probe: the abort-burst rule still recovers.
        #[test]
        fn a_listener_that_keeps_aborting_is_replaced_and_serves_again() {
            let dir = tempfile::tempdir().expect("temp dir");
            let path = dir.path().join("daemon.sock");
            let mut listener = ServerListener::new(path.clone(), broken_listener(dir.path()));

            let serving = std::thread::spawn(move || loop {
                let mut stream = listener.accept();
                // A connection taken off the broken socket before the swap
                // cannot be greeted; only the replacement's can.
                if stream.write_all(b"hello").is_err() {
                    continue;
                }
                let mut request = [0; 7];
                stream.read_exact(&mut request).expect("read the request");
                return request;
            });

            let deadline = Instant::now() + Duration::from_secs(10);
            let hello = loop {
                assert!(Instant::now() < deadline, "the listener was never replaced");
                let Ok(mut client) = ipc::connect(&path) else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                client
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .expect("timeout");
                let mut hello = [0; 5];
                if client.read_exact(&mut hello).is_err() {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                client
                    .write_all(b"request")
                    .expect("the request reaches a working socket");
                break hello;
            };
            assert_eq!(&hello, b"hello");
            assert_eq!(&serving.join().expect("server thread"), b"request");
        }

        /// With the watchdog, the first aborted accept gets the socket
        /// replaced well within a second, not after a burst and a cooldown.
        #[test]
        fn a_probed_broken_listener_is_replaced_within_a_second() {
            let dir = tempfile::tempdir().expect("temp dir");
            let path = dir.path().join("daemon.sock");
            let started = Instant::now();
            let serving = Serving::start(with_probe(&path, broken_listener(dir.path())));

            let deadline = started + Duration::from_secs(5);
            while probe(&path) != ProbeOutcome::Healthy {
                assert!(Instant::now() < deadline, "the listener was never replaced");
                std::thread::sleep(Duration::from_millis(5));
            }
            let recovered = started.elapsed();
            assert!(
                recovered < Duration::from_secs(1),
                "recovery took {recovered:?}"
            );
            assert_eq!(serving.finish(), 1, "replaced exactly once");
        }
    }
}

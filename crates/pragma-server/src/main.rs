mod accounts;
mod agent_options;
mod agent_resume;
mod ai;
mod automations;
mod computer;
mod diagnostics;
mod fanout_host;
mod fanouts;
mod github;
mod invocations;
mod listener;
mod panic_guard;
mod plugins_host;
mod ports;
mod registry;
mod session;
mod sidecar;
mod tunnel;
mod watchers;
mod worktree_scripts;

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use pragma_constants::{ProtocolEventKind, ProtocolRpcMethod};
use pragma_core::rpc::protocol_error_code;
use pragma_core::Core;
use pragma_platform::ipc::{self, LocalStream};

use diagnostics::server_log;
use listener::{ProbeOutcome, ServerListener};
use pragma_protocol::limits::raise_open_file_limit;
use pragma_protocol::{
    read_frame, read_json_frame, write_json_frame, write_output_frame, ControlEnvelope,
    ControlResult, EventFrame, Frame, HelloFrame, ProtocolError, RequestFrame, RequestKind,
    ResponseFrame, RpcError, RpcResponseFrame, ServerFrame,
};
use registry::Registry;

/// How long a brokered `Control` request waits for the app to reply before the
/// server gives up and fails the CLI request. A crashed/hung app cannot wedge
/// the CLI.
const CONTROL_TIMEOUT: Duration = Duration::from_secs(10);

/// How often `forward_events` checks whether its connection has been closed,
/// when the session it is streaming has otherwise gone quiet. A connection
/// abandoned without the session producing any further output (an idle shell
/// sitting at a prompt) would otherwise block on `rx.recv()` forever — the
/// disconnect is only ever discovered by an actual write failing, and if no
/// further event ever arrives, that write never happens. This bounds how
/// long the thread (and the fd its writer holds) can outlive the client that
/// dropped it. See `session_streams` in `apps/pragma/src-tauri/src/pty.rs`
/// for the client-side half of this cleanup.
const EVENT_STREAM_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Upper bound on how long a single write to a client socket may stall before
/// the connection is declared dead. A client that stops draining its socket
/// (a wedged webview, a half-dead SSH bridge that never RSTs) otherwise blocks
/// the writing thread forever *while it holds the connection's writer mutex*,
/// and — because `Session::broadcast` never blocks — the abandoned subscriber's
/// event channel then grows without bound for as long as the session keeps
/// producing output. A healthy local client drains the socket in microseconds;
/// ten seconds of zero progress means the peer is gone. Applies to the shared
/// socket fd, so response, event, and brokered-control writes are all covered.
const CLIENT_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// How often the dropped-files sweep runs after its initial startup pass.
/// Files dropped onto a terminal accumulate under the host's temp directory
/// (see `pragma_core::fs::save_dropped_file`) with nothing else to remove
/// them, so an hourly sweep against `terminalDefaults.droppedFilesMaxAgeMs`
/// bounds both the disk space and how long a dropped file's contents survive.
const DROPPED_FILES_SWEEP_INTERVAL: Duration = Duration::from_hours(1);

/// How long the listener probe waits for each step of its round trip before
/// calling the result inconclusive (never a reason to replace the socket).
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Request id the listener probe sends, so its acknowledgement is recognisable.
const PROBE_REQUEST_ID: &str = "pragma-server-listener-probe";

/// Pause after the OS refuses a thread for a new connection, and the minimum
/// spacing of the log line reporting it.
const THREAD_SPAWN_BACKOFF: Duration = Duration::from_millis(100);
const THREAD_SPAWN_LOG_INTERVAL: Duration = Duration::from_secs(5);

const DETACH_FLAG: &str = "--detach";

/// Runs this process as a stdio relay to an already-running server instead of
/// starting one. See [`relay_stdio`].
const RELAY_FLAG: &str = "--relay";

/// The channel that isolates this server from a differently-built sibling.
///
/// The Pragma app picks the channel (see `instance_channel` in `pty.rs`) and
/// hands it to us via `PRAGMA_SERVER_CHANNEL` when it spawns us, so a dev server
/// and a prod server - and two dev worktrees' servers - resolve different
/// socket/lock/log paths regardless of compile profile. The fallback only
/// applies when the server is launched directly (e.g. `cargo run -p
/// pragma-server`): a debug build derives the same per-worktree
/// `pragma-dev-<hash>` the app would, so a hand-run server in a worktree serves
/// that worktree's app; a release build falls back to the production channel.
fn server_channel() -> String {
    std::env::var("PRAGMA_SERVER_CHANNEL")
        .or_else(|_| std::env::var("PRAGMA_DAEMON_CHANNEL"))
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(default_server_channel)
}

/// Compile-profile fallback channel, matching the app's `instance_channel`: a
/// debug build resolves the per-worktree dev channel from its own workspace
/// root, a release build the stable production channel.
fn default_server_channel() -> String {
    if cfg!(debug_assertions) {
        pragma_protocol::dev_channel(&workspace_root())
    } else {
        pragma_protocol::PROD_CHANNEL.to_string()
    }
}

/// Absolute workspace root this server was compiled in, derived from
/// `CARGO_MANIFEST_DIR` (`<root>/crates/pragma-server`, two ancestors up). It
/// resolves to the same path the app derives from its own manifest, so both
/// hash to the same `pragma-dev-<hash>` channel for a given worktree.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")))
        .to_path_buf()
}

/// This binary's [`pragma_protocol::executable_build_id`], advertised in every
/// hello so the desktop can tell when an update shipped a different server.
static BUILD_ID: OnceLock<Option<String>> = OnceLock::new();

/// Hashes the executable once, at start-up.
///
/// It must be now and not on first use: a desktop update replaces this file
/// while the process keeps running, and hashing the path later would report the
/// *new* binary's identity from the old process — the one lie that would stop
/// the app from ever replacing it.
fn record_build_id() {
    let build_id = std::env::current_exe()
        .and_then(|path| pragma_protocol::executable_build_id(&path))
        .map_err(|error| server_log!("could not hash the server executable: {error}"))
        .ok();
    let _ = BUILD_ID.set(build_id);
}

fn main() -> ExitCode {
    // --- whiteboard render helper (owned by pragma-core's whiteboard_render) ---
    // A one-shot child that runs V8 so a V8 abort can never take the server down.
    // Must stay first: it also registers this binary as the render helper.
    if let Some(code) = pragma_core::whiteboard_render::run_helper_if_requested() {
        std::process::exit(code);
    }
    // --- end whiteboard render helper ---
    diagnostics::install_panic_hook();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Includes the common, harmless case of a duplicate start losing
            // the lock; the pid tells it apart from the running server.
            server_log!(
                "pragma-server (pid {}) stopped: {error}",
                std::process::id()
            );
            ExitCode::FAILURE
        }
    }
}

/// Starts the server (or the stdio relay) and serves until the process ends.
/// Returns only on a start-up failure.
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let paths = server_paths();
    if should_relay() {
        return relay_stdio(&paths.socket);
    }
    record_build_id();
    fs::create_dir_all(&paths.dir)?;
    detach_if_requested(&paths, should_detach())?;
    // Before anything opens an fd, and before any session shell is spawned:
    // children inherit the limit in force at spawn time, so raising it here is
    // what keeps a tab full of tests from hitting the launchd default of 256.
    let open_file_limit = raise_open_file_limit()
        .map_err(|err| server_log!("could not raise the open-file limit: {err}"))
        .ok();
    // Holding the advisory lock is what makes this process *the* server for this
    // channel; everything below (unlinking and rebinding the socket) is only safe
    // once no other server can be doing the same thing concurrently.
    let mut lock = acquire_lock(&paths.lock)?;
    // Record our PID so the app can replace *this* server precisely if it ever
    // turns out to speak an incompatible protocol version (see the hello frame).
    lock.set_len(0)?;
    writeln!(lock, "{}", std::process::id())?;
    lock.flush()?;
    let _lock = lock;
    // Only the lock holder may rotate the shared log; see `rotate_log`.
    diagnostics::rotate_log(&paths.log);
    diagnostics::log_startup(&diagnostics::StartupFacts {
        channel: &paths.channel,
        socket: &paths.socket,
        build_id: BUILD_ID.get().and_then(Option::as_deref),
        open_file_limit,
    });
    take_socket_path(&paths.socket)?;
    // `ipc::bind` makes the server directory owner-only before binding, so the
    // socket is restricted to its owner on every platform.
    let socket = ipc::bind(&paths.socket)?;

    let registry = Arc::new(Registry::new(
        paths.socket.clone(),
        paths.dir.clone(),
        workspace_root(),
    ));
    let core = Arc::new(Core::new(&paths.dir)?);
    diagnostics::exit_on_termination(&registry);
    let mut listener = ServerListener::with_probe(
        paths.socket.clone(),
        socket,
        Arc::new(probe_listener),
        listener::PROBE_INTERVAL,
    )?;
    registry.computer().attach_host(&registry);
    start_watcher_reconciler(&registry);
    start_viewport_lease_sweeper(&registry);
    start_account_token_sync(&registry);
    start_invocation_reconciler(&registry);
    start_dropped_files_sweeper();
    serve(&mut listener, &registry, &core)
}

/// Hands every accepted connection to its own named, supervised thread.
fn serve(listener: &mut ServerListener, registry: &Arc<Registry>, core: &Arc<Core>) -> ! {
    let mut connection: u64 = 0;
    let mut last_spawn_failure_log: Option<Instant> = None;
    let mut spawn_failures_unlogged = 0_u32;
    loop {
        let stream = listener.accept();
        connection = connection.wrapping_add(1);
        let registry = Arc::clone(registry);
        let core = Arc::clone(core);
        let spawned = thread::Builder::new()
            .name(format!("client-{connection}"))
            .spawn(move || {
                panic_guard::run_guarded("a client connection", || {
                    handle_client(stream, &registry, &core);
                });
            });
        if let Err(error) = spawned {
            // EAGAIN: the process is out of threads. `thread::spawn` would
            // panic here and, with `panic = "abort"`, end every session; the
            // refused connection is closed instead and the client retries.
            spawn_failures_unlogged += 1;
            if last_spawn_failure_log.is_none_or(|at| at.elapsed() >= THREAD_SPAWN_LOG_INTERVAL) {
                server_log!(
                    "could not start a thread for a new connection ({error}); closed it \
                     ({spawn_failures_unlogged} refused since the last report, {})",
                    diagnostics::descriptor_usage(),
                );
                last_spawn_failure_log = Some(Instant::now());
                spawn_failures_unlogged = 0;
            }
            thread::sleep(THREAD_SPAWN_BACKOFF);
        }
    }
}

/// Checks the served socket the way a client experiences it: connect, read
/// the hello, send a request that changes nothing — a stray `ControlResult`,
/// which a non-controller connection acknowledges and ignores — and read the
/// acknowledgement. See `listener` for how outcomes are acted on.
fn probe_listener(socket: &Path) -> ProbeOutcome {
    let mut stream = match ipc::connect(socket) {
        Ok(stream) => stream,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return ProbeOutcome::PathMissing;
        }
        Err(error) => return ProbeOutcome::Inconclusive(format!("could not connect: {error}")),
    };
    if let Err(error) = ipc::set_read_timeout(&stream, Some(PROBE_TIMEOUT))
        .and_then(|()| ipc::set_write_timeout(&stream, Some(PROBE_TIMEOUT)))
    {
        return ProbeOutcome::Inconclusive(format!("could not set timeouts: {error}"));
    }
    match read_json_frame::<ServerFrame>(&mut stream) {
        Ok(ServerFrame::Hello(_)) => {}
        Ok(_) => return ProbeOutcome::Inconclusive("the first frame was not a hello".to_string()),
        Err(error) if is_timeout(&error) => {
            return ProbeOutcome::Inconclusive(format!("no hello within {PROBE_TIMEOUT:?}"));
        }
        Err(error) => return ProbeOutcome::ClosedBeforeHello(error.to_string()),
    }
    let mut request = empty_request(RequestKind::ControlResult);
    request.request_id = PROBE_REQUEST_ID.to_string();
    if let Err(error) = write_json_frame(&mut stream, &request) {
        return ProbeOutcome::LostAfterHello(format!("the request could not be sent: {error}"));
    }
    match read_json_frame::<ServerFrame>(&mut stream) {
        Ok(ServerFrame::Response(response)) if response.request_id == PROBE_REQUEST_ID => {
            ProbeOutcome::Healthy
        }
        Ok(_) => ProbeOutcome::Inconclusive("an unexpected reply".to_string()),
        Err(error) if is_timeout(&error) => {
            ProbeOutcome::Inconclusive(format!("no reply within {PROBE_TIMEOUT:?}"))
        }
        Err(error) => ProbeOutcome::LostAfterHello(error.to_string()),
    }
}

/// Whether a protocol read failed only because its deadline passed.
fn is_timeout(error: &ProtocolError) -> bool {
    matches!(
        error,
        ProtocolError::Io(io) if matches!(
            io.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        )
    )
}

/// A request of `kind` with every optional field empty.
fn empty_request(kind: RequestKind) -> RequestFrame {
    RequestFrame {
        request_id: String::new(),
        kind,
        session_id: None,
        worktree_id: None,
        cwd: None,
        cols: None,
        rows: None,
        data: None,
        shell: None,
        rpc: None,
        subscription: None,
        control: None,
        control_result: None,
        env: None,
    }
}

/// Keeps one `pragma-watch` sidecar alive per live agent session.
///
/// A timer rather than an event hook on purpose: watchers are also invalidated
/// by things this server never sees as an event — a watcher crashing, a plugin
/// bundle being replaced, the gateway restarting onto a new ephemeral port —
/// so the reconciler re-derives the whole set instead of trusting a
/// notification to arrive.
fn start_watcher_reconciler(registry: &Arc<Registry>) {
    let registry = Arc::clone(registry);
    panic_guard::start_periodic(
        "watcher-reconciler",
        Duration::ZERO,
        watchers::RECONCILE_INTERVAL,
        move || registry.reconcile_watchers(),
    );
}

/// Restores a terminal's grid when the client that borrowed it goes away.
///
/// A phone holding a viewport lease can vanish without warning — the tunnel
/// drops, iOS suspends the app mid-frame, the user force-quits — and none of
/// those run any client-side cleanup. Only a timer on the host can hand the
/// desktop's terminal back to its own size.
fn start_viewport_lease_sweeper(registry: &Arc<Registry>) {
    let registry = Arc::clone(registry);
    let interval = Duration::from_millis(
        u64::try_from(
            pragma_constants::CONSTANTS
                .terminal_viewport
                .sweep_interval_ms,
        )
        .unwrap_or(5_000),
    );
    panic_guard::start_periodic(
        "viewport-lease-sweeper",
        Duration::ZERO,
        interval,
        move || {
            registry.sweep_viewport_leases();
        },
    );
}

/// How often shared sign-ins are brought onto their newest token between
/// launches. A harness refreshes an OAuth token about once every 8–10 days;
/// syncing every few minutes passes the rotated refresh token on long before
/// another copy needs it.
const ACCOUNT_TOKEN_SYNC_INTERVAL: Duration = Duration::from_mins(5);

fn start_account_token_sync(registry: &Arc<Registry>) {
    let registry = Arc::clone(registry);
    panic_guard::start_periodic(
        "account-token-sync",
        ACCOUNT_TOKEN_SYNC_INTERVAL,
        ACCOUNT_TOKEN_SYNC_INTERVAL,
        move || registry.sync_account_tokens(),
    );
}

/// How long the startup invocation pass waits for the plugin catalog before
/// giving up. A resume callback needs the catalog; running before the sidecar
/// is up would mark every interrupted record failed even though nothing about
/// it was broken.
const INVOCATION_CATALOG_WAIT: Duration = Duration::from_secs(15);

/// Brings back every eligible interrupted agent invocation, including tabs no
/// client currently has mounted. Runs once, shortly after start-up, so a
/// server that a crash or a native-update quit replaced resumes the harness
/// conversations a desktop mount would otherwise have to ask for one by one.
fn start_invocation_reconciler(registry: &Arc<Registry>) {
    let registry = Arc::clone(registry);
    // Idempotent and claim-serialized, so a panicking pass may simply rerun.
    let spawned = panic_guard::spawn_once(
        "invocation-reconciler",
        3,
        panic_guard::default_backoff(),
        move || {
            let interrupted = registry
                .invocations
                .interrupted_and_resumable()
                .is_ok_and(|records| !records.is_empty());
            if interrupted {
                // Wait, bounded, for the plugin sidecar to publish a catalog. The
                // restore itself is claim-serialized and idempotent, so racing the
                // desktop's on-demand call is safe either way.
                let deadline = std::time::Instant::now() + INVOCATION_CATALOG_WAIT;
                while std::time::Instant::now() < deadline {
                    let ready = registry
                        .plugins()
                        .handle_rpc(&serde_json::json!({ "action": "catalog" }))
                        .is_ok_and(|catalog| {
                            catalog["agents"]
                                .as_array()
                                .is_some_and(|agents| !agents.is_empty())
                        });
                    if ready {
                        break;
                    }
                    thread::sleep(Duration::from_millis(500));
                }
            }
            // Also settles startup progress when the store is unavailable or
            // there were no interrupted records.
            registry.reconcile_invocations();
        },
    );
    if let Err(error) = spawned {
        server_log!("could not start the invocation reconciler: {error}");
    }
}

/// Sweeps stale dropped-file directories at startup (covering whatever a prior
/// run or crash left behind) and again on [`DROPPED_FILES_SWEEP_INTERVAL`], so
/// a long-lived server also cleans up drops from sessions that have since
/// ended.
fn start_dropped_files_sweeper() {
    panic_guard::start_periodic(
        "dropped-files-sweeper",
        Duration::ZERO,
        DROPPED_FILES_SWEEP_INTERVAL,
        || pragma_core::fs::cleanup_dropped_files(&std::env::temp_dir()),
    );
}

/// The reading half of a client connection. Dropping it — on every return
/// path of [`handle_client`], and while unwinding from a panic — marks the
/// connection closed and shuts the socket down, so event forwarders stop and
/// the peer sees end-of-file instead of a connection that silently stalls.
struct ClientReader {
    stream: LocalStream,
    /// Shared with any `forward_events` thread spawned for this connection so
    /// it can stop polling as soon as the client is gone, instead of only
    /// noticing on its next write attempt (see `EVENT_STREAM_POLL_INTERVAL`).
    closed: Arc<AtomicBool>,
}

impl Drop for ClientReader {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn handle_client(stream: LocalStream, registry: &Arc<Registry>, core: &Arc<Core>) {
    let mut reader = ClientReader {
        stream,
        closed: Arc::new(AtomicBool::new(false)),
    };
    // Bound every write to this client so a peer that stops reading cannot
    // pin a writer thread (and the mutex it holds) forever — see
    // `CLIENT_WRITE_TIMEOUT`. Reads stay blocking: an idle connection is fine.
    let _ = reader.stream.set_write_timeout(Some(CLIENT_WRITE_TIMEOUT));
    let writer = match reader.stream.try_clone() {
        Ok(stream) => Arc::new(Mutex::new(stream)),
        Err(error) => {
            server_log!(
                "could not serve a new connection: {error} ({})",
                diagnostics::descriptor_usage()
            );
            return;
        }
    };
    // Greet the connection so the app can verify it is talking to a server that
    // speaks its protocol version (and replace it otherwise). Must be the first
    // frame written; the app consumes exactly one hello before any request.
    if let Some(mut writer_guard) = lock_writer(&writer) {
        let hello = ServerFrame::Hello(HelloFrame {
            protocol_version: pragma_protocol::PROTOCOL_VERSION.to_string(),
            build_id: BUILD_ID.get().cloned().flatten(),
        });
        if write_json_frame(&mut *writer_guard, &hello).is_err() {
            return;
        }
    }
    // Peek the first request to decide whether this connection is the
    // controller (RegisterController) or a normal client. The controller loop
    // is structurally different: it only sends ControlResult replies.
    let Some(first) = next_request(&mut reader.stream, registry) else {
        return;
    };
    if matches!(first.kind, RequestKind::RegisterController) {
        // Only the newest desktop handles controls; earlier connections remain
        // available if it closes. Cleanup must remove this exact connection.
        let result = registry.register_controller(Arc::clone(&writer));
        let registered = result.is_ok();
        let response = ServerFrame::Response(ResponseFrame {
            request_id: first.request_id,
            ok: registered,
            error: result.err().map(|error| error.to_string()),
        });
        let acknowledged = lock_writer(&writer)
            .is_some_and(|mut writer| write_frame_or_hang_up(&mut writer, &response));
        if registered && acknowledged {
            controller_reply_loop(&mut reader.stream, registry);
        }
        registry.clear_controller(&writer);
        return;
    }
    let closed = Arc::clone(&reader.closed);
    handle_client_request(first, &writer, registry, core, &closed);
    while let Some(request) = next_request(&mut reader.stream, registry) {
        handle_client_request(request, &writer, registry, core, &closed);
    }
}

/// Locks a connection's writer. A poisoned lock means a thread panicked while
/// writing, possibly mid-frame, so the stream's framing can no longer be
/// trusted: the connection is hung up instead and `None` returned.
fn lock_writer(writer: &Mutex<LocalStream>) -> Option<MutexGuard<'_, LocalStream>> {
    match writer.lock() {
        Ok(guard) => Some(guard),
        Err(poisoned) => {
            let _ = poisoned.into_inner().shutdown(Shutdown::Both);
            None
        }
    }
}

/// Reads frames off `stream` until a JSON request arrives. A binary `Input`
/// frame is written straight to its session via `Registry::write_bytes` and
/// skipped — input is fire-and-forget on the hot path, with no `RequestFrame`
/// or response involved. `Output` frames are never sent by a client and are
/// discarded. Returns `None` once the connection errors, closes, or sends a
/// malformed JSON frame.
fn next_request(stream: &mut LocalStream, registry: &Registry) -> Option<RequestFrame> {
    loop {
        let bytes = match read_frame(stream).ok()? {
            Frame::Json(bytes) => bytes,
            Frame::Input { session_id, data } => {
                if let Err(error) = registry.write_bytes(&session_id, &data) {
                    server_log!("terminal input rejected for session {session_id}: {error}");
                }
                continue;
            }
            Frame::Output { .. } => continue,
        };
        return serde_json::from_slice(&bytes).ok();
    }
}

/// Drains `ControlResult` replies from the controller connection and routes each
/// to its waiting `request_id` in `Registry.pending`. Runs on the connection's
/// own thread until the controller disconnects.
fn controller_reply_loop(stream: &mut LocalStream, registry: &Arc<Registry>) {
    while let Ok(request) = read_json_frame::<RequestFrame>(stream) {
        if let RequestKind::ControlResult = request.kind {
            if let Some(result) = request.control_result {
                registry.route_control_result(&request.request_id, result);
            }
        }
        // Other request kinds from the controller are unexpected and ignored.
    }
}

/// Handles one request frame on a normal (non-controller) connection.
fn handle_client_request(
    request: RequestFrame,
    writer: &Arc<Mutex<LocalStream>>,
    registry: &Arc<Registry>,
    core: &Arc<Core>,
    closed: &Arc<AtomicBool>,
) {
    let is_control = matches!(request.kind, RequestKind::Control);
    // An RPC caller reads until the `Rpc` frame carrying its request id and
    // ignores everything else, so a failure answered with a plain `Response`
    // frame is not an error to it — it is silence, and it waits forever.
    let is_rpc = matches!(request.kind, RequestKind::Rpc);
    let request_id = request.request_id.clone();
    let (response, rpc_response, event_stream, control_rx) =
        match handle_request(request, registry, core) {
            Ok(outcome) => (
                Some(ResponseFrame {
                    request_id: request_id.clone(),
                    ok: true,
                    error: None,
                }),
                None,
                outcome.event_stream,
                outcome.control_rx,
            ),
            Err(HandledRequestError::Rpc(response)) => (None, Some(*response), None, None),
            Err(HandledRequestError::Control(response)) => {
                // Brokered request failed synchronously (e.g. no controller).
                if let Some(mut writer_guard) = lock_writer(writer) {
                    write_frame_or_hang_up(
                        &mut writer_guard,
                        &ServerFrame::ControlResult(response),
                    );
                }
                return;
            }
            Err(error) if is_rpc => (
                None,
                Some(RpcResponseFrame {
                    request_id: request_id.clone(),
                    ok: false,
                    payload: None,
                    error: Some(RpcError {
                        code: pragma_constants::ProtocolErrorCode::InvalidPayload,
                        message: error.to_string(),
                        details: None,
                    }),
                }),
                None,
                None,
            ),
            Err(error) => (
                Some(ResponseFrame {
                    request_id: request_id.clone(),
                    ok: false,
                    error: Some(error.to_string()),
                }),
                None,
                None,
                None,
            ),
        };
    if is_control {
        if let Some(rx) = control_rx {
            // Wait for the controller's reply (bounded by CONTROL_TIMEOUT), then
            // forward it to the CLI as a ServerFrame::ControlResult.
            if let Ok(result) = rx.recv_timeout(CONTROL_TIMEOUT) {
                if let Some(mut writer_guard) = lock_writer(writer) {
                    write_frame_or_hang_up(&mut writer_guard, &ServerFrame::ControlResult(result));
                }
            } else {
                // Timed out or controller dropped — fail clearly and clear
                // the pending slot so it does not leak.
                registry.cancel_pending(&request_id);
                if let Some(mut writer_guard) = lock_writer(writer) {
                    write_frame_or_hang_up(
                        &mut writer_guard,
                        &ServerFrame::ControlResult(ControlResult {
                            ok: false,
                            payload: None,
                            error: Some("Pragma is not running. Launch the app first.".to_string()),
                        }),
                    );
                }
            }
        }
        return;
    }
    if let Some(mut writer_guard) = lock_writer(writer) {
        if let Some(response) = response {
            if !write_frame_or_hang_up(&mut writer_guard, &ServerFrame::Response(response)) {
                return;
            }
        }
        if let Some(response) = rpc_response {
            if !write_frame_or_hang_up(&mut writer_guard, &ServerFrame::Rpc(response)) {
                return;
            }
        }
    }
    if let Some(stream) = event_stream {
        forward_events(
            stream.scrollback,
            stream.rx,
            Arc::clone(writer),
            Arc::clone(registry),
            Arc::clone(closed),
        );
    }
}

fn handle_request(
    request: RequestFrame,
    registry: &Registry,
    core: &Core,
) -> Result<Outcome, HandledRequestError> {
    match request.kind {
        RequestKind::Spawn => spawn_request(request, registry),
        RequestKind::Attach => {
            let session_id = required(request.session_id, "sessionId")?;
            // Only resize when the attacher declares a viewport; a size-less
            // attach (plugin watcher) observes without disturbing the PTY grid.
            let size = request.cols.zip(request.rows);
            let cursor = parse_terminal_cursor(request.data)?;
            let (scrollback, rx) = registry
                .attach(&session_id, size, cursor)
                .map_err(|err| HandledRequestError::Request(err.to_string()))?;
            Ok(Outcome {
                event_stream: Some(EventStream { scrollback, rx }),
                control_rx: None,
            })
        }
        RequestKind::Write => registry
            .write(
                &required(request.session_id, "sessionId")?,
                &required(request.data, "data")?,
            )
            .map(|()| Outcome::default())
            .map_err(|err| HandledRequestError::Request(err.to_string())),
        RequestKind::Resize => registry
            .resize(
                &required(request.session_id, "sessionId")?,
                request.cols.unwrap_or(80),
                request.rows.unwrap_or(24),
            )
            .map(|()| Outcome::default())
            .map_err(|err| HandledRequestError::Request(err.to_string())),
        RequestKind::Kill => registry
            .kill(&required(request.session_id, "sessionId")?)
            .map(|()| Outcome::default())
            .map_err(|err| HandledRequestError::Request(err.to_string())),
        RequestKind::KillForCwd => registry
            .kill_for_cwd(&required(request.data, "data")?)
            .map(|_count| Outcome::default())
            .map_err(|err| HandledRequestError::Request(err.to_string())),
        RequestKind::AgentReport => {
            let payload = serde_json::from_str(&required(request.data, "data")?)
                .map_err(|err| HandledRequestError::Request(err.to_string()))?;
            registry
                .report_agent(payload)
                .map(|()| Outcome::default())
                .map_err(|err| HandledRequestError::Request(err.to_string()))
        }
        RequestKind::AgentMessage
        | RequestKind::AgentDecision
        | RequestKind::AgentAnswer
        | RequestKind::AgentInput
        | RequestKind::AgentInterrupt => {
            handle_agent_publish(&request.kind, request.data, registry)
        }
        RequestKind::SubscribeAgents => {
            let (scrollback, rx) = registry
                .subscribe_agents()
                .map_err(|err| HandledRequestError::Request(err.to_string()))?;
            Ok(Outcome {
                event_stream: Some(EventStream { scrollback, rx }),
                control_rx: None,
            })
        }
        RequestKind::MarkAgentsSeen => {
            registry.mark_agents_seen_for_tab(&required(request.session_id, "sessionId")?);
            Ok(Outcome::default())
        }
        RequestKind::Rpc => Err(HandledRequestError::Rpc(Box::new(handle_rpc_request(
            request, registry, core,
        )?))),
        RequestKind::Subscribe => Ok(Outcome {
            event_stream: Some(subscription_snapshot(request, registry)?),
            control_rx: None,
        }),
        // The controller registers on a connection whose loop is handled in
        // `handle_client` before reaching here. A second `RegisterController`
        // on a non-controller connection is a no-op acknowledgement.
        RequestKind::RegisterController | RequestKind::ControlResult => Ok(Outcome::default()),
        RequestKind::Control => handle_control_request(request, registry),
        RequestKind::PublishWorkspace => {
            let snapshot =
                parse_data::<pragma_protocol::WorkspaceSnapshot>(&required(request.data, "data")?)?;
            registry.publish_workspace(snapshot);
            Ok(Outcome::default())
        }
    }
}

/// Handles the fire-and-forget agent publish frames (message, decision, answer,
/// input, interrupt): parse `data` into the payload and fan it out through the
/// registry.
/// The caller matches these kinds, so any other kind is unreachable.
fn handle_agent_publish(
    kind: &RequestKind,
    data: Option<String>,
    registry: &Registry,
) -> Result<Outcome, HandledRequestError> {
    let data = required(data, "data")?;
    match kind {
        RequestKind::AgentMessage => registry.report_agent_message(parse_data(&data)?),
        RequestKind::AgentDecision => registry.report_agent_decision(parse_data(&data)?),
        RequestKind::AgentAnswer => registry.report_agent_answer(parse_data(&data)?),
        RequestKind::AgentInput => registry.report_agent_input(parse_data(&data)?),
        RequestKind::AgentInterrupt => registry.report_agent_interrupt(parse_data(&data)?),
        // The caller only routes agent publish kinds here; anything else is a
        // routing bug, answered as a bad request rather than a panic.
        other => {
            return Err(HandledRequestError::Request(format!(
                "{other:?} is not an agent publish request"
            )))
        }
    }
    Ok(Outcome::default())
}

/// Deserializes a request's JSON `data` payload, mapping parse failures to a
/// client request error.
fn parse_data<T: serde::de::DeserializeOwned>(data: &str) -> Result<T, HandledRequestError> {
    serde_json::from_str(data).map_err(|err| HandledRequestError::Request(err.to_string()))
}

fn parse_terminal_cursor(data: Option<String>) -> Result<Option<u64>, HandledRequestError> {
    data.map(|value| {
        value
            .parse::<u64>()
            .map_err(|_| HandledRequestError::Request("invalid terminal output cursor".to_string()))
    })
    .transpose()
}

fn handle_ports_rpc(
    request_id: String,
    payload: serde_json::Value,
    registry: &Registry,
) -> Result<RpcResponseFrame, HandledRequestError> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct PortsRequest {
        worktree_ids: Vec<String>,
    }
    let payload = serde_json::from_value::<PortsRequest>(payload)
        .map_err(|error| HandledRequestError::Request(error.to_string()))?;
    Ok(match registry.list_open_ports(&payload.worktree_ids) {
        Ok(ports) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(
                serde_json::to_value(ports)
                    .map_err(|error| HandledRequestError::Request(error.to_string()))?,
            ),
            error: None,
        },
        Err(error) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: pragma_constants::ProtocolErrorCode::Internal,
                message: error.to_string(),
                details: None,
            }),
        },
    })
}

/// Answers "which WSL distributions does *this* host have installed?".
///
/// The desktop app cannot answer it for a worktree it does not own: a project
/// opened over SSH runs its terminals on the remote machine, so probing the
/// desktop's own `wsl.exe` would both hide the remote host's distributions and
/// offer local ones the remote daemon has no way to launch. Routing the probe
/// through the owning daemon makes the answer come from the machine that would
/// actually run the shell.
///
/// A failed probe is reported as an empty list rather than an RPC error: the
/// caller treats "no distributions" and "no WSL here" identically — both hide
/// every WSL affordance — and an error would surface as a dialog the user can
/// do nothing about.
fn handle_wsl_rpc(request_id: String) -> Result<RpcResponseFrame, HandledRequestError> {
    let distros =
        pragma_platform::wsl::list_distros().unwrap_or_else(|_| pragma_platform::wsl::empty_list());
    Ok(RpcResponseFrame {
        request_id,
        ok: true,
        payload: Some(
            serde_json::to_value(distros)
                .map_err(|error| HandledRequestError::Request(error.to_string()))?,
        ),
        error: None,
    })
}

/// Runs one `fanouts` RPC against this host's durable fanout record.
///
/// The typed failure is preserved: its machine-readable code, the member it
/// belongs to, and the finalize stage it stopped at ride in the error details
/// so the CLI, the desktop, and the SDK all branch on the same value.
fn handle_fanout_rpc(
    request_id: String,
    payload: serde_json::Value,
    registry: &Registry,
) -> RpcResponseFrame {
    match crate::fanouts::handle_rpc(registry.fanouts(), registry, payload) {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(failure) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: crate::fanouts::protocol_code(failure.code),
                message: failure.message.clone(),
                details: serde_json::to_value(&failure).ok(),
            }),
        },
    }
}

/// Runs one `computer` RPC. Like fanouts, the typed failure (its code, whether
/// it is retryable, and its hint) rides in the error details, so the CLI, the
/// SDK, and the desktop all branch on the same value.
fn handle_computer_rpc(
    request_id: String,
    payload: serde_json::Value,
    registry: &Registry,
) -> RpcResponseFrame {
    match registry.computer().handle_rpc(registry, payload) {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(failure) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: pragma_core::computer::protocol_code(failure.code),
                message: failure.message.clone(),
                details: serde_json::to_value(&failure).ok(),
            }),
        },
    }
}

fn handle_tabs_rpc(
    request_id: String,
    payload: serde_json::Value,
    registry: &Registry,
) -> Result<RpcResponseFrame, HandledRequestError> {
    let request = serde_json::from_value::<pragma_core::tabs::TabsRequest>(payload)
        .map_err(|error| HandledRequestError::Request(error.to_string()))?;
    let result = match request {
        pragma_core::tabs::TabsRequest::SetAgent {
            tab,
            agent_id,
            title,
        } => registry
            .set_tab_agent(*tab, &agent_id, &title)
            .and(Ok(serde_json::Value::Null)),
        pragma_core::tabs::TabsRequest::SetTitle { tab_id, title } => registry
            .set_agent_tab_title(&tab_id, &title)
            .and(Ok(serde_json::Value::Null)),
        pragma_core::tabs::TabsRequest::ListAgents { tab_ids } => registry
            .tab_agent_metadata(&tab_ids)
            .and_then(|tabs| serde_json::to_value(tabs).map_err(|error| error.to_string())),
        pragma_core::tabs::TabsRequest::OpenTerminal {
            worktree_id,
            request_id,
            title,
        } => registry
            .open_terminal_tab(&worktree_id, &request_id, title.as_deref())
            .map_err(|error| error.to_string())
            .and_then(|tab| serde_json::to_value(tab).map_err(|error| error.to_string())),
        pragma_core::tabs::TabsRequest::Close { tab_id } => registry
            .close_tab(&tab_id)
            .map_err(|error| error.to_string())
            .and(Ok(serde_json::json!({ "ok": true }))),
        pragma_core::tabs::TabsRequest::ListManaged { worktree_ids } => registry
            .managed_tabs_for(&worktree_ids)
            .and_then(|tabs| Ok((tabs, registry.closed_tab_ids()?)))
            .map_err(|error| error.to_string())
            .and_then(|(tabs, closed_tab_ids)| {
                serde_json::to_value(pragma_core::tabs::ManagedTabsResult {
                    tabs,
                    closed_tab_ids,
                })
                .map_err(|error| error.to_string())
            }),
        pragma_core::tabs::TabsRequest::PrepareAgentLaunch {
            tab_id,
            worktree_id,
            agent_id,
            command,
            selection,
        } => registry
            .handle_prepare_agent_launch(agent_resume::PrepareLaunch {
                tab_id,
                worktree_id,
                agent_id,
                command,
                selection,
            })
            .and_then(|prepared| serde_json::to_value(prepared).map_err(|error| error.to_string())),
        pragma_core::tabs::TabsRequest::RestoreAgentSession {
            tab_id,
            worktree_id,
        } => registry
            .handle_restore_agent_session(&tab_id, &worktree_id)
            .and_then(|restored| serde_json::to_value(restored).map_err(|error| error.to_string())),
        pragma_core::tabs::TabsRequest::SessionRestoreStatus => {
            serde_json::to_value(registry.restore.snapshot()).map_err(|error| error.to_string())
        }
        // CLI-internal run lifecycle: only the supervisor `pragma-cli agent run`
        // sends these. A stale run id is an error, never a state change.
        //
        // The start reply is
        // `{ ok: true, env: [[key, value], …], serverBootId }`: the wrapper
        // applies that env to its child, so the execution runs under the
        // account the launch was prepared with even when the shell's own
        // spawn-time env resolved differently or timed out, and it echoes the
        // boot id on `finishRun` so a report from a previous server boot is
        // stale.
        pragma_core::tabs::TabsRequest::StartRun { run_id } => handle_start_run(registry, &run_id),
        pragma_core::tabs::TabsRequest::FinishRun {
            run_id,
            exit_code,
            server_boot_id,
        } => handle_finish_run(registry, &run_id, exit_code, server_boot_id.as_deref()),
        pragma_core::tabs::TabsRequest::FailRun {
            run_id,
            reason,
            server_boot_id,
        } => handle_fail_run(registry, &run_id, &reason, server_boot_id.as_deref()),
    };
    Ok(match result {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(message) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: pragma_constants::ProtocolErrorCode::Internal,
                message,
                details: None,
            }),
        },
    })
}

fn handle_fail_run(
    registry: &Registry,
    run_id: &str,
    reason: &str,
    server_boot_id: Option<&str>,
) -> Result<serde_json::Value, String> {
    registry
        .handle_fail_run(run_id, reason, server_boot_id)
        .map(|()| serde_json::json!({ "ok": true }))
}

fn handle_finish_run(
    registry: &Registry,
    run_id: &str,
    exit_code: Option<i32>,
    server_boot_id: Option<&str>,
) -> Result<serde_json::Value, String> {
    registry
        .handle_finish_run(run_id, exit_code, server_boot_id)
        .map(|()| serde_json::json!({ "ok": true }))
}

fn handle_start_run(registry: &Registry, run_id: &str) -> Result<serde_json::Value, String> {
    registry.handle_start_run(run_id).map(|authorized| {
        serde_json::json!({
            "ok": true,
            "env": authorized.env,
            "serverBootId": authorized.server_boot_id,
        })
    })
}

/// Serves the `sessions` RPC domain: session liveness and viewport ownership.
///
/// These live on the server rather than in `pragma-core` because they are
/// facts about running PTYs, which only exist here.
fn handle_sessions_rpc(
    request_id: String,
    payload: serde_json::Value,
    registry: &Registry,
) -> Result<RpcResponseFrame, HandledRequestError> {
    let request = serde_json::from_value::<pragma_core::sessions::SessionsRequest>(payload)
        .map_err(|error| HandledRequestError::Request(error.to_string()))?;
    let result = match request {
        pragma_core::sessions::SessionsRequest::Info { session_id } => registry
            .session_info(&session_id)
            .map_err(|error| error.to_string())
            .and_then(|info| serde_json::to_value(info).map_err(|error| error.to_string())),
        pragma_core::sessions::SessionsRequest::AcquireViewport {
            session_id,
            cols,
            rows,
        } => registry
            .acquire_viewport(&session_id, cols, rows)
            .map_err(|error| error.to_string())
            .and_then(|lease| serde_json::to_value(lease).map_err(|error| error.to_string())),
        pragma_core::sessions::SessionsRequest::RenewViewport {
            session_id,
            lease_id,
        } => registry
            .renew_viewport(&session_id, &lease_id)
            .map_err(|error| error.to_string())
            .and(Ok(serde_json::json!({ "ok": true }))),
        pragma_core::sessions::SessionsRequest::ReleaseViewport {
            session_id,
            lease_id,
        } => registry
            .release_viewport(&session_id, &lease_id)
            .map_err(|error| error.to_string())
            .and(Ok(serde_json::json!({ "ok": true }))),
        pragma_core::sessions::SessionsRequest::Resize {
            session_id,
            cols,
            rows,
            lease_id,
        } => registry
            .resize_with_lease(&session_id, cols, rows, lease_id.as_deref())
            .map_err(|error| error.to_string())
            .map(|applied| serde_json::json!({ "applied": applied })),
    };
    Ok(match result {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(message) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: pragma_constants::ProtocolErrorCode::Internal,
                message,
                details: None,
            }),
        },
    })
}

/// Routes the RPC domains `pragma-server` answers itself, rather than through
/// `pragma-core`: these are all facts about live PTYs and the tabs around them,
/// which only exist where the sessions do.
fn handle_server_owned_rpc(
    request_id: &str,
    rpc: &pragma_protocol::RpcRequest,
    registry: &Registry,
) -> Option<Result<RpcResponseFrame, HandledRequestError>> {
    match rpc.method {
        ProtocolRpcMethod::Computer => Some(Ok(handle_computer_rpc(
            request_id.to_string(),
            rpc.payload.clone(),
            registry,
        ))),
        ProtocolRpcMethod::Sessions => Some(handle_sessions_rpc(
            request_id.to_string(),
            rpc.payload.clone(),
            registry,
        )),
        ProtocolRpcMethod::Scripts => Some(handle_scripts_rpc(
            request_id.to_string(),
            rpc.payload.clone(),
            registry,
        )),
        ProtocolRpcMethod::Github => Some(Ok(handle_github_rpc(
            request_id.to_string(),
            &rpc.payload,
            registry,
        ))),
        ProtocolRpcMethod::Accounts => Some(Ok(rpc_response(
            request_id.to_string(),
            registry.handle_accounts_rpc(rpc.payload.clone()),
        ))),
        ProtocolRpcMethod::Ai => Some(Ok(rpc_response(
            request_id.to_string(),
            registry
                .handle_ai_rpc(&rpc.payload)
                .map_err(|error| error.to_string()),
        ))),
        _ => None,
    }
}

/// Wraps a domain handler's result in the response frame shape.
fn rpc_response(request_id: String, result: Result<serde_json::Value, String>) -> RpcResponseFrame {
    match result {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(message) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: pragma_constants::ProtocolErrorCode::Internal,
                message,
                details: None,
            }),
        },
    }
}

/// Serves the `github` RPC domain: the host's credential and what it can do.
fn handle_github_rpc(
    request_id: String,
    payload: &serde_json::Value,
    registry: &Registry,
) -> RpcResponseFrame {
    match registry.handle_github_rpc(payload) {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(error) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: pragma_constants::ProtocolErrorCode::Internal,
                message: error.to_string(),
                details: None,
            }),
        },
    }
}

/// Serves the `scripts` RPC domain: a project's named run scripts, and the runs
/// they start.
///
/// On the host rather than in the desktop's React state, so a phone can start a
/// dev server with no desktop window open — and so the "already running" answer
/// is the same one on every device.
fn handle_scripts_rpc(
    request_id: String,
    payload: serde_json::Value,
    registry: &Registry,
) -> Result<RpcResponseFrame, HandledRequestError> {
    let request = serde_json::from_value::<pragma_core::scripts::ScriptsRequest>(payload)
        .map_err(|error| HandledRequestError::Request(error.to_string()))?;
    let result = match request {
        pragma_core::scripts::ScriptsRequest::List { worktree_id } => registry
            .list_scripts(&worktree_id)
            .map_err(|error| error.to_string())
            .and_then(|listing| serde_json::to_value(listing).map_err(|error| error.to_string())),
        pragma_core::scripts::ScriptsRequest::Run {
            worktree_id,
            name,
            request_id: run_request_id,
        } => registry
            .run_script(&worktree_id, &name, &run_request_id)
            .map_err(|error| error.to_string())
            .and_then(|run| serde_json::to_value(run).map_err(|error| error.to_string())),
        pragma_core::scripts::ScriptsRequest::Stop { run_id } => registry
            .stop_script(&run_id)
            .map_err(|error| error.to_string())
            .and(Ok(serde_json::json!({ "ok": true }))),
    };
    Ok(match result {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(message) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: pragma_constants::ProtocolErrorCode::Internal,
                message,
                details: None,
            }),
        },
    })
}

fn handle_rpc_request(
    request: RequestFrame,
    registry: &Registry,
    core: &Core,
) -> Result<RpcResponseFrame, HandledRequestError> {
    let Some(rpc) = request.rpc else {
        return Err(HandledRequestError::Request(
            "missing rpc payload".to_string(),
        ));
    };
    let request_id = request.request_id;
    if matches!(rpc.method, ProtocolRpcMethod::Automations) {
        return Ok(match registry.handle_automation_rpc(rpc.payload) {
            Ok(payload) => RpcResponseFrame {
                request_id,
                ok: true,
                payload: Some(payload),
                error: None,
            },
            Err(error) => RpcResponseFrame {
                request_id,
                ok: false,
                payload: None,
                error: Some(RpcError {
                    code: pragma_constants::ProtocolErrorCode::Internal,
                    message: error.to_string(),
                    details: None,
                }),
            },
        });
    }
    if matches!(rpc.method, ProtocolRpcMethod::Plugins) {
        return Ok(match registry.handle_plugins_rpc(&rpc.payload) {
            Ok(payload) => RpcResponseFrame {
                request_id,
                ok: true,
                payload: Some(payload),
                error: None,
            },
            Err(error) => RpcResponseFrame {
                request_id,
                ok: false,
                payload: None,
                error: Some(RpcError {
                    code: pragma_constants::ProtocolErrorCode::Internal,
                    message: error.to_string(),
                    details: None,
                }),
            },
        });
    }
    if matches!(rpc.method, ProtocolRpcMethod::Tunnel) {
        return Ok(match registry.handle_tunnel_rpc(&rpc.payload) {
            Ok(payload) => RpcResponseFrame {
                request_id,
                ok: true,
                payload: Some(payload),
                error: None,
            },
            Err(error) => RpcResponseFrame {
                request_id,
                ok: false,
                payload: None,
                error: Some(RpcError {
                    code: pragma_constants::ProtocolErrorCode::Internal,
                    message: error.to_string(),
                    details: None,
                }),
            },
        });
    }
    if matches!(rpc.method, ProtocolRpcMethod::Ports) {
        return handle_ports_rpc(request_id, rpc.payload, registry);
    }
    if matches!(rpc.method, ProtocolRpcMethod::Wsl) {
        return handle_wsl_rpc(request_id);
    }
    if matches!(rpc.method, ProtocolRpcMethod::Tabs) {
        return handle_tabs_rpc(request_id, rpc.payload, registry);
    }
    if matches!(rpc.method, ProtocolRpcMethod::Fanouts) {
        return Ok(handle_fanout_rpc(request_id, rpc.payload, registry));
    }
    if let Some(response) = handle_server_owned_rpc(&request_id, &rpc, registry) {
        return response;
    }
    Ok(match core.handle_rpc(rpc.method, rpc.payload) {
        Ok(payload) => RpcResponseFrame {
            request_id,
            ok: true,
            payload: Some(payload),
            error: None,
        },
        Err(error) => RpcResponseFrame {
            request_id,
            ok: false,
            payload: None,
            error: Some(RpcError {
                code: protocol_error_code(&error),
                message: error.to_string(),
                details: None,
            }),
        },
    })
}

/// Spawns one PTY session, exporting any extra env the caller sent (an agent
/// launch's bound accounts).
fn spawn_request(
    request: RequestFrame,
    registry: &Registry,
) -> Result<Outcome, HandledRequestError> {
    let session_id = required(request.session_id, "sessionId")?;
    let worktree_id = required(request.worktree_id, "worktreeId")?;
    let cwd = required(request.cwd, "cwd")?;
    let cols = request.cols.unwrap_or(80);
    let rows = request.rows.unwrap_or(24);
    let env = request.env.unwrap_or_default();
    let (scrollback, rx) = registry
        .spawn_with_env(
            session_id,
            worktree_id,
            cwd,
            cols,
            rows,
            request.shell,
            &env,
        )
        .map_err(|err| HandledRequestError::Request(err.to_string()))?;
    Ok(Outcome {
        event_stream: Some(EventStream { scrollback, rx }),
        control_rx: None,
    })
}

fn handle_control_request(
    request: RequestFrame,
    registry: &Registry,
) -> Result<Outcome, HandledRequestError> {
    let Some(control) = request.control else {
        return Err(HandledRequestError::Request(
            "missing control payload".to_string(),
        ));
    };
    let request_id = request.request_id;
    // An explicit `headless: true` launch bypasses the desktop broker even while
    // a controller is connected, so callers (`pragma-cli agent verify`) can spawn
    // sessions without opening a desktop tab per launch.
    if control.method == pragma_constants::ControlMethod::AgentSessionLaunch
        && control
            .payload
            .get("headless")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    {
        return Err(headless_launch_control_result(registry, control.payload));
    }
    let Some(writer) = registry
        .controller_writer()
        .map_err(|err| HandledRequestError::Request(err.to_string()))?
    else {
        if control.method == pragma_constants::ControlMethod::AgentSessionLaunch {
            return Err(headless_launch_control_result(registry, control.payload));
        }
        return Err(HandledRequestError::Control(app_not_running_result()));
    };
    let rx = registry
        .pending_control(request_id.clone())
        .map_err(|err| HandledRequestError::Request(err.to_string()))?;
    let envelope = ControlEnvelope {
        request_id: request_id.clone(),
        method: control.method,
        payload: control.payload,
    };
    // A failed forward also hangs the controller connection up: its reply loop
    // then unblocks and clears the controller, so the server converges on the
    // "app offline" state instead of brokering onto a corrupt stream.
    let forwarded = lock_writer(&writer).is_some_and(|mut writer_guard| {
        write_frame_or_hang_up(&mut writer_guard, &ServerFrame::Control(envelope))
    });
    if !forwarded {
        registry.cancel_pending(&request_id);
        return Err(HandledRequestError::Control(app_not_running_result()));
    }
    Ok(Outcome {
        event_stream: None,
        control_rx: Some(rx),
    })
}

/// Runs a server-side (headless) agent session launch and wraps the outcome as
/// the control reply for the caller.
fn headless_launch_control_result(
    registry: &Registry,
    payload: serde_json::Value,
) -> HandledRequestError {
    match registry.launch_agent_headless(payload) {
        Ok(payload) => HandledRequestError::Control(ControlResult {
            ok: true,
            payload: Some(payload),
            error: None,
        }),
        Err(error) => HandledRequestError::Control(ControlResult {
            ok: false,
            payload: None,
            error: Some(error),
        }),
    }
}

fn app_not_running_result() -> ControlResult {
    ControlResult {
        ok: false,
        payload: None,
        error: Some("Pragma is not running. Launch the app first.".to_string()),
    }
}

/// Outcome of a normal client request: an event stream to forward, or a control
/// reply channel to await.
#[derive(Default)]
struct Outcome {
    event_stream: Option<EventStream>,
    control_rx: Option<std::sync::mpsc::Receiver<ControlResult>>,
}

enum HandledRequestError {
    Request(String),
    Rpc(Box<RpcResponseFrame>),
    /// A brokered control request failed synchronously (no controller, or the
    /// forward write failed). The CLI receives this as a `ControlResult` frame.
    Control(ControlResult),
}

impl From<String> for HandledRequestError {
    fn from(message: String) -> Self {
        Self::Request(message)
    }
}

impl std::fmt::Display for HandledRequestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Request(message) => formatter.write_str(message),
            Self::Rpc(response) => write!(formatter, "rpc response {}", response.request_id),
            Self::Control(_) => formatter.write_str("control failed"),
        }
    }
}

fn subscription_snapshot(
    request: RequestFrame,
    registry: &Registry,
) -> Result<EventStream, HandledRequestError> {
    let Some(subscription) = request.subscription else {
        return Err(HandledRequestError::Request(
            "missing subscription payload".to_string(),
        ));
    };
    // The filesystem-change stream is backed by a live per-worktree watcher; it
    // needs the worktree id (for delta labeling) and the trusted absolute root
    // (`cwd`) to watch. Other event kinds are not wired to a source yet and
    // return an empty, never-updating snapshot.
    if matches!(subscription.event, ProtocolEventKind::FileChanged) {
        let worktree_id = required(request.worktree_id, "worktreeId")?;
        let root = required(request.cwd, "cwd")?;
        let (scrollback, rx) = registry
            .subscribe_files(worktree_id, &root)
            .map_err(|err| HandledRequestError::Request(err.to_string()))?;
        return Ok(EventStream { scrollback, rx });
    }
    if matches!(subscription.event, ProtocolEventKind::AutomationPending) {
        let (scrollback, rx) = registry
            .subscribe_automation_pending()
            .map_err(|err| HandledRequestError::Request(err.to_string()))?;
        return Ok(EventStream { scrollback, rx });
    }
    if matches!(subscription.event, ProtocolEventKind::AutomationsChanged) {
        let (scrollback, rx) = registry
            .subscribe_automations_changed()
            .map_err(|err| HandledRequestError::Request(err.to_string()))?;
        return Ok(EventStream { scrollback, rx });
    }
    if matches!(subscription.event, ProtocolEventKind::Workspace) {
        let (scrollback, rx) = registry
            .subscribe_workspace()
            .map_err(|err| HandledRequestError::Request(err.to_string()))?;
        return Ok(EventStream { scrollback, rx });
    }
    if matches!(subscription.event, ProtocolEventKind::ComputerActivity) {
        let (scrollback, rx) = registry.computer().subscribe(registry);
        return Ok(EventStream { scrollback, rx });
    }
    if matches!(subscription.event, ProtocolEventKind::Fanouts) {
        let (scrollback, rx) = registry.fanouts().subscribe();
        return Ok(EventStream { scrollback, rx });
    }
    if matches!(subscription.event, ProtocolEventKind::AgentStatus) {
        let (scrollback, rx) = registry
            .subscribe_agent_status()
            .map_err(|err| HandledRequestError::Request(err.to_string()))?;
        return Ok(EventStream { scrollback, rx });
    }
    let (_tx, rx) = std::sync::mpsc::channel();
    Ok(EventStream {
        scrollback: vec![EventFrame::Snapshot {
            subscription: subscription.event,
            payload: serde_json::Value::Array(Vec::new()),
        }],
        rx,
    })
}

struct EventStream {
    scrollback: Vec<EventFrame>,
    rx: Receiver<EventFrame>,
}

fn forward_events(
    scrollback: Vec<EventFrame>,
    rx: Receiver<EventFrame>,
    writer: Arc<Mutex<LocalStream>>,
    registry: Arc<Registry>,
    closed: Arc<AtomicBool>,
) {
    let forwarding = Arc::clone(&writer);
    let spawned = thread::Builder::new()
        .name("event-forwarder".to_string())
        .spawn(move || {
            let hang_up_writer = Arc::clone(&writer);
            let finished = panic_guard::run_guarded("an event forwarder", move || {
                forward_events_until_closed(scrollback, &rx, &writer, &registry, &closed);
            });
            // A forwarder that died mid-stream leaves a client waiting on
            // events that will never come; hang up so it reconnects.
            if finished.is_none() {
                hang_up(&hang_up_writer);
            }
        });
    if let Err(error) = spawned {
        server_log!("could not start an event forwarder ({error}); hung the connection up");
        hang_up(&forwarding);
    }
}

/// Writes `scrollback` and then every live event to the client until the
/// connection closes or the event source goes away.
fn forward_events_until_closed(
    scrollback: Vec<EventFrame>,
    rx: &Receiver<EventFrame>,
    writer: &Arc<Mutex<LocalStream>>,
    registry: &Registry,
    closed: &AtomicBool,
) {
    {
        for event in scrollback {
            // A replayed `Exit` means we attached to a session whose process
            // already ended with no forwarder around to observe it (the app
            // was closed when the shell exited). Reap it now, exactly as the
            // live path below does, so it doesn't sit in the registry forever.
            if let EventFrame::Exit { session_id, .. } = &event {
                registry.remove_exited(session_id);
            }
            if !write_or_hang_up(writer, event) {
                return;
            }
        }
        loop {
            if closed.load(Ordering::Relaxed) {
                break;
            }
            // Poll rather than block on `rx.recv()` so a connection whose
            // client has already disconnected doesn't wait indefinitely on a
            // session that has otherwise gone quiet — see
            // `EVENT_STREAM_POLL_INTERVAL`.
            let event = match rx.recv_timeout(EVENT_STREAM_POLL_INTERVAL) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    // Session subscriber queues disconnect slow consumers rather
                    // than buffering without bound. Close the socket so the
                    // client observes that loss and can reconnect for bounded
                    // scrollback recovery instead of waiting on a silent stream.
                    hang_up(writer);
                    break;
                }
            };
            if let EventFrame::Exit { session_id, .. } = &event {
                // The session's process exited on its own (no `Kill` request
                // ever ran): drop it from the registry now so its PTY master
                // fd and scrollback don't outlive it.
                registry.remove_exited(session_id);
            }
            if !write_or_hang_up(writer, event) {
                break;
            }
        }
    }
}

fn hang_up(writer: &Arc<Mutex<LocalStream>>) {
    if let Some(writer) = lock_writer(writer) {
        let _ = writer.shutdown(Shutdown::Both);
    }
}

/// Writes one event to the client, and on failure shuts the whole connection
/// down. A failed write here is either a dead peer or a timed-out one (see
/// `CLIENT_WRITE_TIMEOUT`); in the timeout case part of a frame may already be
/// on the wire, so the stream's framing can no longer be trusted — no other
/// thread may keep writing responses onto it. Returns whether the write
/// succeeded.
fn write_or_hang_up(writer: &Arc<Mutex<LocalStream>>, event: EventFrame) -> bool {
    let Some(mut writer) = lock_writer(writer) else {
        return false;
    };
    if write_event(&mut writer, event).is_err() {
        let _ = writer.shutdown(Shutdown::Both);
        return false;
    }
    true
}

/// Writes one JSON frame to the client, and on failure shuts the connection
/// down for the same reason as [`write_or_hang_up`]: after a timed-out partial
/// write the stream's framing cannot be trusted. Returns whether the write
/// succeeded.
fn write_frame_or_hang_up(writer: &mut LocalStream, frame: &ServerFrame) -> bool {
    if write_json_frame(writer, frame).is_err() {
        let _ = writer.shutdown(Shutdown::Both);
        return false;
    }
    true
}

/// Writes one event to the client: output goes out as a binary frame (raw bytes,
/// no JSON escaping), while title/exit stay JSON control frames.
fn write_event(writer: &mut LocalStream, event: EventFrame) -> Result<(), ProtocolError> {
    match event {
        EventFrame::Output { session_id, data } => write_output_frame(writer, &session_id, &data),
        other => write_json_frame(writer, &ServerFrame::Event(other)),
    }
}

fn required(value: Option<String>, name: &str) -> Result<String, String> {
    value.ok_or_else(|| format!("missing {name}"))
}

struct ServerPaths {
    dir: PathBuf,
    socket: PathBuf,
    lock: PathBuf,
    /// On Unix `daemonize` redirects the standard streams into it; on Windows
    /// the spawning client opens this same path itself and hands it to the new
    /// process — see `spawn_server` in `pragma-client`. Either way the lock
    /// holder rotates it at start-up.
    log: PathBuf,
    /// The channel the paths were resolved for, logged in the start-up banner.
    channel: String,
}

fn server_paths() -> ServerPaths {
    let channel = server_channel();
    let dir = if cfg!(target_os = "linux") {
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("PRAGMA_APP_DATA_DIR").map(PathBuf::from))
            .unwrap_or_else(default_app_data_dir)
            .join(&channel)
    } else {
        std::env::var_os("PRAGMA_APP_DATA_DIR")
            .map_or_else(default_app_data_dir, PathBuf::from)
            .join(&channel)
    };
    ServerPaths {
        socket: ipc::socket_path_in(&dir),
        lock: ipc::lock_path_in(&dir),
        log: ipc::log_path_in(&dir),
        dir,
        channel,
    }
}

fn should_detach() -> bool {
    std::env::args_os().any(|arg| arg == OsStr::new(DETACH_FLAG))
}

fn should_relay() -> bool {
    std::env::args_os().any(|arg| arg == OsStr::new(RELAY_FLAG))
}

/// Copies this process's stdin and stdout to and from the server's socket,
/// then exits when either side closes.
///
/// This is how a Windows client reaches a server running inside WSL. WSL2 is a
/// virtual machine: it cannot connect to a Windows named pipe, and Windows
/// cannot connect to the Linux `AF_UNIX` socket inside it. What does cross the
/// boundary is a process launched through `wsl.exe`, whose standard streams are
/// ordinary pipes on the Windows side. So the Windows client runs this binary
/// inside the distribution with `--relay`, and gets a byte pipe to the socket.
///
/// Nothing is interpreted here — this is a pipe, and all framing stays in
/// `pragma-protocol`. Notably the socket keeps its owner-only permissions and
/// stays the only entry point, so agent plugins running inside the distribution
/// (`pragma-cli`, the opencode and Claude hooks) connect to it exactly as they
/// do on a native Linux host.
fn relay_stdio(socket: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{Read, Write};

    let to_server = ipc::connect(socket).map_err(|error| {
        format!(
            "relay could not reach the server at {}: {error}",
            socket.display()
        )
    })?;
    let mut from_server = to_server.try_clone()?;

    // stdin -> socket on this thread, socket -> stdout on another: a relay is
    // full duplex, and a terminal is routinely writing and reading at once.
    let downstream = thread::Builder::new()
        .name("relay-downstream".to_string())
        .spawn(move || {
            let mut stdout = std::io::stdout();
            let mut buffer = vec![0_u8; 32 * 1024];
            loop {
                match from_server.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if stdout.write_all(&buffer[..read]).is_err() || stdout.flush().is_err() {
                            break;
                        }
                    }
                }
            }
        })?;

    let mut to_server = to_server;
    let mut stdin = std::io::stdin();
    let mut buffer = vec![0_u8; 32 * 1024];
    loop {
        match stdin.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if to_server.write_all(&buffer[..read]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = to_server.shutdown(Shutdown::Both);
    let _ = downstream.join();
    Ok(())
}

/// Detaches from the launching terminal so the server outlives it.
///
/// On Unix this forks, sets a new session, and redirects the standard streams
/// into the log file. Windows has no `fork`, and the equivalent is applied by
/// whoever spawns us instead: `pragma-client` creates the process with
/// `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW` and hands
/// it the log file as its stdout and stderr, so by the time this runs the
/// process is already detached and its output already redirected. See
/// `spawn_server` in `crates/pragma-client/src/lib.rs`.
#[cfg(unix)]
fn detach_if_requested(
    paths: &ServerPaths,
    should_detach: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if !should_detach {
        return Ok(());
    }

    let stdout = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.log)?;
    let stderr = stdout.try_clone()?;
    daemonize::Daemonize::new()
        .working_directory(&paths.dir)
        .stdout(stdout)
        .stderr(stderr)
        .start()?;
    Ok(())
}

#[cfg(not(unix))]
fn detach_if_requested(
    paths: &ServerPaths,
    should_detach: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if !should_detach {
        return Ok(());
    }
    // The spawning side already detached us and redirected our output; all that
    // is left is the working directory `Daemonize` would have set.
    std::env::set_current_dir(&paths.dir)?;
    Ok(())
}

fn default_app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        // Roaming application data is the Windows equivalent of the per-user
        // data directories used below, and is where Tauri puts the app's data.
        if let Some(app_data) = std::env::var_os("APPDATA") {
            return PathBuf::from(app_data).join("com.pragma.app");
        }
        std::env::var_os("USERPROFILE").map_or_else(std::env::temp_dir, |home| {
            PathBuf::from(home).join("AppData/Roaming/com.pragma.app")
        })
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map_or_else(std::env::temp_dir, PathBuf::from);
        if cfg!(target_os = "macos") {
            home.join("Library/Application Support/com.pragma.app")
        } else {
            home.join(".local/share/com.pragma.app")
        }
    }
}

/// Takes the single-server-per-channel lock, or fails if another server already
/// holds it.
///
/// This is a kernel advisory lock (`flock`) on the lock *file description*, not
/// the mere existence of the file. Existence-based locking was racy in a way
/// that let several servers run at once: a starting server that found a lock
/// file with no socket beside it yet would delete the winner's lock — a window
/// the winner is inside for its whole startup — and then take the lock itself.
/// Both then unlinked and rebound the socket, leaving orphaned servers holding
/// PTYs, watchers, and sidecars for the rest of the login session, each burning
/// its own share of the process fd budget.
///
/// An `flock` has neither problem: it is released automatically when the holder
/// exits (so a crash never leaves a stale lock needing cleanup), and it cannot
/// be stolen by unlinking the path. `daemonize` forks *before* this is called;
/// were that ever reordered, note that a lock taken pre-fork is shared with —
/// not re-acquired by — the child.
fn acquire_lock(lock_path: &Path) -> Result<File, Box<dyn std::error::Error>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    file.try_lock().map_err(|err| {
        format!(
            "pragma-server is already running (lock held at {}): {err}",
            lock_path.display()
        )
    })?;
    Ok(file)
}

/// Clears the socket path for binding, refusing to start if a server is still
/// serving on it.
///
/// The lock and this check cover each other's blind spot. An advisory lock
/// guards a *file*, so anything that unlinks the lock path lets the next process
/// create a fresh file and lock that instead — no longer excluded by the holder.
/// A live socket is the evidence that survives: a server that is actually
/// serving still answers on it whatever happened to its lock file. Conversely a
/// socket file alone proves nothing (a killed server leaves one behind), which
/// is why a refused connection means "stale, unlink it" rather than "in use".
///
/// A deliberate replacement still works, because the app kills the old server
/// before spawning a new one (the `supervisor` module in `pragma-client`) — by the
/// time we probe, nothing answers.
///
/// The probe and the unlink go through `ipc::remove_stale_socket`, never
/// `Path::exists`: on Windows that follows the `AF_UNIX` reparse point, fails
/// with 1920, and reports a leftover socket as absent, so every restart then
/// failed to bind over it with 10022 (#212).
fn take_socket_path(socket: &Path) -> Result<(), Box<dyn std::error::Error>> {
    match ipc::remove_stale_socket(socket) {
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => Err(format!(
            "another pragma-server is already serving on {}",
            socket.display()
        )
        .into()),
        result => Ok(result?),
    }
}

// `remove_stale_files` used to probe the socket and delete a "stale" lock here.
// Both jobs are now handled by `acquire_lock`'s advisory lock, which the kernel
// releases on exit — see the race it removes, documented there.

#[cfg(test)]
mod tests {
    use std::net::Shutdown;
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use pragma_core::Core;
    use pragma_platform::ipc::{LocalListener, LocalStream};
    use pragma_protocol::{
        read_json_frame, write_json_frame, ControlMethod, ControlRequest, ControlResult,
        RequestFrame, RequestKind, ServerFrame,
    };
    use serde_json::json;

    use super::{
        acquire_lock, handle_client, handle_tabs_rpc, probe_listener, take_socket_path, Registry,
    };

    fn request(kind: RequestKind) -> RequestFrame {
        RequestFrame {
            request_id: uuid::Uuid::new_v4().to_string(),
            kind,
            session_id: None,
            worktree_id: None,
            cwd: None,
            cols: None,
            rows: None,
            data: None,
            shell: None,
            rpc: None,
            subscription: None,
            control: None,
            control_result: None,
            env: None,
        }
    }

    fn desktop_connection(
        registry: &Arc<Registry>,
        core: &Arc<Core>,
    ) -> (LocalStream, thread::JoinHandle<()>) {
        let (mut client, server) = LocalStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let registry = Arc::clone(registry);
        let core = Arc::clone(core);
        let serving = thread::spawn(move || handle_client(server, &registry, &core));
        assert!(matches!(
            read_json_frame::<ServerFrame>(&mut client).unwrap(),
            ServerFrame::Hello(_)
        ));
        let request = request(RequestKind::RegisterController);
        write_json_frame(&mut client, &request).unwrap();
        let ServerFrame::Response(registered) = read_json_frame(&mut client).unwrap() else {
            panic!("controller registration must be acknowledged");
        };
        assert!(registered.ok);
        assert_eq!(registered.request_id, request.request_id);
        (client, serving)
    }

    fn disconnect_desktop((client, serving): (LocalStream, thread::JoinHandle<()>)) {
        client.shutdown(Shutdown::Both).unwrap();
        drop(client);
        serving.join().unwrap();
    }

    #[test]
    fn desktop_connections_survive_both_orders_of_disconnect() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(Registry::new(
            dir.path().join("daemon.sock"),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
        ));
        let core = Arc::new(Core::new(dir.path()).unwrap());
        let original = desktop_connection(&registry, &core);
        let mut replacement = desktop_connection(&registry, &core);

        // The older app closes after the replacement registered.
        disconnect_desktop(original);
        assert!(
            registry
                .computer()
                .snapshot(registry.as_ref())
                .desktop_connected
        );

        // A temporary newer app closes, leaving that replacement alive.
        let temporary = desktop_connection(&registry, &core);
        disconnect_desktop(temporary);
        assert!(
            registry
                .computer()
                .snapshot(registry.as_ref())
                .desktop_connected
        );

        // Broker a real wire request to the surviving desktop, not just a
        // registry pointer that looks connected but cannot handle controls.
        let (mut caller, server) = LocalStream::pair().unwrap();
        caller
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let server_registry = Arc::clone(&registry);
        let serving = thread::spawn(move || handle_client(server, &server_registry, &core));
        let _: ServerFrame = read_json_frame(&mut caller).unwrap();
        let mut control = request(RequestKind::Control);
        control.control = Some(ControlRequest {
            method: ControlMethod::WorktreesList,
            payload: serde_json::json!({}),
        });
        write_json_frame(&mut caller, &control).unwrap();
        let ServerFrame::Control(forwarded) = read_json_frame(&mut replacement.0).unwrap() else {
            panic!("surviving desktop must receive the control");
        };
        assert_eq!(forwarded.request_id, control.request_id);
        let mut reply = request(RequestKind::ControlResult);
        reply.request_id = forwarded.request_id;
        reply.control_result = Some(ControlResult {
            ok: true,
            payload: Some(serde_json::json!({"survivingDesktop":true})),
            error: None,
        });
        write_json_frame(&mut replacement.0, &reply).unwrap();
        let ServerFrame::ControlResult(result) = read_json_frame(&mut caller).unwrap() else {
            panic!("caller must receive the desktop reply");
        };
        assert!(result.ok);
        assert_eq!(
            result.payload,
            Some(serde_json::json!({"survivingDesktop":true}))
        );
        caller.shutdown(Shutdown::Both).unwrap();
        serving.join().unwrap();
        disconnect_desktop(replacement);
        assert!(
            !registry
                .computer()
                .snapshot(registry.as_ref())
                .desktop_connected
        );
    }

    /// A registry with one published project, worktree, and terminal tab.
    fn published_registry(dir: &std::path::Path, cwd: &str) -> Registry {
        use pragma_constants::{Project, Tab, TabKind, WorkspaceSnapshot, Worktree};

        let registry = Registry::new(
            dir.join("daemon.sock"),
            dir.to_path_buf(),
            std::path::PathBuf::new(),
        );
        registry.publish_workspace(WorkspaceSnapshot {
            projects: vec![Project {
                id: "project-1".to_string(),
                name: "sandbox".to_string(),
                path: cwd.to_string(),
                icon_emoji: None,
                order_index: 0,
                created_at: "2026-01-01 00:00:00".to_string(),
                is_git: true,
            }],
            worktrees: vec![Worktree {
                id: "worktree-main".to_string(),
                project_id: "project-1".to_string(),
                parent_id: None,
                branch: "main".to_string(),
                title: None,
                path: cwd.to_string(),
                is_main: true,
                hidden: false,
                created_at: "2026-01-01 00:00:00".to_string(),
            }],
            tabs: vec![Tab {
                id: "tab-1".to_string(),
                project_id: "project-1".to_string(),
                worktree_id: "worktree-main".to_string(),
                kind: TabKind::Terminal,
                title: None,
                url: None,
                file_path: None,
                diff_side: None,
                diff_commit: None,
                pr_number: None,
                plugin_id: None,
                plugin_view_id: None,
                plugin_payload: None,
                plugin_dedupe_key: None,
                whiteboard_id: None,
                agent_id: None,
                fanout_id: None,
                fanout_member_id: None,
                user_renamed: false,
                shell: None,
                order_index: 0,
                created_at: "2026-01-01 00:00:00".to_string(),
            }],
        });
        registry
    }

    /// An active invocation on the published tab with a known conversation.
    fn active_invocation(registry: &Registry, cwd: &str) -> String {
        let run_id = registry
            .prepare_invocation(
                "tab-1",
                "worktree-main",
                "project-1",
                cwd,
                "pragma.claude-code",
                &["claude".to_string()],
                pragma_constants::AgentLaunchSelection {
                    model_id: None,
                    reasoning_id: None,
                    mode_id: None,
                    permission_mode_id: None,
                    slash_command: None,
                },
                None,
                Vec::new(),
            )
            .expect("prepare");
        registry.invocations.start(&run_id).expect("start");
        registry
            .invocations
            .set_harness_session_id(&run_id, "harness-1")
            .expect("session id");
        run_id
    }

    /// The CLI's `agent report session-id --clear` wire shape, through the
    /// real frame handler: `clearHarnessSessionId` clears the execution's
    /// stored conversation so nothing auto-resumes it.
    #[test]
    fn an_agent_report_clear_op_clears_the_execution() {
        use super::{handle_request, Outcome};
        use pragma_protocol::{RequestFrame, RequestKind};

        let dir = tempfile::tempdir().expect("tempdir");
        let cwd = dir.path().to_string_lossy().into_owned();
        let registry = published_registry(dir.path(), &cwd);
        let run_id = active_invocation(&registry, &cwd);

        let request = RequestFrame {
            request_id: "report-1".to_string(),
            kind: RequestKind::AgentReport,
            session_id: None,
            worktree_id: None,
            cwd: None,
            cols: None,
            rows: None,
            data: Some(
                json!({
                    "agent": "claude-code",
                    "worktreeId": "worktree-main",
                    "tabId": "tab-1",
                    "status": null,
                    "clearHarnessSessionId": true,
                    "agentRunId": run_id,
                })
                .to_string(),
            ),
            shell: None,
            rpc: None,
            subscription: None,
            control: None,
            control_result: None,
            env: None,
        };
        let outcome: Outcome = handle_request(
            request,
            &registry,
            &pragma_core::Core::new(dir.path()).expect("core"),
        )
        .ok()
        .expect("the clear report is handled");

        assert!(
            outcome.event_stream.is_none(),
            "a report is fire-and-forget"
        );
        assert_eq!(
            registry
                .invocations
                .record(&run_id)
                .expect("read")
                .expect("exists")
                .harness_session_id,
            None,
            "the wire clear reached the store"
        );
    }

    /// The exact `tabs` RPC shapes the desktop and the CLI send, through the
    /// real handler: an unknown agent fails the prepare (never a silent
    /// untracked launch), no record means `{restored:false}`, and a stale run
    /// lifecycle op is an error.
    #[test]
    fn tabs_agent_session_ops_answer_the_contract_shapes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry = Registry::new(
            dir.path().join("daemon.sock"),
            dir.path().to_path_buf(),
            std::path::PathBuf::new(),
        );

        let prepared = handle_tabs_rpc(
            "r1".to_string(),
            json!({
                "action": "prepareAgentLaunch",
                "tabId": "tab-1",
                "worktreeId": "worktree-1",
                "agentId": "pragma.claude-code",
                "command": ["claude"],
                "selection": null,
            }),
            &registry,
        )
        .ok()
        .expect("a response");
        assert!(!prepared.ok, "an unknown worktree cannot be prepared");
        assert!(prepared.payload.is_none());

        let restore = handle_tabs_rpc(
            "r2".to_string(),
            json!({
                "action": "restoreAgentSession",
                "tabId": "tab-1",
                "worktreeId": "worktree-1",
            }),
            &registry,
        )
        .ok()
        .expect("a response");
        assert!(restore.ok);
        assert_eq!(restore.payload.expect("payload")["restored"], json!(false));

        for action in ["startRun", "finishRun"] {
            let response = handle_tabs_rpc(
                "r3".to_string(),
                json!({ "action": action, "runId": "missing" }),
                &registry,
            )
            .ok()
            .expect("a response");
            assert!(!response.ok, "{action} for an unknown run is rejected");
        }
    }

    #[test]
    fn a_second_server_cannot_take_a_held_lock() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lock_path = dir.path().join("server.lock");

        let held = acquire_lock(&lock_path).expect("the first server takes the lock");
        assert!(
            acquire_lock(&lock_path).is_err(),
            "a second server must not run alongside the lock holder",
        );

        // Releasing hands the channel to the next server, exactly as process exit
        // does — no stale lock file to clean up first.
        //
        // Retried rather than asserted outright, because `cargo test` runs the
        // whole suite in one process and sibling tests spawn shells: a `fork` any
        // one of them makes while this lock is open briefly duplicates the fd, and
        // the lock outlives our `drop` until that child reaches `execve` and
        // O_CLOEXEC closes the copy. That is a test-harness artifact, not a
        // server one — in production the only process that forks while holding
        // this fd is the running server, which is exactly who should be blocking
        // us. (Verified separately: a PTY child does *not* keep the lock alive
        // past its exec, so session shells cannot pin a dead server's lock.)
        drop(held);
        let deadline = Instant::now() + Duration::from_secs(5);
        let next = loop {
            match acquire_lock(&lock_path) {
                Ok(lock) => break lock,
                Err(error) => assert!(
                    Instant::now() < deadline,
                    "the lock should be free once the holder exits: {error}",
                ),
            }
            thread::sleep(Duration::from_millis(10));
        };
        drop(next);
    }

    /// A server that is still serving must keep its socket even if its lock file
    /// was unlinked — the case an advisory lock alone cannot see, and the shape
    /// of the original bug: the deleted `remove_stale_files` removed a "stale"
    /// lock whose owner was mid-startup, after which both processes bound the
    /// socket and the loser kept running with PTYs, watchers, and sidecars.
    #[test]
    fn a_live_socket_blocks_a_second_server_even_with_no_lock_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_path = dir.path().join("daemon.sock");
        let _serving = LocalListener::bind(&socket_path).expect("the first server binds");

        assert!(
            take_socket_path(&socket_path).is_err(),
            "a socket that still answers must not be unlinked and rebound",
        );
        assert!(
            pragma_platform::ipc::socket_entry_exists(&socket_path).expect("probe"),
            "the running server's socket must be left in place",
        );
    }

    /// The other half: a socket file with nobody behind it is debris from a
    /// killed server, and must not wedge startup forever.
    #[test]
    fn a_dead_socket_file_is_cleared_for_rebinding() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_path = dir.path().join("daemon.sock");
        std::fs::write(&socket_path, b"").expect("leave socket debris behind");

        take_socket_path(&socket_path).expect("a socket nobody answers on is stale");
        assert!(!socket_path.exists(), "the stale socket should be unlinked");
    }

    /// The #212 restart path with a real socket rather than a stand-in file: a
    /// server that died leaves its socket entry behind (on Windows, a reparse
    /// point that `Path::exists` reports as absent). The next start must clear
    /// it and bind again rather than failing every restart with 10022.
    #[test]
    fn a_dead_servers_real_socket_is_cleared_and_rebound() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_path = dir.path().join("server").join("daemon.sock");
        drop(pragma_platform::ipc::bind(&socket_path).expect("the first server binds"));
        pragma_platform::ipc::wait_until_unanswered(
            &socket_path,
            std::time::Duration::from_secs(5),
        )
        .expect("the dropped listener stops answering");

        take_socket_path(&socket_path).expect("a socket nobody answers on is stale");
        let _listener =
            pragma_platform::ipc::bind(&socket_path).expect("the next server binds the same path");
    }

    /// A leftover lock file must not block startup. The previous
    /// `create_new(true)` lock treated *any* existing file as a running server,
    /// so a crashed or `SIGKILL`ed server left a file that made every subsequent
    /// start fail until something deleted it — which is what motivated the
    /// stale-file cleanup that in turn caused the multi-server race.
    #[test]
    fn a_leftover_lock_file_from_a_dead_server_does_not_block_startup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lock_path = dir.path().join("server.lock");
        std::fs::write(&lock_path, "4242\n").expect("leave a lock file behind");

        let _lock = acquire_lock(&lock_path).expect("an unlocked leftover file is not a holder");
    }

    /// The production listener probe completes its round trip against the
    /// real connection handler and changes nothing: a stray `ControlResult`
    /// on an ordinary connection is acknowledged and ignored.
    #[test]
    fn the_listener_probe_round_trips_against_a_real_server() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("daemon.sock");
        let listener = pragma_platform::ipc::bind(&socket).unwrap();
        let registry = Arc::new(Registry::new(
            socket.clone(),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
        ));
        let core = Arc::new(Core::new(dir.path()).unwrap());
        let serving = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_client(stream, &registry, &core);
        });
        assert_eq!(probe_listener(&socket), super::ProbeOutcome::Healthy);
        serving.join().unwrap();
        assert_eq!(
            probe_listener(&dir.path().join("missing.sock")),
            super::ProbeOutcome::PathMissing
        );
    }
}

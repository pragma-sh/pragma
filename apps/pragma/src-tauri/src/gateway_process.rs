//! Desktop-side supervision of the local `pragma-gateway` process.
//!
//! The gateway serves paired phones, the in-webview plugin SDK, and the
//! `PRAGMA_GATEWAY_*` environment of every Pragma terminal. The desktop starts
//! it beside the managed server and keeps it running, under four rules:
//!
//! - **One start at a time.** A gateway that is still starting (a debug build
//!   compiling it through `cargo run`, say) is waited on, never duplicated by
//!   the next terminal spawn.
//! - **Failures back off.** A start that did not come up schedules the next one
//!   on a growing, jittered delay; until then callers fail fast instead of each
//!   blocking for the full readiness timeout and spawning another process.
//! - **An exit is noticed.** The thread reaping the child restarts the gateway
//!   with the same backoff when it exits, unless a healthy one is already
//!   serving the socket.
//! - **Only a verified gateway is killed.** Token regeneration kills the
//!   process the discovery file names only after the gateway answering on its
//!   port proves it is that same instance, and the pid still names a
//!   `pragma-gateway` binary — a recycled pid is never signalled.
//!
//! The gateway writes nothing of its own to disk except through stdout/stderr,
//! which the desktop points at `gateway.log`; that file is capped here, on
//! every start.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pragma_constants::CONSTANTS;
use pragma_platform::process;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::pty::{cargo_executable, sidecar_executable, workspace_root};
use crate::reconnect::{retry_delay, ReconnectPolicy};

const GATEWAY_READY_TIMEOUT: Duration = Duration::from_secs(5);
const GATEWAY_READY_POLL: Duration = Duration::from_millis(100);
/// Backoff between gateway (re)starts that did not come up healthy.
const GATEWAY_RESTART: ReconnectPolicy = ReconnectPolicy {
    initial: Duration::from_secs(1),
    max: Duration::from_mins(5),
    stable_after: Duration::from_mins(1),
};
/// How long a spawned gateway counts as "still starting". A debug build
/// compiles the gateway first, which can take minutes on a cold cache.
const GATEWAY_STARTUP_GRACE: Duration = if cfg!(debug_assertions) {
    Duration::from_mins(3)
} else {
    Duration::from_secs(15)
};
/// `gateway.log` is rotated to `gateway.log.1` once it grows past this.
const GATEWAY_LOG_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// The binary name a verified gateway pid must still carry.
const GATEWAY_PROCESS_NAME: &str = "pragma-gateway";

/// Connection details for the local HTTP gateway, returned to the frontend so
/// in-webview clients (e.g. the plugin SDK bridge) can call the HTTP API.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayConnectionInfo {
    /// Gateway HTTP origin, e.g. `http://127.0.0.1:49152`.
    pub base_url: String,
    /// Bearer token expected in the gateway's authorization header.
    pub token: String,
}

/// The fields of `gateway.json` the desktop reads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Discovery {
    port: u16,
    #[serde(default)]
    token: String,
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    protocol_version: String,
    /// Random per-process id the gateway also reports from `/v1/health`;
    /// absent from gateways that predate it.
    #[serde(default)]
    instance_id: Option<String>,
}

#[derive(Default)]
struct SupervisorState {
    /// When the gateway this desktop spawned started, while it is still running.
    running_since: Option<Instant>,
    /// Bumped on every spawn, so a late exit of a replaced gateway cannot
    /// clear the state of the one that replaced it.
    generation: u64,
    /// Consecutive starts that did not come up healthy (or exits soon after).
    failures: u32,
    /// Earliest moment another start may be attempted.
    next_attempt_at: Option<Instant>,
    /// A delayed restart is already queued by the exit watcher.
    restart_queued: bool,
}

/// Starts, monitors, and restarts the gateway for one managed-local socket.
/// Cheap to clone: every clone shares the same supervision state.
#[derive(Clone)]
pub struct GatewaySupervisor {
    socket_path: PathBuf,
    /// The app's bundled resource directory, where the staged Pragma Go web
    /// bundle lives (`--web-root`).
    resource_dir: Option<PathBuf>,
    state: Arc<Mutex<SupervisorState>>,
}

impl GatewaySupervisor {
    /// A supervisor for the gateway that fronts `socket_path`.
    pub fn new(socket_path: PathBuf, resource_dir: Option<PathBuf>) -> Self {
        Self {
            socket_path,
            resource_dir,
            state: Arc::new(Mutex::new(SupervisorState::default())),
        }
    }

    fn discovery_path(&self) -> PathBuf {
        self.socket_path
            .with_file_name(CONSTANTS.gateway.discovery_file.as_str())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SupervisorState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ensures a healthy gateway serves the socket, starting one when needed.
    ///
    /// Returns at once when a healthy gateway already answers, and fails fast
    /// (without spawning) while a previous failure's backoff is running. A
    /// gateway this desktop already started is waited on rather than
    /// duplicated. Blocks for at most the readiness timeout, so call it off
    /// the main thread.
    pub fn ensure(&self) -> AppResult<()> {
        let discovery_path = self.discovery_path();
        if discovery_healthy(&discovery_path) {
            self.mark_healthy();
            return Ok(());
        }
        let should_spawn = {
            let mut state = self.lock();
            let starting = state
                .running_since
                .is_some_and(|since| since.elapsed() < GATEWAY_STARTUP_GRACE);
            if starting && state.failures > 0 {
                // It already missed one readiness window (a cold `cargo run`
                // compile, say): do not hold another caller for a full one.
                return Err(AppError::Daemon(
                    "pragma-gateway is still starting".to_string(),
                ));
            } else if starting {
                None
            } else if let Some(wait) = state
                .next_attempt_at
                .and_then(|at| at.checked_duration_since(Instant::now()))
            {
                return Err(AppError::Daemon(format!(
                    "pragma-gateway is not running; next start attempt in {}s",
                    wait.as_secs().max(1)
                )));
            } else {
                state.running_since = Some(Instant::now());
                state.generation = state.generation.wrapping_add(1);
                Some(state.generation)
            }
        };
        if let Some(generation) = should_spawn {
            if let Err(error) = self.spawn(generation) {
                self.record_failure();
                return Err(error);
            }
        }
        match wait_for_ready(&discovery_path) {
            Ok(()) => {
                self.mark_healthy();
                Ok(())
            }
            Err(error) => {
                self.record_failure();
                Err(error)
            }
        }
    }

    /// Ensures the gateway is running and returns its connection info so the
    /// frontend (e.g. the plugin SDK bridge) can talk to the local HTTP API.
    pub fn connection_info(&self) -> AppResult<GatewayConnectionInfo> {
        self.ensure()?;
        let discovery = read_discovery(&self.discovery_path())
            .ok_or_else(|| AppError::Daemon("gateway discovery file is unreadable".to_string()))?;
        if discovery.token.is_empty() {
            return Err(AppError::Daemon(
                "gateway discovery file has no token".to_string(),
            ));
        }
        Ok(GatewayConnectionInfo {
            base_url: format!("http://127.0.0.1:{}", discovery.port),
            token: discovery.token,
        })
    }

    /// Regenerates the gateway bearer token: kills the running gateway (once
    /// verified), deletes the persistent token file plus the stale discovery
    /// file, then respawns so a fresh token is minted. Devices paired with the
    /// old token are rejected until they re-pair.
    ///
    /// Fails, changing nothing, unless the old gateway is proven stopped: it
    /// holds the old token in memory, so reporting success while it still
    /// runs would leave every paired device authorized.
    pub fn regenerate_token(&self) -> AppResult<GatewayConnectionInfo> {
        let discovery_path = self.discovery_path();
        stop_verified_gateway(&discovery_path).map_err(|reason| {
            AppError::Daemon(format!(
                "could not regenerate the gateway token: {reason}; try again"
            ))
        })?;
        let token_path = self
            .socket_path
            .with_file_name(CONSTANTS.gateway.token_file.as_str());
        let _ = std::fs::remove_file(&token_path);
        let _ = std::fs::remove_file(&discovery_path);
        // A deliberate restart is not a failure: start now, not after backoff.
        {
            let mut state = self.lock();
            state.next_attempt_at = None;
            state.running_since = None;
            state.failures = 0;
        }
        self.connection_info()
    }

    fn mark_healthy(&self) {
        let mut state = self.lock();
        state.failures = 0;
        state.next_attempt_at = None;
    }

    fn record_failure(&self) {
        let mut state = self.lock();
        state.failures = state.failures.saturating_add(1);
        let delay = retry_delay(GATEWAY_RESTART, state.failures, rand::random::<f64>());
        state.next_attempt_at = Some(Instant::now() + delay);
        if state.failures == 1 {
            log::warn!("pragma-gateway did not start; retrying in {delay:?}");
        }
    }

    fn spawn(&self, generation: u64) -> AppResult<()> {
        let mut command = if cfg!(debug_assertions) {
            let mut command = Command::new(cargo_executable());
            command.args(["run", "-p", "pragma-gateway", "--", "--socket"]);
            command.arg(&self.socket_path);
            command.current_dir(workspace_root());
            command
        } else {
            let mut command = Command::new(sidecar_executable("pragma-gateway"));
            command.arg("--socket").arg(&self.socket_path);
            command
        };
        // Where the gateway serves the Pragma Go web app from. A dev build has
        // no staged bundle, and a release install whose resources are missing
        // simply serves no `/web` — neither case stops the gateway.
        if let Some(web_root) = self.resource_dir.as_deref().map(web_bundle_dir) {
            if web_root.is_dir() {
                command.arg("--web-root").arg(web_root);
            }
        }
        command.stdin(Stdio::null());
        process::hide_console(&mut command);
        let log_path = gateway_log_path(&self.socket_path);
        rotate_log(&log_path, GATEWAY_LOG_MAX_BYTES);
        if let Ok(log_file) = OpenOptions::new().create(true).append(true).open(&log_path) {
            if let Ok(stderr) = log_file.try_clone() {
                command.stdout(log_file).stderr(stderr);
            }
        } else {
            command.stdout(Stdio::null()).stderr(Stdio::null());
        }
        let mut child = command.spawn()?;
        let supervisor = self.clone();
        let watcher = thread::Builder::new()
            .name("pragma-gateway-watch".to_string())
            .spawn(move || {
                let status = child.wait();
                supervisor.on_exit(generation, &status);
            });
        if let Err(error) = watcher {
            log::warn!("could not watch the pragma-gateway process: {error}");
        }
        Ok(())
    }

    /// The gateway this desktop started has exited. Restart it after the
    /// backoff unless another healthy gateway is serving the socket by then.
    fn on_exit(&self, generation: u64, status: &std::io::Result<std::process::ExitStatus>) {
        let queue_restart = {
            let mut state = self.lock();
            if state.generation != generation {
                // A newer gateway replaced this one (token regeneration).
                return;
            }
            let ran_for = state.running_since.take().map(|since| since.elapsed());
            if ran_for.is_some_and(|ran| ran >= GATEWAY_RESTART.stable_after) {
                state.failures = 0;
            }
            state.failures = state.failures.saturating_add(1);
            let delay = retry_delay(GATEWAY_RESTART, state.failures, rand::random::<f64>());
            state.next_attempt_at = Some(Instant::now() + delay);
            let queue = !state.restart_queued;
            state.restart_queued = true;
            match status {
                Ok(status) => log::warn!("pragma-gateway exited ({status}); restart in {delay:?}"),
                Err(error) => {
                    log::warn!("pragma-gateway wait failed ({error}); restart in {delay:?}");
                }
            }
            queue.then_some(delay)
        };
        let Some(delay) = queue_restart else {
            return;
        };
        let supervisor = self.clone();
        let restart = thread::Builder::new()
            .name("pragma-gateway-restart".to_string())
            .spawn(move || {
                thread::sleep(delay);
                {
                    // The wait was this restart's backoff; do not be refused by it.
                    let mut state = supervisor.lock();
                    state.restart_queued = false;
                    state.next_attempt_at = None;
                }
                if let Err(error) = supervisor.ensure() {
                    log::debug!("pragma-gateway restart did not come up: {error}");
                }
            });
        if let Err(error) = restart {
            self.lock().restart_queued = false;
            log::warn!("could not schedule a pragma-gateway restart: {error}");
        }
    }
}

/// Where the staged Pragma Go web bundle sits inside the resource directory.
///
/// Tauri lays resources out differently per bundle format — some put them at
/// the resource root, others under a `resources/` sub-directory — so both are
/// probed so every package format finds the web bundle.
fn web_bundle_dir(resource_dir: &Path) -> PathBuf {
    let relative = Path::new(CONSTANTS.gateway.web.resource_dir.as_str());
    [
        resource_dir.join(relative),
        resource_dir.join("resources").join(relative),
    ]
    .into_iter()
    .find(|candidate| candidate.is_dir())
    .unwrap_or_else(|| resource_dir.join(relative))
}

fn gateway_log_path(socket_path: &Path) -> PathBuf {
    socket_path.with_file_name("gateway.log")
}

/// Moves `path` to `<path>.1` (replacing an older one) once it exceeds
/// `max_bytes`, so a gateway that logs in a loop cannot fill the disk.
/// Best-effort: a failed rotation leaves the log where it is.
fn rotate_log(path: &Path, max_bytes: u64) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return;
    };
    if metadata.len() <= max_bytes {
        return;
    }
    let mut rotated = path.as_os_str().to_owned();
    rotated.push(".1");
    if let Err(error) = std::fs::rename(path, PathBuf::from(rotated)) {
        log::warn!("could not rotate {}: {error}", path.display());
    }
}

fn read_discovery(path: &Path) -> Option<Discovery> {
    let contents = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&contents).ok()
}

fn wait_for_ready(path: &Path) -> AppResult<()> {
    let deadline = Instant::now() + GATEWAY_READY_TIMEOUT;
    while Instant::now() < deadline {
        if discovery_healthy(path) {
            return Ok(());
        }
        thread::sleep(GATEWAY_READY_POLL);
    }
    Err(AppError::Daemon(format!(
        "gateway did not write discovery file at {}",
        path.display()
    )))
}

/// True when the discovery file names a live gateway speaking this build's
/// protocol, with a token, that answers its health probe.
pub(crate) fn discovery_healthy(path: &Path) -> bool {
    let Some(discovery) = read_discovery(path) else {
        return false;
    };
    discovery.protocol_version == CONSTANTS.daemon.protocol_version
        && !discovery.token.is_empty()
        && health_body(discovery.port).is_some()
}

/// Stops the gateway named in the discovery file and waits for it to exit,
/// killing it only once it is proven to be that gateway: the process
/// answering on the advertised port must report the discovery file's
/// `instanceId` (when the gateway records one), and the pid must still name a
/// `pragma-gateway` binary. A dead gateway whose pid was recycled, or another
/// channel's gateway that reused the port, is left alone.
///
/// `Ok` means no gateway of this file still serves its token: it was stopped,
/// or it was not running. `Err` (with the reason) means one may still be — it
/// is alive but did not answer its health probe (it may only be slow), cannot
/// be identified, or did not exit — so the caller must not report its token
/// as revoked.
fn stop_verified_gateway(discovery_path: &Path) -> Result<(), String> {
    let Some(discovery) = read_discovery(discovery_path) else {
        return Ok(());
    };
    let alive = |pid: u32| process::is_running(pid, GATEWAY_PROCESS_NAME);
    let Some(body) = health_body(discovery.port) else {
        return match discovery.pid {
            Some(pid) if alive(pid) => Err(format!(
                "pragma-gateway pid {pid} is running but did not answer its health check"
            )),
            // Not answering and not running: nothing holds the old token.
            _ => Ok(()),
        };
    };
    if !health_matches_instance(&body, discovery.instance_id.as_deref()) {
        // The recorded gateway no longer owns its port, so it serves nothing.
        log::warn!("not killing the recorded gateway: its port is served by a different gateway");
        return Ok(());
    }
    let Some(pid) = discovery.pid else {
        return Err("the running pragma-gateway recorded no pid to stop".to_string());
    };
    if !alive(pid) {
        return Err(format!(
            "pid {pid} answers as the gateway but is not a pragma-gateway process"
        ));
    }
    let _ = process::kill(pid);
    let deadline = Instant::now() + GATEWAY_READY_TIMEOUT;
    while alive(pid) {
        if Instant::now() >= deadline {
            return Err(format!("pragma-gateway pid {pid} did not exit"));
        }
        thread::sleep(GATEWAY_READY_POLL);
    }
    Ok(())
}

/// Whether a `/v1/health` body belongs to the gateway instance `expected`
/// names. A discovery file without an instance id predates it, so only the
/// process-name check guards it.
fn health_matches_instance(body: &str, expected: Option<&str>) -> bool {
    let Some(expected) = expected else {
        return true;
    };
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("instanceId")
                .and_then(serde_json::Value::as_str)
                .map(|actual| actual == expected)
        })
        .unwrap_or(false)
}

/// Probes `GET /v1/health` on the loopback port and returns the JSON body of a
/// `200` answer.
fn health_body(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    let _ = stream.set_read_timeout(Some(GATEWAY_READY_POLL));
    let _ = stream.set_write_timeout(Some(GATEWAY_READY_POLL));
    stream
        .write_all(b"GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    if !response.starts_with("HTTP/1.1 200") {
        return None;
    }
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    Some(body.to_string())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use pragma_constants::CONSTANTS;

    use super::{discovery_healthy, health_matches_instance, rotate_log};

    fn serve_health_once(body: &'static str) -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind test listener");
        let port = listener.local_addr().expect("listener addr").port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept health probe");
            let mut request = [0; 256];
            let _ = stream.read(&mut request);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream
                .write_all(response.as_bytes())
                .expect("write response");
        });
        (port, handle)
    }

    #[test]
    fn discovery_healthy_requires_live_gateway() {
        let (port, handle) = serve_health_once("ok");
        let dir = tempfile::tempdir().expect("temp dir");
        let discovery_path = dir.path().join(CONSTANTS.gateway.discovery_file.as_str());
        std::fs::write(
            &discovery_path,
            format!(
                r#"{{"port":{port},"token":"secret","pid":123,"protocolVersion":"{}"}}"#,
                CONSTANTS.daemon.protocol_version
            ),
        )
        .expect("write discovery");

        assert!(discovery_healthy(&discovery_path));
        handle.join().expect("health server joined");
    }

    #[test]
    fn discovery_healthy_rejects_stale_protocol() {
        let dir = tempfile::tempdir().expect("temp dir");
        let discovery_path = dir.path().join(CONSTANTS.gateway.discovery_file.as_str());
        std::fs::write(
            &discovery_path,
            r#"{"port":4567,"token":"secret","pid":123,"protocolVersion":"0"}"#,
        )
        .expect("write discovery");

        assert!(!discovery_healthy(&discovery_path));
    }

    #[test]
    fn only_the_recorded_instance_matches() {
        let body = r#"{"status":"ok","instanceId":"abc"}"#;
        assert!(health_matches_instance(body, Some("abc")));
        assert!(!health_matches_instance(body, Some("other")));
        assert!(!health_matches_instance(r#"{"status":"ok"}"#, Some("abc")));
        // A discovery file from an older gateway carries no id to compare.
        assert!(health_matches_instance(r#"{"status":"ok"}"#, None));
    }

    #[test]
    fn rotates_only_an_oversized_log() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = dir.path().join("gateway.log");
        std::fs::write(&log, b"small").expect("write log");
        rotate_log(&log, 1024);
        assert!(log.exists());

        std::fs::write(&log, vec![b'x'; 2048]).expect("write log");
        rotate_log(&log, 1024);
        assert!(!log.exists());
        assert_eq!(
            std::fs::read(dir.path().join("gateway.log.1"))
                .expect("rotated log")
                .len(),
            2048
        );
    }
}

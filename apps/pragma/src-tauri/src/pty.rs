use std::collections::HashMap;
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use pragma_client::{ClientError, LocalServerConfig, PragmaClient, SpawnOptions};
use pragma_constants::CONSTANTS;
use pragma_platform::ipc::LocalStream;
use pragma_protocol::{read_frame, EventFrame, Frame, ProtocolEventKind, ServerFrame};
use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};

use crate::error::{AppError, AppResult};
pub use crate::gateway_process::GatewayConnectionInfo;
use crate::gateway_process::GatewaySupervisor;

/// Live per-session event-stream connections, tracked so a disposed or
/// re-attached terminal can have its Rust-side `LocalStream` shut down
/// explicitly rather than relying on the server to notice.
///
/// Without this, a connection abandoned without an explicit kill (a dev HMR
/// reload, the webview sleeping/reloading, an SSH bridge reconnect) leaves
/// its `forward_stream` reader thread — and the matching server-side thread +
/// fd — blocked forever: the server only releases a connection when the
/// client closes its end, and nothing here ever did.
struct TrackedSessionStream {
    generation: u64,
    stream: LocalStream,
}

type SessionStreams = Arc<Mutex<HashMap<String, TrackedSessionStream>>>;
type FileStreams = Arc<Mutex<HashMap<u64, LocalStream>>>;

/// Tauri-facing PTY adapter. Transport, bootstrap, and frame request logic live
/// in `pragma-client`; this wrapper only bridges raw server frames to the
/// webview channel shape expected by the frontend.
#[derive(Clone)]
pub struct PtyClient {
    inner: PragmaClient,
    session_streams: SessionStreams,
    file_streams: FileStreams,
    /// Starts and restarts the local HTTP gateway in front of this server.
    gateway: GatewaySupervisor,
}

/// Control events forwarded to the webview as JSON over the PTY channel.
///
/// Terminal output is sent as raw `InvokeResponseBody::Raw` so xterm receives the
/// bytes without JSON escaping or UTF-8 decoding.
#[derive(Clone, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum PtyEvent {
    /// Output replay begins at this absolute byte cursor.
    Replay { cursor: u64, reset: bool },
    /// Shell-emitted OSC title.
    Title { title: String },
    /// PTY process exit status.
    Exit { code: Option<i32> },
    /// Event stream ended before PTY exit; frontend should reattach for replay.
    Disconnected,
}

impl PtyEvent {
    fn into_body(self) -> Option<InvokeResponseBody> {
        serde_json::to_string(&self)
            .ok()
            .map(InvokeResponseBody::Json)
    }
}

impl PtyClient {
    /// Builds a managed-local client for this app instance channel.
    /// `resource_dir` is the app's bundled resource directory, forwarded to the
    /// spawned server so headless launches can resolve staged watcher bundles.
    /// `cli_path` is the `pragma-cli` helper this app installed, forwarded so the
    /// server can put it on every session's `PATH`.
    pub fn new(
        app_data_dir: PathBuf,
        channel: String,
        resource_dir: Option<PathBuf>,
        cli_path: Option<PathBuf>,
    ) -> Self {
        let inner = PragmaClient::new_local(
            LocalServerConfig::new(
                app_data_dir,
                channel,
                workspace_root(),
                cfg!(debug_assertions),
                resource_dir.clone(),
            )
            .with_cli_path(cli_path),
        );
        // The gateway is spawned long after startup and needs to be told
        // where the staged Pragma Go web bundle lives to serve `/web`.
        let gateway = GatewaySupervisor::new(inner.socket_path(), resource_dir);
        Self {
            inner,
            session_streams: Arc::new(Mutex::new(HashMap::new())),
            file_streams: Arc::new(Mutex::new(HashMap::new())),
            gateway,
        }
    }

    /// Builds a client over an already-listening Unix socket — the local end of
    /// an SSH streamlocal bridge to a remote `pragma-server`. Unlike the
    /// managed-local client, this never spawns or replaces the server.
    pub fn new_socket(socket_path: PathBuf) -> Self {
        Self {
            // A bridged remote host runs its own gateway, served by that host's
            // own install; this client never spawns one, so it has no bundle to
            // point at.
            gateway: GatewaySupervisor::new(socket_path.clone(), None),
            inner: PragmaClient::new_socket(socket_path),
            session_streams: Arc::new(Mutex::new(HashMap::new())),
            file_streams: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Records `stream` as the live event-stream connection for `session_id`,
    /// shutting down and replacing whatever connection was previously tracked
    /// for it. A prior connection here means the client re-attached (or
    /// re-spawned) without ever disposing the old one — the exact leak this
    /// tracking exists to close.
    fn track_stream(&self, session_id: &str, generation: u64, stream: &LocalStream) {
        let Ok(cloned) = stream.try_clone() else {
            return;
        };
        let Ok(mut streams) = self.session_streams.lock() else {
            return;
        };
        if streams
            .get(session_id)
            .is_some_and(|tracked| tracked.generation >= generation)
        {
            let _ = cloned.shutdown(Shutdown::Both);
            return;
        }
        let previous = streams.insert(
            session_id.to_string(),
            TrackedSessionStream {
                generation,
                stream: cloned,
            },
        );
        drop(streams);
        if let Some(previous) = previous {
            let _ = previous.stream.shutdown(Shutdown::Both);
        }
    }

    /// Shuts down and forgets the tracked event-stream connection for
    /// `session_id`, if any. Called on dispose/kill so the connection closes
    /// immediately instead of waiting on the server to notice.
    fn close_stream(&self, session_id: &str, generation: Option<u64>) {
        let removed = self.session_streams.lock().ok().and_then(|mut streams| {
            if generation.is_some_and(|expected| {
                streams
                    .get(session_id)
                    .is_some_and(|tracked| tracked.generation != expected)
            }) {
                return None;
            }
            streams.remove(session_id)
        });
        if let Some(stream) = removed {
            let _ = stream.stream.shutdown(Shutdown::Both);
        }
    }

    #[allow(clippy::too_many_arguments)] // Stream setup carries routing, geometry, generation, and channel.
    pub fn spawn(
        &self,
        session_id: String,
        worktree_id: String,
        cwd: String,
        cols: u16,
        rows: u16,
        options: SpawnOptions,
        stream_generation: u64,
        on_event: Channel<InvokeResponseBody>,
    ) -> AppResult<()> {
        let stream =
            self.inner
                .spawn_stream(session_id.clone(), worktree_id, cwd, cols, rows, options)?;
        self.track_stream(&session_id, stream_generation, &stream);
        forward_stream(stream, on_event);
        Ok(())
    }

    /// Spawns a PTY session without forwarding its output to a Tauri IPC
    /// channel. Used by brokered CLI operations (`tab open`, `agent start`) so
    /// the session exists and accumulates daemon scrollback until the frontend
    /// attaches to the tab.
    pub fn spawn_detached(
        &self,
        session_id: String,
        worktree_id: String,
        cwd: String,
        cols: u16,
        rows: u16,
        options: impl Into<SpawnOptions>,
    ) -> AppResult<()> {
        // Dropping the event stream closes only this connection; the session
        // keeps running and accumulating scrollback.
        self.inner
            .spawn_stream(session_id, worktree_id, cwd, cols, rows, options)?;
        Ok(())
    }

    pub fn attach(
        &self,
        session_id: String,
        cols: u16,
        rows: u16,
        cursor: Option<u64>,
        stream_generation: u64,
        on_event: Channel<InvokeResponseBody>,
    ) -> AppResult<()> {
        let stream = self
            .inner
            .attach_stream(session_id.clone(), Some((cols, rows)), cursor)?;
        self.track_stream(&session_id, stream_generation, &stream);
        forward_stream(stream, on_event);
        Ok(())
    }

    /// Closes one exact frontend event stream without terminating its PTY.
    pub fn detach(&self, session_id: &str, stream_generation: u64) {
        self.close_stream(session_id, Some(stream_generation));
    }

    /// Opens a live filesystem-change subscription for a worktree and forwards
    /// each [`FileChange`](pragma_constants::FileChange) to the webview as a JSON
    /// channel message. `root` is the trusted absolute worktree path resolved by
    /// the caller — it is never accepted from the frontend.
    pub fn watch_files(
        &self,
        subscription_id: u64,
        worktree_id: String,
        root: String,
        on_event: Channel<InvokeResponseBody>,
    ) -> AppResult<()> {
        let stream = self.inner.subscribe_stream(
            ProtocolEventKind::FileChanged,
            Some(worktree_id),
            Some(root),
        )?;
        if let Ok(cloned) = stream.try_clone() {
            if let Ok(mut streams) = self.file_streams.lock() {
                streams.insert(subscription_id, cloned);
            }
        }
        forward_file_stream(
            stream,
            on_event,
            subscription_id,
            Arc::clone(&self.file_streams),
        );
        Ok(())
    }

    /// Closes an exact worktree file subscription.
    pub fn stop_watching_files(&self, subscription_id: u64) {
        let stream = self
            .file_streams
            .lock()
            .ok()
            .and_then(|mut streams| streams.remove(&subscription_id));
        if let Some(stream) = stream {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    pub fn write(&self, session_id: String, data: String) -> AppResult<()> {
        Ok(self.inner.write(session_id, data)?)
    }

    pub fn resize(&self, session_id: String, cols: u16, rows: u16) -> AppResult<()> {
        Ok(self.inner.resize(session_id, cols, rows)?)
    }

    pub fn kill(&self, session_id: String) -> AppResult<()> {
        // Close our side of the event-stream connection unconditionally, not
        // just when the server's Exit-driven cleanup happens to run: this is
        // the client's only guaranteed chance to release the thread + fd it
        // holds for this session.
        self.close_stream(&session_id, None);
        Ok(self.inner.kill(session_id)?)
    }

    pub fn kill_for_cwd(&self, path: String) -> AppResult<()> {
        Ok(self.inner.kill_for_cwd(path)?)
    }

    pub fn mark_agents_seen(&self, tab_id: String) -> AppResult<()> {
        Ok(self.inner.mark_agents_seen(tab_id)?)
    }

    /// Publishes a command-approval verdict to the server, fanned out to agent
    /// subscribers (the waiting hook or watcher).
    pub fn report_agent_decision(
        &self,
        decision: &pragma_protocol::AgentDecision,
    ) -> AppResult<()> {
        Ok(self.inner.report_agent_decision(decision)?)
    }

    /// Publishes free-form input to one running agent tab.
    pub fn report_agent_input(&self, input: &pragma_protocol::AgentInput) -> AppResult<()> {
        Ok(self.inner.report_agent_input(input)?)
    }

    /// Publishes a full workspace mirror (projects/worktrees/tabs) the server
    /// caches and broadcasts to `workspace` subscribers (e.g. a paired phone).
    /// Fire-and-forget: never blocks the caller.
    pub fn publish_workspace(
        &self,
        snapshot: &pragma_protocol::WorkspaceSnapshot,
    ) -> AppResult<()> {
        Ok(self.inner.publish_workspace(snapshot)?)
    }

    /// Sends a business-logic RPC to this project's host and returns the JSON
    /// response. The host executes `filesystem`/`git`/… against its own disk —
    /// the local managed server for local projects, the remote `pragma-server`
    /// over the SSH bridge for remote ones.
    pub fn rpc(
        &self,
        method: pragma_constants::ProtocolRpcMethod,
        payload: serde_json::Value,
    ) -> AppResult<serde_json::Value> {
        Ok(self.inner.rpc(method, payload)?)
    }

    pub fn restart(&self) -> AppResult<()> {
        Ok(self.inner.restart()?)
    }

    /// Ensures the local HTTP gateway is running for this managed-local server.
    ///
    /// The gateway writes `gateway.json` beside `daemon.sock`; `pragma-server`
    /// reads that file when spawning shells and injects `PRAGMA_GATEWAY_*` only
    /// into Pragma-owned terminal sessions. Fails fast while a previous start
    /// failure is backing off (see `gateway_process`).
    pub fn ensure_gateway(&self) -> AppResult<()> {
        let _stream = self.inner.connect_with_spawn()?;
        self.gateway.ensure()
    }

    /// Ensures the gateway is running and returns its connection info so the
    /// frontend (e.g. the plugin SDK bridge) can talk to the local HTTP API.
    pub fn gateway_connection_info(&self) -> AppResult<GatewayConnectionInfo> {
        let _stream = self.inner.connect_with_spawn()?;
        self.gateway.connection_info()
    }

    /// Regenerates the gateway bearer token: kills the running gateway, deletes
    /// the persistent token file plus the stale discovery file, then respawns so
    /// a fresh token is minted. Devices paired with the old token are rejected
    /// until they re-pair.
    pub fn regenerate_gateway_token(&self) -> AppResult<GatewayConnectionInfo> {
        let _stream = self.inner.connect_with_spawn()?;
        self.gateway.regenerate_token()
    }

    /// Lists mobile installations that have successfully authenticated with the gateway.
    pub fn gateway_devices(&self) -> AppResult<Vec<GatewayDevice>> {
        let socket_path = self.inner.socket_path();
        let path = socket_path.with_file_name(CONSTANTS.gateway.devices_file.as_str());
        let contents = match std::fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let devices: std::collections::BTreeMap<String, GatewayDevice> =
            serde_json::from_str(&contents)?;
        let mut devices: Vec<_> = devices.into_values().collect();
        devices.sort_by_key(|device| std::cmp::Reverse(device.last_seen_at));
        Ok(devices)
    }

    /// Reads the host server's advertised protocol version (used to verify a
    /// remote `pragma-server` is compatible before routing a project to it).
    pub fn server_protocol_version(&self) -> AppResult<String> {
        Ok(self.inner.server_protocol_version()?)
    }

    pub fn read_log(&self) -> AppResult<String> {
        Ok(self.inner.read_log()?)
    }

    pub(crate) fn connect_with_spawn(&self) -> AppResult<LocalStream> {
        Ok(self.inner.connect_with_spawn()?)
    }

    /// The host's socket, and therefore the directory holding the state it owns
    /// (the GitHub token, the workspace mirror, the managed-tab store).
    pub fn socket_path(&self) -> PathBuf {
        self.inner.socket_path()
    }

    #[cfg(test)]
    fn log_path(&self) -> PathBuf {
        self.inner.log_path()
    }
}

/// Mobile installation observed through authenticated gateway requests.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayDevice {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub app_version: String,
    pub first_seen_at: u64,
    pub last_seen_at: u64,
}

/// Resolves the isolation channel for this build from its product name.
pub fn instance_channel(product_name: Option<&str>) -> String {
    pragma_client::instance_channel(product_name, &workspace_root())
}

/// Resolves the per-instance data directory for a channel.
pub fn instance_data_dir(app_data_dir: &Path, channel: &str) -> PathBuf {
    pragma_client::instance_data_dir(app_data_dir, channel)
}

pub(crate) fn sidecar_executable(name: &str) -> PathBuf {
    pragma_client::sidecar_executable(name)
}

/// Appends this platform's executable suffix (`.exe` on Windows) to a bare name.
pub(crate) fn executable_name(name: &str) -> String {
    pragma_client::executable_name(name)
}

pub(crate) fn cargo_executable() -> PathBuf {
    pragma_client::cargo_executable()
}

pub(crate) fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")))
        .to_path_buf()
}

fn forward_stream(mut stream: LocalStream, on_event: Channel<InvokeResponseBody>) {
    thread::spawn(move || {
        let mut exited = false;
        while let Ok(frame) = read_frame(&mut stream) {
            match frame {
                Frame::Output { data, .. } => {
                    if on_event.send(InvokeResponseBody::Raw(data)).is_err() {
                        break;
                    }
                }
                Frame::Json(bytes) => match serde_json::from_slice::<ServerFrame>(&bytes) {
                    Ok(ServerFrame::Event(EventFrame::Replay { cursor, reset, .. })) => {
                        if forward_event(&on_event, PtyEvent::Replay { cursor, reset }).is_err() {
                            break;
                        }
                    }
                    Ok(ServerFrame::Event(EventFrame::Title { title, .. })) => {
                        if forward_event(&on_event, PtyEvent::Title { title }).is_err() {
                            break;
                        }
                    }
                    Ok(ServerFrame::Event(EventFrame::Exit { code, .. })) => {
                        exited = true;
                        let _ = forward_event(&on_event, PtyEvent::Exit { code });
                        break;
                    }
                    Ok(
                        ServerFrame::Hello(_)
                        | ServerFrame::Response(_)
                        | ServerFrame::Rpc(_)
                        | ServerFrame::Control(_)
                        | ServerFrame::ControlResult(_)
                        | ServerFrame::Event(
                            EventFrame::Output { .. }
                            | EventFrame::Agent { .. }
                            | EventFrame::AgentMessage { .. }
                            | EventFrame::AgentDecision { .. }
                            | EventFrame::AgentAnswer { .. }
                            | EventFrame::AgentInput { .. }
                            | EventFrame::AgentInterrupt { .. }
                            | EventFrame::Snapshot { .. }
                            | EventFrame::Delta { .. }
                            | EventFrame::EchoMode { .. },
                        ),
                    )
                    | Err(_) => {}
                },
                Frame::Input { .. } => {}
            }
        }
        if !exited {
            let _ = forward_event(&on_event, PtyEvent::Disconnected);
        }
        let _ = stream.shutdown(Shutdown::Both);
    });
}

/// Forwards a worktree file-change subscription stream to the webview. Each
/// `fileChanged` delta carries `{ worktreeId, change }`; only the inner
/// `change` ([`FileChange`](pragma_constants::FileChange)) is relayed as a JSON
/// channel message. The initial empty snapshot and any other frame are ignored.
fn forward_file_stream(
    mut stream: LocalStream,
    on_event: Channel<InvokeResponseBody>,
    subscription_id: u64,
    streams: FileStreams,
) {
    thread::spawn(move || {
        while let Ok(frame) = read_frame(&mut stream) {
            let Frame::Json(bytes) = frame else {
                continue;
            };
            if let Ok(ServerFrame::Event(EventFrame::Delta { payload, .. })) =
                serde_json::from_slice::<ServerFrame>(&bytes)
            {
                let change = payload.get("change").cloned().unwrap_or(payload);
                let Ok(json) = serde_json::to_string(&change) else {
                    continue;
                };
                if on_event.send(InvokeResponseBody::Json(json)).is_err() {
                    break;
                }
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
        if let Ok(mut streams) = streams.lock() {
            streams.remove(&subscription_id);
        }
    });
}

fn forward_event(channel: &Channel<InvokeResponseBody>, event: PtyEvent) -> tauri::Result<()> {
    match event.into_body() {
        Some(body) => channel.send(body),
        None => Ok(()),
    }
}

impl From<ClientError> for AppError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Io(error) => Self::Io(error),
            ClientError::LockPoisoned => Self::LockPoisoned,
            other => Self::Daemon(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{instance_channel, instance_data_dir, PtyClient, PtyEvent};

    #[test]
    fn disconnected_event_uses_the_frontend_wire_name() {
        assert_eq!(
            serde_json::to_value(PtyEvent::Disconnected).expect("serialize event"),
            serde_json::json!({ "event": "disconnected" })
        );
    }

    #[test]
    fn replay_event_carries_incremental_output_cursor() {
        assert_eq!(
            serde_json::to_value(PtyEvent::Replay {
                cursor: 42,
                reset: false,
            })
            .expect("serialize event"),
            serde_json::json!({ "event": "replay", "cursor": 42, "reset": false })
        );
    }

    #[test]
    fn log_path_sits_beside_socket() {
        let client = PtyClient::new(
            std::path::PathBuf::from("/tmp/pragma-test"),
            "pragma".to_string(),
            None,
            None,
        );
        let socket = client.socket_path();
        let log = client.log_path();
        assert_eq!(log.parent(), socket.parent());
        assert_eq!(log.file_name().and_then(|n| n.to_str()), Some("server.log"));
    }

    #[test]
    fn server_paths_are_channel_scoped() {
        let client = PtyClient::new(
            std::path::PathBuf::from("/tmp/pragma-test"),
            "pragma-dev-abc123".to_string(),
            None,
            None,
        );
        let socket = client.socket_path();
        let channel_dir = socket.parent().expect("socket has a parent dir");
        assert_eq!(
            channel_dir.file_name().and_then(|n| n.to_str()),
            Some("pragma-dev-abc123"),
        );
    }

    #[test]
    fn channel_follows_product_identity() {
        assert_eq!(instance_channel(Some("Pragma")), "pragma");
        assert_eq!(instance_channel(None), "pragma");
        let dev = instance_channel(Some("Pragma Dev"));
        assert!(dev.starts_with("pragma-dev-"), "got {dev}");
        assert_eq!(dev, instance_channel(Some("Pragma Dev")));
    }

    #[test]
    fn data_dir_isolates_dev_but_preserves_prod() {
        let base = Path::new("/tmp/pragma-test");
        assert_eq!(instance_data_dir(base, "pragma"), base);
        assert_eq!(
            instance_data_dir(base, "pragma-dev-abc123"),
            base.join("pragma-dev-abc123"),
        );
    }

    #[test]
    fn read_log_is_empty_when_missing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let prev = std::env::var_os("XDG_RUNTIME_DIR");
        std::env::remove_var("XDG_RUNTIME_DIR");
        let client = PtyClient::new(dir.path().to_path_buf(), "pragma".to_string(), None, None);
        assert_eq!(client.read_log().expect("read empty log"), "");
        std::fs::create_dir_all(client.log_path().parent().expect("log dir"))
            .expect("create channel dir");
        std::fs::write(client.log_path(), "boot\n").expect("write log");
        assert_eq!(client.read_log().expect("read log"), "boot\n");
        if let Some(value) = prev {
            std::env::set_var("XDG_RUNTIME_DIR", value);
        }
    }
}

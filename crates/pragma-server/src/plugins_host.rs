//! Plugin catalog host: supervises the `pragma-plugins` sidecar, caches the
//! agent catalog + icon-asset map it publishes, and serves both over the
//! `plugins` RPC domain.
//!
//! The catalog is **stale-while-revalidate**. A caller that can be answered
//! from the cached catalog (or the last good one persisted beside the socket,
//! see [`snapshot`]) is answered at once while any needed load runs in the
//! background; only a caller with nothing to serve waits, bounded. Loads are
//! coordinated by [`load::LoadTracker`]: concurrent callers share the load in
//! flight, a load a caller gave up on still settles the state when its catalog
//! arrives, and failures retry with backoff rather than once per caller. The
//! child is supervised by [`sidecar::PluginsSidecar`], whose death fails its
//! pending requests and its in-flight load immediately.
//!
//! Every lock here recovers from poisoning: each guarded value is replaced
//! whole, never left half-written, so a panic elsewhere must not brick the
//! catalog for the rest of the server's life.

mod load;
mod sidecar;
mod snapshot;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use pragma_constants::CONSTANTS;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

use self::load::{LoadKey, LoadTracker, Next};
use self::sidecar::{Incoming, PluginsSidecar, SidecarLink};
use self::snapshot::Snapshot;
use crate::sidecar::supervise::{lock, LogGate};

/// File beside `daemon.sock` holding the last registered plugin roots, so a
/// server restarted while the desktop app is closed still resolves
/// project-contributed agents for headless launches.
const PLUGIN_ROOTS_FILE: &str = "plugin-roots.json";

/// Icons are capped at 256 KB so base64-in-JSON asset delivery stays cheap.
const ASSET_MAX_BYTES: u64 = 256 * 1024;
/// How long a caller with no catalog to serve waits for one. The sidecar
/// bounds each plugin import and provider, so a load publishes well within it.
const LOAD_WAIT: Duration = Duration::from_secs(30);
/// A load in flight this long without publishing anything means the child is
/// wedged (a plugin spinning synchronously): it is killed and respawned.
const LOAD_STALL: Duration = Duration::from_mins(2);
/// How often a waiter re-checks a sidecar that could not be spawned.
const SIDECAR_RETRY_POLL: Duration = Duration::from_millis(250);
const USAGE_LIMITS_TIMEOUT: Duration = Duration::from_mins(2);
/// Account callbacks shell out to harness CLIs (`claude -p`, `codex app-server`)
/// that can take tens of seconds on a cold start; usage shares the same bound.
const ACCOUNTS_REQUEST_TIMEOUT: Duration = Duration::from_mins(2);
/// A resume callback imports the plugin bundle and builds one argv. The first
/// import of a cold bundle is the slow part, so this shares the catalog bound.
const AGENT_RESUME_TIMEOUT: Duration = Duration::from_secs(30);
/// How often an unchanged log line may repeat. Every load re-runs every
/// provider, so one that fails for a reason that will not change (a gateway
/// that is not up, a CLI that is not logged in) used to log on every load.
const LOG_REPEAT: Duration = Duration::from_mins(10);
/// Printed lines after which the de-duplication memory is cleared, so plugin
/// messages with varying text cannot grow it without bound.
const LOG_MEMORY: usize = 512;
#[cfg(not(test))]
const INITIAL_GATEWAY_WAIT: Duration = Duration::from_secs(5);

type PendingSender = SyncSender<Result<Value, String>>;

/// Why a `plugins` operation failed.
#[derive(Debug, Error)]
pub enum PluginsError {
    #[error("asset not found: {0}")]
    NotFound(String),
    #[error("invalid plugins request: {0}")]
    InvalidRequest(String),
    #[error("plugins operation failed: {0}")]
    Operation(String),
    #[error("plugins sidecar disconnected: {0}")]
    SidecarDisconnected(String),
}

/// One hashed icon asset the sidecar reported: its bytes, its MIME type, and
/// the file they came from.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct AssetEntry {
    path: String,
    mime: String,
    /// The icon's bytes, base64, as read when the sidecar hashed it. Absent
    /// only from an older sidecar, which the path read below still covers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base64: Option<String>,
}

/// One watcher a plugin attaches to an agent, as reported by the sidecar.
/// Server-internal: the `config` may hold plugin secrets, so watcher specs are
/// cached beside — never inside — the catalog the gateway serves to clients.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WatcherSpec {
    /// Plugin the watcher belongs to (stable catalog plugin id).
    pub plugin_id: String,
    /// Agent id the watcher attaches to.
    pub agent_id: String,
    /// Agent id used to select the watcher inside the plugin bundle.
    pub watcher_agent: String,
    /// Absolute path of the plugin bundle `pragma-watch` imports.
    pub main_path: String,
    /// The plugin's config, forwarded verbatim to the watcher instance.
    pub config: Value,
}

/// Events emitted by the `pragma-plugins` sidecar on stdout.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum SidecarEvent {
    Ready,
    Catalog {
        /// The `load` this catalog answers. A follow-up publish (slow work
        /// finishing late) repeats its load's id.
        #[serde(default)]
        load_id: Option<u64>,
        catalog: Value,
        #[serde(default)]
        assets: HashMap<String, AssetEntry>,
        #[serde(default)]
        watchers: Vec<WatcherSpec>,
        /// Agents and plugins that failed to resolve in this publish.
        #[serde(default)]
        failures: u32,
    },
    /// A load died before it could publish anything.
    LoadFailed {
        #[serde(default)]
        load_id: Option<u64>,
        #[serde(default)]
        error: Option<String>,
    },
    Error {
        #[serde(default)]
        error: Option<String>,
    },
    Log {
        #[serde(default)]
        plugin_id: Option<String>,
        #[serde(default)]
        message: Option<String>,
    },
    UsageLimits {
        request_id: String,
        #[serde(default)]
        providers: Option<Value>,
        #[serde(default)]
        error: Option<String>,
    },
    AccountsResult {
        request_id: String,
        #[serde(default)]
        value: Option<Value>,
        #[serde(default)]
        error: Option<String>,
    },
    /// A plugin's `launch.resume` callback result: the full argv that resumes
    /// the harness conversation, or the error that stopped it. A missing
    /// callback or an error is a failed resume, never a fresh command.
    AgentResumeResult {
        request_id: String,
        #[serde(default)]
        value: Option<Vec<String>>,
        #[serde(default)]
        error: Option<String>,
    },
}

/// How long a catalog caller is willing to wait, and for what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// Only that the live child has been sent a load: a correlated request
    /// waits inside the sidecar for the plugin imports, not for providers.
    Sent,
    /// Any catalog will do; wait only when nothing is cached.
    Cached,
    /// A catalog for the current roots; on timeout, a cached one still serves.
    Current,
}

/// Wait bounds, shortened by tests.
#[derive(Clone, Copy, Debug)]
struct Timing {
    load_wait: Duration,
    load_stall: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            load_wait: LOAD_WAIT,
            load_stall: LOAD_STALL,
        }
    }
}

/// Where the cached catalog came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CacheSource {
    /// Nothing yet: a caller has to wait for the first publish.
    Empty,
    /// The last good catalog persisted by an earlier server process.
    Snapshot,
    /// Published by this process's sidecar.
    Live,
}

/// The last catalog publish, served to every reader.
struct CatalogCache {
    catalog: Value,
    assets: HashMap<String, AssetEntry>,
    watchers: Vec<WatcherSpec>,
    source: CacheSource,
    /// Digest of the snapshot last written to disk.
    persisted: Option<u64>,
}

impl CatalogCache {
    fn new(snapshot: Option<Snapshot>) -> Self {
        match snapshot {
            Some(Snapshot {
                catalog,
                assets,
                watchers,
                ..
            }) => Self {
                catalog,
                assets,
                watchers,
                source: CacheSource::Snapshot,
                persisted: None,
            },
            None => Self {
                catalog: json!({ "agents": [] }),
                assets: HashMap::new(),
                watchers: Vec::new(),
                source: CacheSource::Empty,
                persisted: None,
            },
        }
    }
}

/// A correlated request waiting for its reply, and the child it went to.
struct Pending {
    generation: u64,
    sender: PendingSender,
}

/// Owns the supervised sidecar plus the cached catalog + asset map.
pub struct PluginsRegistry {
    server_dir: PathBuf,
    link: Arc<dyn SidecarLink>,
    cache: Mutex<CatalogCache>,
    tracker: Mutex<LoadTracker>,
    /// Signalled on every tracker transition (publish, settle, failure).
    changed: Condvar,
    pending: Mutex<HashMap<String, Pending>>,
    roots: Mutex<Vec<String>>,
    server_boot_id: String,
    log: HostLog,
    timing: Timing,
}

/// The plugin host's stderr: each distinct line at most once per [`LOG_REPEAT`].
struct HostLog {
    gate: LogGate,
    printed: AtomicUsize,
}

impl HostLog {
    fn new() -> Self {
        Self {
            gate: LogGate::new(LOG_REPEAT),
            printed: AtomicUsize::new(0),
        }
    }

    fn log(&self, message: &str) {
        let Some(line) = self.gate.should_log(message, message, Instant::now()) else {
            return;
        };
        if self.printed.fetch_add(1, Ordering::Relaxed) >= LOG_MEMORY {
            self.printed.store(0, Ordering::Relaxed);
            self.gate.retain(|_| false);
        }
        eprintln!("{line}");
    }
}

/// Drains the sidecar's events on a dedicated thread. A panic while handling
/// one is logged and the loop keeps going: a dead loop would leave every
/// later publish and reply unread.
fn start_event_loop(rx: Receiver<Incoming>, registry: Weak<PluginsRegistry>) {
    thread::spawn(move || {
        for incoming in rx {
            let Some(registry) = registry.upgrade() else {
                break;
            };
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                registry.handle_incoming(incoming);
            }));
            if handled.is_err() {
                eprintln!("plugins host: handling a sidecar event panicked; continuing");
            }
        }
    });
}

impl PluginsRegistry {
    /// A registry for the server whose state lives in `server_dir`, serving
    /// the persisted catalog (if any) until its sidecar publishes. Spawns no
    /// child until the first caller needs one, except for the startup load.
    pub fn new(server_dir: PathBuf) -> Arc<Self> {
        let (tx, rx) = mpsc::channel();
        let registry = Arc::new(Self::with_link(
            server_dir,
            Arc::new(PluginsSidecar::new(tx)),
            Timing::default(),
        ));
        start_event_loop(rx, Arc::downgrade(&registry));
        #[cfg(not(test))]
        {
            let initial = Arc::clone(&registry);
            thread::spawn(move || {
                // A load sent before the gateway is up resolves only static
                // models; give it a moment so the first load can use it.
                let deadline = Instant::now() + INITIAL_GATEWAY_WAIT;
                while initial.gateway_credentials().is_none() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(100));
                }
                // Send, never wait: lifecycles (`onPragmaLoad`) need the load
                // sent, and nobody is waiting on this thread for the result.
                if let Err(error) = initial.refresh(Wait::Sent, false) {
                    initial
                        .log
                        .log(&format!("initial plugin load failed: {error}"));
                }
            });
        }
        registry
    }

    fn with_link(server_dir: PathBuf, link: Arc<dyn SidecarLink>, timing: Timing) -> Self {
        let roots = load_persisted_roots(&server_dir);
        let cache = CatalogCache::new(snapshot::load(&server_dir, &roots));
        Self {
            server_dir,
            link,
            cache: Mutex::new(cache),
            tracker: Mutex::new(LoadTracker::new()),
            changed: Condvar::new(),
            pending: Mutex::new(HashMap::new()),
            roots: Mutex::new(roots),
            server_boot_id: uuid::Uuid::new_v4().to_string(),
            log: HostLog::new(),
            timing,
        }
    }

    /// Handles public `plugins` RPC actions.
    pub fn handle_rpc(&self, payload: &Value) -> Result<Value, PluginsError> {
        let action = payload
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match action {
            "catalog" => {
                self.refresh(Wait::Cached, false)?;
                Ok(self.cached_catalog())
            }
            "registerRoots" => {
                self.register_roots(payload)?;
                Ok(json!({ "ok": true }))
            }
            "readAsset" => self.read_asset(payload),
            "usageLimits" => self.usage_limits(payload),
            "reload" => {
                // An explicit reload (config changed, plugin installed, gateway
                // restarted) needs a load sent after it arrived.
                self.refresh(Wait::Current, true)?;
                Ok(json!({ "ok": true }))
            }
            other => Err(PluginsError::InvalidRequest(format!(
                "unknown plugins action: {other}"
            ))),
        }
    }

    /// This server boot's id, shared with the plugin sidecar's lifecycle
    /// markers. Lifecycle reports are bound to it so a wrapper authorized by a
    /// previous boot cannot end a record the current boot is about to resume.
    pub(crate) fn boot_id(&self) -> &str {
        &self.server_boot_id
    }

    fn cached_catalog(&self) -> Value {
        lock(&self.cache).catalog.clone()
    }

    fn has_catalog(&self) -> bool {
        lock(&self.cache).source != CacheSource::Empty
    }

    /// Handles server-only plugin RPC actions whose payloads must never cross
    /// the public gateway boundary.
    pub fn handle_internal_rpc(&self, payload: &Value) -> Result<Value, PluginsError> {
        let action = payload
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if action != "watcher" {
            return Err(PluginsError::InvalidRequest(format!(
                "unknown internal plugins action: {action}"
            )));
        }
        let agent_id = payload
            .get("agentId")
            .and_then(Value::as_str)
            .ok_or_else(|| PluginsError::InvalidRequest("missing agentId".to_string()))?;
        let plugin_id = payload.get("pluginId").and_then(Value::as_str);
        self.refresh(Wait::Cached, false)?;
        let watcher = resolve_watcher(&lock(&self.cache).watchers, agent_id, plugin_id);
        serde_json::to_value(watcher)
            .map_err(|error| PluginsError::Operation(format!("serialize watcher: {error}")))
    }

    fn register_roots(&self, payload: &Value) -> Result<(), PluginsError> {
        let roots: Vec<String> = payload
            .get("roots")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        {
            let mut current = lock(&self.roots);
            if *current == roots {
                return Ok(());
            }
            persist_roots(&self.server_dir, &roots);
            *current = roots;
        }
        self.refresh(Wait::Current, false)
    }

    /// Adds one project root when absent. Headless session launches call this
    /// concurrently; every launch that needs the same roots shares one load.
    pub fn ensure_root(&self, root: &str) -> Result<(), PluginsError> {
        {
            let mut roots = lock(&self.roots);
            if roots.iter().any(|existing| existing == root) {
                return Ok(());
            }
            roots.push(root.to_string());
            persist_roots(&self.server_dir, &roots);
        }
        self.refresh(Wait::Current, false)
    }

    /// Makes sure a load for the current input (live child, roots, gateway
    /// credentials) is settled or under way, then waits as `wait` allows.
    /// `force` demands a load sent after this call (an explicit reload).
    ///
    /// Never sends a second load for an input already in flight, and never
    /// retries a failed load before its backoff elapses.
    fn refresh(&self, wait: Wait, force: bool) -> Result<(), PluginsError> {
        let min_id = if force {
            lock(&self.tracker).upcoming_id()
        } else {
            0
        };
        let deadline = Instant::now() + self.timing.load_wait;
        loop {
            let now = Instant::now();
            self.reset_if_stalled(now);
            let generation = self.link.ensure_running();
            let desired = generation
                .as_ref()
                .ok()
                .map(|generation| self.desired_key(*generation));
            let mut tracker = lock(&self.tracker);
            let mut wake_at = deadline;
            if let Some(desired) = &desired {
                match tracker.next(desired, min_id, now) {
                    Next::Fresh => return Ok(()),
                    Next::Start(id) => {
                        drop(tracker);
                        self.send_load(id, desired);
                        continue;
                    }
                    Next::Refresh(id) => {
                        drop(tracker);
                        self.send_load(id, desired);
                        return Ok(());
                    }
                    Next::InFlight => {}
                    Next::Backoff(at) => wake_at = wake_at.min(at),
                }
                if wait == Wait::Sent && tracker.has_load_on(desired.generation) {
                    return Ok(());
                }
            } else {
                wake_at = wake_at.min(now + SIDECAR_RETRY_POLL);
            }
            if wait == Wait::Cached && self.has_catalog() {
                return Ok(());
            }
            if now >= deadline {
                let reason = generation
                    .err()
                    .map(|error| error.to_string())
                    .or_else(|| tracker.last_error().map(ToString::to_string));
                drop(tracker);
                return self.timed_out(wait, reason);
            }
            let epoch = tracker.epoch();
            let timeout = wake_at
                .saturating_duration_since(now)
                .max(Duration::from_millis(1));
            drop(
                self.changed
                    .wait_timeout_while(tracker, timeout, |tracker| tracker.epoch() == epoch)
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
    }

    /// A caller's wait ran out: serve the cached catalog when there is one,
    /// else report why there is none. The load keeps running either way.
    fn timed_out(&self, wait: Wait, reason: Option<String>) -> Result<(), PluginsError> {
        if wait != Wait::Sent && self.has_catalog() {
            self.log.log(
                "plugin catalog load still running; serving the cached catalog until it publishes",
            );
            return Ok(());
        }
        let detail = reason
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default();
        Err(PluginsError::Operation(format!(
            "timed out waiting for plugin catalog{detail}"
        )))
    }

    /// Kills a child whose load has published nothing for too long, so the
    /// next attempt (after backoff) runs on a fresh one.
    fn reset_if_stalled(&self, now: Instant) {
        let stalled = lock(&self.tracker).take_stalled(self.timing.load_stall, now);
        if let Some(generation) = stalled {
            self.changed.notify_all();
            self.log
                .log("plugin catalog load stalled; restarting the plugins sidecar");
            self.link.reset(generation);
            self.fail_pending(generation, "plugins sidecar was restarted after a stall");
        }
    }

    fn desired_key(&self, generation: u64) -> LoadKey {
        LoadKey {
            generation,
            roots: lock(&self.roots).clone(),
            gateway: self.gateway_credentials(),
        }
    }

    fn send_load(&self, id: u64, key: &LoadKey) {
        let (gateway_url, gateway_token) = key.gateway.clone().unwrap_or_default();
        let result = self.link.send(&json!({
            "type": "load",
            "loadId": id,
            "roots": key.roots,
            "gatewayUrl": gateway_url,
            "gatewayToken": gateway_token,
            "stateDir": self.server_dir,
            "serverBootId": self.server_boot_id,
            "catalogSnapshotPath": snapshot::snapshot_path(&self.server_dir),
        }));
        {
            let mut tracker = lock(&self.tracker);
            match &result {
                Ok(generation) => tracker.retarget(id, *generation),
                Err(error) => {
                    tracker.load_failed(Some(id), error.to_string(), Instant::now());
                }
            }
        }
        self.changed.notify_all();
        if let Err(error) = result {
            self.log
                .log(&format!("plugin catalog load could not be sent: {error}"));
        }
    }

    /// Applies one sidecar event or exit notice.
    fn handle_incoming(&self, incoming: Incoming) {
        match incoming {
            Incoming::Event { generation, event } => self.handle_event(generation, event),
            Incoming::Exited { generation } => {
                self.link.reset(generation);
                self.fail_pending(generation, "plugins sidecar exited");
                let lost = lock(&self.tracker).child_exited(generation, Instant::now());
                self.changed.notify_all();
                if lost {
                    self.log
                        .log("plugins sidecar exited during a catalog load; retrying with backoff");
                }
            }
        }
    }

    fn handle_event(&self, generation: u64, event: SidecarEvent) {
        match event {
            SidecarEvent::Catalog {
                load_id,
                catalog,
                assets,
                watchers,
                failures,
            } => {
                self.store_catalog(Snapshot::new(catalog, assets, watchers));
                lock(&self.tracker).published(load_id, generation, failures, Instant::now());
                self.changed.notify_all();
            }
            SidecarEvent::LoadFailed { load_id, error } => {
                let error = error.unwrap_or_else(|| "unknown error".to_string());
                self.log
                    .log(&format!("pragma-plugins: catalog load failed: {error}"));
                lock(&self.tracker).load_failed(load_id, error, Instant::now());
                self.changed.notify_all();
            }
            SidecarEvent::Error { error } => {
                self.log.log(&format!(
                    "pragma-plugins sidecar error: {}",
                    error.unwrap_or_default()
                ));
            }
            SidecarEvent::Log { plugin_id, message } => {
                if let Some(message) = message {
                    match plugin_id {
                        Some(plugin_id) => self
                            .log
                            .log(&format!("pragma-plugins [{plugin_id}]: {message}")),
                        None => self.log.log(&format!("pragma-plugins: {message}")),
                    }
                }
            }
            SidecarEvent::UsageLimits {
                request_id,
                providers,
                error,
            } => {
                let result = error.map_or_else(|| Ok(providers.unwrap_or_else(|| json!([]))), Err);
                self.complete_pending(&request_id, result);
            }
            SidecarEvent::AccountsResult {
                request_id,
                value,
                error,
            } => {
                let result = error.map_or_else(|| Ok(value.unwrap_or(Value::Null)), Err);
                self.complete_pending(&request_id, result);
            }
            SidecarEvent::AgentResumeResult {
                request_id,
                value,
                error,
            } => {
                let result = error.map_or_else(
                    || {
                        value
                            .map(|command| json!(command))
                            .ok_or_else(|| "resume callback returned no command".to_string())
                    },
                    Err,
                );
                self.complete_pending(&request_id, result);
            }
            SidecarEvent::Ready => {}
        }
    }

    /// Caches one publish and persists it when it differs from the last one
    /// written, so a restarted server can serve it before its sidecar warms.
    fn store_catalog(&self, snapshot: Snapshot) {
        let bytes = serde_json::to_vec(&snapshot).ok();
        let digest = bytes.as_deref().map(snapshot::digest);
        let Snapshot {
            catalog,
            assets,
            watchers,
            ..
        } = snapshot;
        let unchanged = {
            let mut cache = lock(&self.cache);
            cache.catalog = catalog;
            cache.assets = assets;
            cache.watchers = watchers;
            cache.source = CacheSource::Live;
            digest.is_none() || cache.persisted == digest
        };
        let Some(bytes) = bytes.filter(|_| !unchanged) else {
            return;
        };
        match snapshot::write(&self.server_dir, &bytes) {
            Ok(()) => lock(&self.cache).persisted = digest,
            Err(error) => self
                .log
                .log(&format!("failed to persist the plugin catalog: {error}")),
        }
    }

    /// Hands a sidecar reply to the request waiting on it, if it still is.
    fn complete_pending(&self, request_id: &str, result: Result<Value, String>) {
        let pending = lock(&self.pending).remove(request_id);
        if let Some(pending) = pending {
            let _ = pending.sender.send(result);
        }
    }

    /// Fails every request sent to the child of `generation` (or an earlier
    /// one): its reply can no longer arrive.
    fn fail_pending(&self, generation: u64, reason: &str) {
        let failed: Vec<Pending> = {
            let mut pending = lock(&self.pending);
            let ids: Vec<String> = pending
                .iter()
                .filter(|(_, request)| request.generation <= generation)
                .map(|(id, _)| id.clone())
                .collect();
            ids.iter().filter_map(|id| pending.remove(id)).collect()
        };
        for request in failed {
            let _ = request.sender.send(Err(reason.to_string()));
        }
    }

    /// Reads the gateway `(url, token)` from the discovery file beside the
    /// socket, or `None` before the gateway has started. A credential-less load
    /// still resolves agents with static models; [`Self::refresh`] reloads once
    /// credentials appear (or change) so gateway-dependent agents recover.
    fn gateway_credentials(&self) -> Option<(String, String)> {
        let path = self
            .server_dir
            .join(CONSTANTS.gateway.discovery_file.as_str());
        let contents = fs::read_to_string(path).ok()?;
        let value = serde_json::from_str::<Value>(&contents).ok()?;
        let port = value.get("port").and_then(Value::as_u64)?;
        let token = value.get("token").and_then(Value::as_str)?;
        if port == 0 || token.is_empty() {
            return None;
        }
        Some((format!("http://127.0.0.1:{port}"), token.to_string()))
    }

    fn read_asset(&self, payload: &Value) -> Result<Value, PluginsError> {
        let hash = payload
            .get("hash")
            .and_then(Value::as_str)
            .ok_or_else(|| PluginsError::InvalidRequest("missing asset hash".to_string()))?;
        if !is_lowercase_hex_sha256(hash) {
            return Err(PluginsError::InvalidRequest(format!(
                "invalid asset hash: {hash}"
            )));
        }
        let entry = lock(&self.cache)
            .assets
            .get(hash)
            .cloned()
            .ok_or_else(|| PluginsError::NotFound(hash.to_string()))?;
        // Serve the bytes the sidecar carried with the catalog. Re-reading the
        // file here made every icon fail once its plugin directory moved or was
        // removed, even though the catalog still advertised the hash.
        if let Some(base64) = entry.base64 {
            return Ok(json!({ "base64": base64, "mime": entry.mime }));
        }
        let metadata = fs::metadata(&entry.path)
            .map_err(|err| PluginsError::Operation(format!("stat asset: {err}")))?;
        if metadata.len() > ASSET_MAX_BYTES {
            return Err(PluginsError::Operation(format!(
                "asset exceeds {ASSET_MAX_BYTES} byte cap"
            )));
        }
        let bytes = fs::read(&entry.path)
            .map_err(|err| PluginsError::Operation(format!("read asset: {err}")))?;
        let base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(json!({ "base64": base64, "mime": entry.mime }))
    }

    fn usage_limits(&self, payload: &Value) -> Result<Value, PluginsError> {
        let mut command = json!({ "type": "usageLimits" });
        if let Some(plugin_id) = payload.get("pluginId").and_then(Value::as_str) {
            command["pluginId"] = Value::String(plugin_id.to_string());
        }
        self.request(command, USAGE_LIMITS_TIMEOUT)
            .map(|providers| json!({ "providers": providers }))
    }

    /// Runs one account op (`providers`, `launch`, `identify`, `usage`) in the
    /// sidecar, which owns the plugin callbacks. `op` carries the op's fields.
    pub fn accounts_request(&self, mut op: Value) -> Result<Value, PluginsError> {
        op["type"] = Value::String("accounts".to_string());
        self.request(op, ACCOUNTS_REQUEST_TIMEOUT)
    }

    /// Asks a plugin's `launch.resume` callback for the full argv that resumes
    /// one harness conversation. The callback owns the argv completely: the
    /// host appends nothing (no model args, no startup input, no prompt), it
    /// only wraps it in the supervisor that tracks the child's exit.
    pub fn resume_agent(
        &self,
        agent_id: &str,
        project_root: &str,
        request: &pragma_constants::AgentResumeRequest,
    ) -> Result<Vec<String>, PluginsError> {
        self.ensure_root(project_root)?;
        let request = serde_json::to_value(request).map_err(|error| {
            PluginsError::Operation(format!("serialize resume request: {error}"))
        })?;
        let value = self.request(
            json!({
                "type": "agentResume",
                "agentId": agent_id,
                "projectRoot": project_root,
                "request": request,
            }),
            AGENT_RESUME_TIMEOUT,
        )?;
        let command: Vec<String> = serde_json::from_value(value).map_err(|error| {
            PluginsError::Operation(format!("resume callback returned no command: {error}"))
        })?;
        if command.is_empty() {
            return Err(PluginsError::Operation(
                "resume callback returned an empty command".to_string(),
            ));
        }
        Ok(command)
    }

    /// Sends one correlated command and waits for the sidecar's matching
    /// reply. It needs only a load *sent* to the live child: the sidecar holds
    /// the request until that load's plugins have imported. A child that dies
    /// meanwhile fails the request at once instead of at its timeout.
    fn request(&self, mut command: Value, timeout: Duration) -> Result<Value, PluginsError> {
        self.refresh(Wait::Sent, false)?;
        let generation = self.link.ensure_running()?;
        let request_id = uuid::Uuid::new_v4().to_string();
        let (sender, receiver) = mpsc::sync_channel(1);
        lock(&self.pending).insert(request_id.clone(), Pending { generation, sender });
        command["requestId"] = Value::String(request_id.clone());
        let forget = || {
            lock(&self.pending).remove(&request_id);
        };
        match self.link.send(&command) {
            Ok(actual) if actual != generation => {
                if let Some(pending) = lock(&self.pending).get_mut(&request_id) {
                    pending.generation = actual;
                }
            }
            Ok(_) => {}
            Err(error) => {
                forget();
                return Err(error);
            }
        }
        let result = receiver.recv_timeout(timeout).map_err(|error| {
            forget();
            match error {
                RecvTimeoutError::Timeout => PluginsError::Operation(format!(
                    "wait for plugins sidecar: timed out after {}s",
                    timeout.as_secs()
                )),
                RecvTimeoutError::Disconnected => {
                    PluginsError::SidecarDisconnected("reply channel closed".to_string())
                }
            }
        })?;
        result.map_err(PluginsError::Operation)
    }
}

fn resolve_watcher(
    watchers: &[WatcherSpec],
    agent_id: &str,
    plugin_id: Option<&str>,
) -> Option<WatcherSpec> {
    let belongs_to_plugin =
        |watcher: &&WatcherSpec| plugin_id.is_none_or(|plugin_id| watcher.plugin_id == plugin_id);
    if let Some(watcher) = watchers
        .iter()
        .filter(belongs_to_plugin)
        .find(|watcher| watcher.agent_id == agent_id)
    {
        return Some(watcher.clone());
    }

    let mut matches = watchers
        .iter()
        .filter(belongs_to_plugin)
        .filter(|watcher| watcher.watcher_agent == agent_id);
    let watcher = matches.next()?.clone();
    matches.next().is_none().then_some(watcher)
}

/// Reads the persisted plugin roots, or an empty list before the first
/// `registerRoots` or when the file is unreadable or corrupt.
fn load_persisted_roots(server_dir: &Path) -> Vec<String> {
    fs::read_to_string(server_dir.join(PLUGIN_ROOTS_FILE))
        .ok()
        .and_then(|contents| serde_json::from_str(&contents).ok())
        .unwrap_or_default()
}

/// Persists the registered plugin roots beside the socket. Best-effort: a
/// failed write only costs project-plugin agents after a server restart.
fn persist_roots(server_dir: &Path, roots: &[String]) {
    let Ok(contents) = serde_json::to_string(roots) else {
        return;
    };
    if let Err(error) = fs::write(server_dir.join(PLUGIN_ROOTS_FILE), contents) {
        eprintln!("failed to persist plugin roots: {error}");
    }
}

/// True when `value` is a lowercase-hex sha256 (64 hex chars). Guards the asset
/// route: the hash is only ever a map key, never interpreted as a path.
fn is_lowercase_hex_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Datelike, Timelike, Utc};
use sha2::{Digest, Sha256};

use crate::sidecar::supervise::{lock, spawn_thread, Backoff, LogGate};
use crate::sidecar::{executable_name, sidecar_executable, workspace_root};
use pragma_constants::{
    AutomationInfo, AutomationRootRegistration, AutomationScope, AutomationStatus,
    AutomationTriggerKind, AutomationTrust, FileContents, ProtocolEventKind,
};
use pragma_protocol::EventFrame;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

const SCAN_INTERVAL: Duration = Duration::from_secs(5);
const CRON_INTERVAL: Duration = Duration::from_secs(20);
/// A sidecar that ran at least this long before exiting was healthy, so its
/// exit resets the respawn backoff instead of growing it.
const HEALTHY_UPTIME: Duration = Duration::from_secs(30);
/// First respawn delay after the sidecar failed, doubled per failure.
const RESPAWN_BASE: Duration = Duration::from_secs(2);
/// Respawn delay cap, and how often a missing sidecar binary is re-checked.
const RESPAWN_MAX: Duration = Duration::from_mins(5);
/// How often an unchanged failure is logged again while it persists.
const LOG_REPEAT_EVERY: Duration = Duration::from_hours(1);
const AUTOMATIONS_DIR: &str = ".pragma/automations";
const TRUST_FILE: &str = "automations-state.json";
const SIDECAR_NAME: &str = "pragma-automations";

/// Automation source files larger than this are reported as `truncated` and not
/// returned across the wire — same cap as the worktree `readFile` path.
const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum AutomationError {
    #[error("automation not found: {0}")]
    NotFound(String),
    #[error("invalid automation request: {0}")]
    InvalidRequest(String),
    #[error("automation operation failed: {0}")]
    Operation(String),
    #[error("automation sidecar disconnected: {0}")]
    SidecarDisconnected(String),
    /// The sidecar cannot be started right now (missing binary, crash loop);
    /// it is retried with backoff rather than on every request.
    #[error("automation sidecar unavailable: {0}")]
    SidecarUnavailable(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct PersistedState {
    #[serde(default)]
    trust: HashMap<String, TrustRecord>,
    #[serde(default)]
    projects: Vec<AutomationRootRegistration>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct TrustRecord {
    verdict: TrustVerdict,
    content_hash: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum TrustVerdict {
    Approved,
    Rejected,
    Pending,
}

#[derive(Clone, Debug)]
struct DiscoveredAutomation {
    info: AutomationInfo,
    content_hash: String,
    schedule: Option<String>,
    root: String,
}

#[derive(Clone, Debug, PartialEq)]
struct AutomationRuntime {
    info: AutomationInfo,
    content_hash: String,
    schedule: Option<String>,
    root: String,
}

fn replace_if_changed<T: PartialEq>(current: &mut T, next: T) -> bool {
    if *current == next {
        return false;
    }
    *current = next;
    true
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum AutomationRequest {
    RegisterRoots {
        #[serde(default)]
        projects: Vec<AutomationRootRegistration>,
    },
    List,
    Approve {
        id: String,
    },
    Reject {
        id: String,
    },
    RunNow {
        id: String,
    },
    ReadSource {
        id: String,
    },
    WriteSource {
        id: String,
        contents: String,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum SidecarEvent {
    Ready,
    Loaded {
        id: String,
        name: String,
        description: String,
        trigger_kind: AutomationTriggerKind,
        schedule: Option<String>,
    },
    Status {
        id: String,
        status: AutomationStatus,
    },
    Error {
        id: Option<String>,
        error: String,
    },
    Log {
        id: String,
        level: String,
        message: String,
        #[serde(default)]
        data: Value,
    },
    Unloaded {
        id: String,
    },
}

pub struct AutomationsRegistry {
    server_dir: PathBuf,
    state_path: PathBuf,
    trust: Mutex<HashMap<String, TrustRecord>>,
    projects: Mutex<Vec<AutomationRootRegistration>>,
    automations: Mutex<HashMap<String, AutomationRuntime>>,
    loaded_hashes: Mutex<HashMap<String, String>>,
    cron_minutes: Mutex<HashMap<String, u64>>,
    pending_subscribers: Mutex<Vec<Sender<EventFrame>>>,
    changed_subscribers: Mutex<Vec<Sender<EventFrame>>>,
    sidecar: AutomationSidecar,
    /// De-duplicates the scan and cron loops' failure lines.
    periodic_log: LogGate,
}

impl AutomationsRegistry {
    #[must_use]
    pub fn new(server_dir: PathBuf) -> Arc<Self> {
        let state_path = server_dir.join(TRUST_FILE);
        let persisted = read_state(&state_path);
        let (sidecar_tx, sidecar_rx) = mpsc::channel();
        let registry = Arc::new(Self {
            server_dir,
            state_path,
            trust: Mutex::new(persisted.trust),
            projects: Mutex::new(persisted.projects),
            automations: Mutex::new(HashMap::new()),
            loaded_hashes: Mutex::new(HashMap::new()),
            cron_minutes: Mutex::new(HashMap::new()),
            pending_subscribers: Mutex::new(Vec::new()),
            changed_subscribers: Mutex::new(Vec::new()),
            sidecar: AutomationSidecar::new(sidecar_tx),
            periodic_log: LogGate::new(LOG_REPEAT_EVERY),
        });
        Self::start_threads(&registry, sidecar_rx);
        registry
    }

    pub fn handle_rpc(&self, payload: Value) -> Result<Value, AutomationError> {
        let request: AutomationRequest = serde_json::from_value(payload)
            .map_err(|err| AutomationError::InvalidRequest(err.to_string()))?;
        match request {
            AutomationRequest::RegisterRoots { projects } => {
                self.register_roots(projects)?;
                self.scan_once()?;
                Ok(json!({ "ok": true }))
            }
            AutomationRequest::List => Ok(serde_json::to_value(self.list())
                .map_err(|err| AutomationError::Operation(err.to_string()))?),
            AutomationRequest::Approve { id } => {
                self.set_verdict(&id, TrustVerdict::Approved)?;
                self.scan_once()?;
                Ok(json!({ "ok": true }))
            }
            AutomationRequest::Reject { id } => {
                self.set_verdict(&id, TrustVerdict::Rejected)?;
                self.scan_once()?;
                Ok(json!({ "ok": true }))
            }
            AutomationRequest::RunNow { id } => {
                self.send_sidecar(&json!({ "type": "runNow", "id": id }))?;
                Ok(json!({ "ok": true }))
            }
            AutomationRequest::ReadSource { id } => serde_json::to_value(self.read_source(&id)?)
                .map_err(|err| AutomationError::Operation(err.to_string())),
            AutomationRequest::WriteSource { id, contents } => {
                self.write_source(&id, &contents)?;
                self.scan_once()?;
                Ok(json!({ "ok": true }))
            }
        }
    }

    pub fn subscribe_pending(
        &self,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), AutomationError> {
        let (tx, rx) = mpsc::channel();
        lock(&self.pending_subscribers).push(tx);
        let pending: Vec<AutomationInfo> = self
            .list()
            .into_iter()
            .filter(|automation| matches!(automation.trust, AutomationTrust::Pending))
            .collect();
        Ok((
            vec![EventFrame::Snapshot {
                subscription: ProtocolEventKind::AutomationPending,
                payload: serde_json::to_value(pending)
                    .map_err(|err| AutomationError::Operation(err.to_string()))?,
            }],
            rx,
        ))
    }

    pub fn subscribe_changed(
        &self,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), AutomationError> {
        let (tx, rx) = mpsc::channel();
        lock(&self.changed_subscribers).push(tx);
        Ok((
            vec![EventFrame::Snapshot {
                subscription: ProtocolEventKind::AutomationsChanged,
                payload: serde_json::to_value(self.list())
                    .map_err(|err| AutomationError::Operation(err.to_string()))?,
            }],
            rx,
        ))
    }

    fn start_threads(registry: &Arc<Self>, sidecar_rx: Receiver<SidecarEvent>) {
        let scanner = Arc::clone(registry);
        let scan = spawn_thread("automations-scan", move || loop {
            let result = scanner.scan_once();
            scanner.report_periodic("scan", result);
            thread::sleep(SCAN_INTERVAL);
        });

        let cron = Arc::clone(registry);
        let tick = spawn_thread("automations-cron", move || loop {
            let result = cron.tick_cron();
            cron.report_periodic("cron", result);
            thread::sleep(CRON_INTERVAL);
        });

        let events = Arc::clone(registry);
        let handler = spawn_thread("automations-events", move || {
            for event in sidecar_rx {
                events.handle_sidecar_event(event);
            }
        });
        // Out of threads at startup: automations degrade (no scans, cron, or
        // status updates), the server and its terminals keep running.
        for (job, started) in [("scan", scan), ("cron", tick), ("events", handler)] {
            if let Err(error) = started {
                eprintln!("automation {job} thread could not start: {error}");
            }
        }
    }

    /// Logs a periodic job's failure once per change (and once on recovery)
    /// instead of every tick. An unavailable sidecar is not logged here at all:
    /// the sidecar supervisor already reported entering that state.
    fn report_periodic(&self, job: &str, result: Result<(), AutomationError>) {
        match result {
            Ok(()) | Err(AutomationError::SidecarUnavailable(_)) => {
                self.periodic_log
                    .recovered(job, &format!("automation {job} recovered"));
            }
            Err(error) => self
                .periodic_log
                .failure(job, &format!("automation {job} failed: {error}")),
        }
    }

    fn register_roots(
        &self,
        projects: Vec<AutomationRootRegistration>,
    ) -> Result<(), AutomationError> {
        *lock(&self.projects) = projects;
        self.persist_state()
    }

    fn set_verdict(&self, id: &str, verdict: TrustVerdict) -> Result<(), AutomationError> {
        let runtime = lock(&self.automations)
            .get(id)
            .cloned()
            .ok_or_else(|| AutomationError::NotFound(id.to_string()))?;
        lock(&self.trust).insert(
            runtime.content_hash.clone(),
            TrustRecord {
                verdict,
                content_hash: runtime.content_hash,
            },
        );
        self.persist_state()
    }

    fn list(&self) -> Vec<AutomationInfo> {
        let mut automations: Vec<AutomationInfo> = lock(&self.automations)
            .values()
            .map(|runtime| runtime.info.clone())
            .collect();
        automations.sort_by(|left, right| left.name.cmp(&right.name));
        automations
    }

    /// Sends one command, (re)starting the sidecar first if it is not running.
    ///
    /// A freshly started sidecar knows nothing, so every trusted automation is
    /// loaded into it before the command; a load is idempotent on the sidecar
    /// side (it unloads first), so a command that is itself a load is harmless.
    fn send_sidecar(&self, command: &Value) -> Result<(), AutomationError> {
        match self.send_with_reload(command) {
            Err(AutomationError::SidecarDisconnected(_)) => {
                // `send` already reset the dead sidecar; one retry starts a
                // fresh one (subject to the spawn backoff).
                self.send_with_reload(command)
            }
            result => result,
        }
    }

    fn send_with_reload(&self, command: &Value) -> Result<(), AutomationError> {
        if self.sidecar.ensure_running()? {
            for automation in self.trusted_automations() {
                self.sidecar
                    .write(&load_command(&automation.info, &automation.root))?;
            }
        }
        self.sidecar.write(command)
    }

    fn trusted_automations(&self) -> Vec<AutomationRuntime> {
        lock(&self.automations)
            .values()
            .filter(|runtime| {
                matches!(
                    runtime.info.trust,
                    AutomationTrust::Trusted | AutomationTrust::Approved
                )
            })
            .cloned()
            .collect()
    }

    /// Reads the `.ts` source file backing an automation straight from disk, on
    /// whichever host owns the server socket (local for local projects, the
    /// remote box for SSH-bridged ones). Shared by global and local automations.
    fn read_source(&self, id: &str) -> Result<FileContents, AutomationError> {
        let path_string = {
            let automations = lock(&self.automations);
            let runtime = automations
                .get(id)
                .ok_or_else(|| AutomationError::NotFound(id.to_string()))?;
            runtime.info.path.clone()
        };
        let path = Path::new(&path_string);
        let metadata = fs::metadata(path)
            .map_err(|err| AutomationError::Operation(format!("stat {}: {err}", path.display())))?;
        let byte_size = metadata.len();
        if byte_size > MAX_SOURCE_BYTES {
            return Ok(FileContents {
                path: path_string,
                text: String::new(),
                binary: false,
                truncated: true,
                byte_size,
            });
        }
        let bytes = fs::read(path)
            .map_err(|err| AutomationError::Operation(format!("read {}: {err}", path.display())))?;
        match String::from_utf8(bytes) {
            Ok(text) => Ok(FileContents {
                path: path_string,
                text,
                binary: false,
                truncated: false,
                byte_size,
            }),
            Err(_) => Ok(FileContents {
                path: path_string,
                text: String::new(),
                binary: true,
                truncated: false,
                byte_size,
            }),
        }
    }

    /// Overwrites the `.ts` source file backing an automation with UTF-8 text.
    fn write_source(&self, id: &str, contents: &str) -> Result<(), AutomationError> {
        let path_string = {
            let automations = lock(&self.automations);
            let runtime = automations
                .get(id)
                .ok_or_else(|| AutomationError::NotFound(id.to_string()))?;
            runtime.info.path.clone()
        };
        let path = Path::new(&path_string);
        fs::write(path, contents)
            .map_err(|err| AutomationError::Operation(format!("write {}: {err}", path.display())))
    }

    fn scan_once(&self) -> Result<(), AutomationError> {
        let discovered = self.discover()?;
        let mut pending_to_emit = Vec::new();
        let mut load_commands = Vec::new();
        let mut unload_ids = Vec::new();
        let mut next = HashMap::new();
        let current_ids: HashSet<String> =
            discovered.iter().map(|item| item.info.id.clone()).collect();
        let previous = lock(&self.automations).clone();

        {
            let mut loaded_hashes = lock(&self.loaded_hashes);
            for item in discovered {
                let id = item.info.id.clone();
                let newly_pending = matches!(item.info.trust, AutomationTrust::Pending)
                    && previous.get(&id).is_none_or(|old| {
                        !matches!(old.info.trust, AutomationTrust::Pending)
                            || old.content_hash != item.content_hash
                    });
                if newly_pending {
                    pending_to_emit.push(item.info.clone());
                }
                if matches!(
                    item.info.trust,
                    AutomationTrust::Trusted | AutomationTrust::Approved
                ) {
                    let needs_load = loaded_hashes.get(&id) != Some(&item.content_hash);
                    if needs_load {
                        loaded_hashes.insert(id.clone(), item.content_hash.clone());
                        load_commands.push(item.clone());
                    }
                } else if loaded_hashes.remove(&id).is_some() {
                    unload_ids.push(id.clone());
                }
                next.insert(
                    id,
                    AutomationRuntime {
                        info: item.info,
                        content_hash: item.content_hash,
                        schedule: item.schedule,
                        root: item.root,
                    },
                );
            }

            let previous_ids: Vec<String> = loaded_hashes.keys().cloned().collect();
            for id in previous_ids {
                if !current_ids.contains(&id) {
                    loaded_hashes.remove(&id);
                    unload_ids.push(id);
                }
            }
        }

        let changed = replace_if_changed(&mut *lock(&self.automations), next);
        // A sidecar that is not running has nothing loaded to unload, and
        // starting one just to tell it so would also reload everything else.
        if self.sidecar.is_running() {
            for id in unload_ids {
                let _ = self.send_sidecar(&json!({ "type": "unload", "id": id }));
            }
        }
        let mut load_error = None;
        for item in load_commands {
            if let Err(error) = self.load_sidecar(&item) {
                // Not loaded after all: forget the hash so the next scan
                // retries it, instead of believing it is running forever.
                lock(&self.loaded_hashes).remove(&item.info.id);
                load_error.get_or_insert(error);
            }
        }
        for automation in pending_to_emit {
            self.broadcast_pending(&automation);
        }
        if changed {
            let _ = self.persist_state();
            self.broadcast_changed();
        }
        load_error.map_or(Ok(()), Err)
    }

    fn discover(&self) -> Result<Vec<DiscoveredAutomation>, AutomationError> {
        let mut discovered = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            // Global automations are confined to the automations dir itself;
            // without the override the fallback root would be $HOME.
            let dir = PathBuf::from(home).join(".pragma/automations");
            let root = dir.to_string_lossy().into_owned();
            self.discover_dir(
                &dir,
                AutomationScope::Global,
                None,
                Some(&root),
                &mut discovered,
            )?;
        }
        let projects = lock(&self.projects).clone();
        // Only the project root is scanned. A worktree is a checkout of the same
        // `.pragma/automations` files at a new path, so scanning them made every
        // worktree creation surface a fresh copy of each automation — a new id
        // per path, and an approval prompt for source the user had already
        // approved. Automations are project-scoped; a worktree does not get its
        // own.
        for project in projects {
            self.discover_dir(
                &Path::new(&project.project_path).join(AUTOMATIONS_DIR),
                AutomationScope::Local,
                Some(project.project_id.as_str()),
                None,
                &mut discovered,
            )?;
        }
        Ok(discovered)
    }

    fn discover_dir(
        &self,
        dir: &Path,
        scope: AutomationScope,
        project_id: Option<&str>,
        root_override: Option<&str>,
        discovered: &mut Vec<DiscoveredAutomation>,
    ) -> Result<(), AutomationError> {
        if !dir.exists() {
            return Ok(());
        }
        let root = root_override.map_or_else(
            || {
                dir.parent()
                    .and_then(Path::parent)
                    .unwrap_or(dir)
                    .to_string_lossy()
                    .into_owned()
            },
            ToOwned::to_owned,
        );
        for path in automation_files(dir)? {
            let source = fs::read_to_string(&path).map_err(|err| {
                AutomationError::Operation(format!("read {}: {err}", path.display()))
            })?;
            let content_hash = stable_hash(&source);
            let id = format!("automation-{}", stable_hash(&path.to_string_lossy()));
            let metadata = parse_metadata(&source, &path);
            let trust = self.trust_for(&content_hash, scope);
            let status = match trust {
                AutomationTrust::Trusted | AutomationTrust::Approved => AutomationStatus::Loaded,
                AutomationTrust::Pending => AutomationStatus::Pending,
                AutomationTrust::Rejected => AutomationStatus::Rejected,
            };
            let dir_relative_path = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let relative_path = if matches!(scope, AutomationScope::Local) {
                format!("{AUTOMATIONS_DIR}/{dir_relative_path}")
            } else {
                dir_relative_path
            };
            let next_run_at = metadata
                .schedule
                .as_deref()
                .and_then(|schedule| next_matching_minute(schedule, now_minutes()))
                .map(|minute| (minute * 60).to_string());
            discovered.push(DiscoveredAutomation {
                info: AutomationInfo {
                    id,
                    name: metadata.name,
                    description: metadata.description,
                    path: path.to_string_lossy().into_owned(),
                    relative_path,
                    source_version: content_hash.clone(),
                    scope,
                    trust,
                    trigger_kind: metadata.trigger_kind,
                    status,
                    project_id: project_id.map(ToOwned::to_owned),
                    worktree_id: None,
                    worktree_label: None,
                    last_run_at: None,
                    next_run_at,
                    error: None,
                },
                content_hash,
                schedule: metadata.schedule,
                root: root.clone(),
            });
        }
        Ok(())
    }

    fn trust_for(&self, content_hash: &str, scope: AutomationScope) -> AutomationTrust {
        if matches!(scope, AutomationScope::Global) {
            return AutomationTrust::Trusted;
        }
        let mut trust = lock(&self.trust);
        match trust.get(content_hash) {
            Some(record) if matches!(record.verdict, TrustVerdict::Approved) => {
                AutomationTrust::Approved
            }
            Some(record) if matches!(record.verdict, TrustVerdict::Rejected) => {
                AutomationTrust::Rejected
            }
            Some(record) if matches!(record.verdict, TrustVerdict::Pending) => {
                AutomationTrust::Pending
            }
            _ => {
                trust.insert(
                    content_hash.to_string(),
                    TrustRecord {
                        verdict: TrustVerdict::Pending,
                        content_hash: content_hash.to_string(),
                    },
                );
                AutomationTrust::Pending
            }
        }
    }

    fn load_sidecar(&self, item: &DiscoveredAutomation) -> Result<(), AutomationError> {
        self.send_load_command(&item.info, &item.root)
    }

    fn send_load_command(&self, info: &AutomationInfo, root: &str) -> Result<(), AutomationError> {
        self.send_sidecar(&load_command(info, root))
    }

    fn tick_cron(&self) -> Result<(), AutomationError> {
        let minute = now_minutes();
        let automations: Vec<AutomationRuntime> =
            lock(&self.automations).values().cloned().collect();
        let mut cron_minutes = lock(&self.cron_minutes);
        let mut first_error = None;
        for automation in automations {
            let Some(schedule) = automation.schedule.as_deref() else {
                continue;
            };
            if !matches!(
                automation.info.trust,
                AutomationTrust::Trusted | AutomationTrust::Approved
            ) {
                continue;
            }
            if cron_matches(schedule, minute)
                && cron_minutes.get(&automation.info.id) != Some(&minute)
            {
                cron_minutes.insert(automation.info.id.clone(), minute);
                // One automation's failure must not skip the others due now.
                if let Err(error) =
                    self.send_sidecar(&json!({ "type": "runNow", "id": automation.info.id }))
                {
                    first_error.get_or_insert(error);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn handle_sidecar_event(&self, event: SidecarEvent) {
        match event {
            SidecarEvent::Ready => {}
            SidecarEvent::Loaded {
                id,
                name,
                description,
                trigger_kind,
                schedule,
            } => {
                {
                    let mut automations = lock(&self.automations);
                    if let Some(runtime) = automations.get_mut(&id) {
                        runtime.info.name = name;
                        runtime.info.description = description;
                        runtime.info.trigger_kind = trigger_kind;
                        runtime.info.status = AutomationStatus::Idle;
                        runtime.info.error = None;
                        runtime.schedule = schedule;
                    }
                }
                self.broadcast_changed();
            }
            SidecarEvent::Status { id, status } => {
                {
                    let mut automations = lock(&self.automations);
                    if let Some(runtime) = automations.get_mut(&id) {
                        runtime.info.status = status;
                        if matches!(runtime.info.status, AutomationStatus::Running) {
                            runtime.info.last_run_at = Some(now_seconds().to_string());
                        }
                    }
                }
                self.broadcast_changed();
            }
            SidecarEvent::Error { id, error } => {
                if let Some(id) = id {
                    {
                        let mut automations = lock(&self.automations);
                        if let Some(runtime) = automations.get_mut(&id) {
                            runtime.info.status = AutomationStatus::Error;
                            runtime.info.error = Some(error);
                        }
                    }
                    self.broadcast_changed();
                } else {
                    eprintln!("automation sidecar error: {error}");
                }
            }
            SidecarEvent::Log {
                id,
                level,
                message,
                data,
            } => {
                eprintln!("automation {id} {level}: {message} {data}");
            }
            SidecarEvent::Unloaded { id } => {
                {
                    let mut automations = lock(&self.automations);
                    if let Some(runtime) = automations.get_mut(&id) {
                        runtime.info.status = AutomationStatus::Pending;
                    }
                }
                self.broadcast_changed();
            }
        }
    }

    fn broadcast_pending(&self, automation: &AutomationInfo) {
        let event = EventFrame::Delta {
            subscription: ProtocolEventKind::AutomationPending,
            payload: json!({ "automation": automation }),
        };
        {
            let mut subscribers = lock(&self.pending_subscribers);
            subscribers.retain(|tx| tx.send(event.clone()).is_ok());
        }
    }

    fn broadcast_changed(&self) {
        let automations = self.list();
        let event = EventFrame::Delta {
            subscription: ProtocolEventKind::AutomationsChanged,
            payload: serde_json::to_value(automations).unwrap_or_else(|_| Value::Array(Vec::new())),
        };
        {
            let mut subscribers = lock(&self.changed_subscribers);
            subscribers.retain(|tx| tx.send(event.clone()).is_ok());
        }
    }

    fn persist_state(&self) -> Result<(), AutomationError> {
        let state = PersistedState {
            trust: lock(&self.trust).clone(),
            projects: lock(&self.projects).clone(),
        };
        fs::create_dir_all(&self.server_dir)
            .map_err(|err| AutomationError::Operation(format!("create state dir: {err}")))?;
        let json = serde_json::to_string_pretty(&state)
            .map_err(|err| AutomationError::Operation(err.to_string()))?;
        fs::write(&self.state_path, json)
            .map_err(|err| AutomationError::Operation(format!("write state: {err}")))
    }
}

/// One running sidecar process and when it started.
struct RunningSidecar {
    child: Child,
    started: Instant,
}

/// Supervises the single `pragma-automations` sidecar.
///
/// Spawning is gated by a [`Backoff`]: a sidecar that keeps exiting within
/// [`HEALTHY_UPTIME`] is restarted with exponential delay, and one that cannot
/// be spawned at all because its binary is missing opens the circuit and is
/// re-checked only every [`RESPAWN_MAX`] — each state logged once, not every
/// scan and cron tick.
struct AutomationSidecar {
    tx: Sender<SidecarEvent>,
    make_command: fn() -> Command,
    child: Mutex<Option<RunningSidecar>>,
    stdin: Mutex<Option<ChildStdin>>,
    backoff: Mutex<Backoff>,
    /// Why the last start failed, reported to callers while backing off.
    last_error: Mutex<String>,
    log: LogGate,
}

impl AutomationSidecar {
    fn new(tx: Sender<SidecarEvent>) -> Self {
        Self::with_command(tx, sidecar_command)
    }

    fn with_command(tx: Sender<SidecarEvent>, make_command: fn() -> Command) -> Self {
        Self {
            tx,
            make_command,
            child: Mutex::new(None),
            stdin: Mutex::new(None),
            backoff: Mutex::new(Backoff::new(RESPAWN_BASE, RESPAWN_MAX)),
            last_error: Mutex::new(String::new()),
            log: LogGate::new(LOG_REPEAT_EVERY),
        }
    }

    /// Whether a sidecar process is currently alive.
    fn is_running(&self) -> bool {
        lock(&self.child)
            .as_mut()
            .is_some_and(|running| matches!(running.child.try_wait(), Ok(None)))
    }

    /// Writes one command line to the running sidecar.
    fn write(&self, command: &Value) -> Result<(), AutomationError> {
        let result = {
            let mut stdin = lock(&self.stdin);
            let Some(stdin) = stdin.as_mut() else {
                return Err(AutomationError::SidecarDisconnected(
                    "automation sidecar stdin unavailable".to_string(),
                ));
            };
            writeln!(stdin, "{command}").and_then(|()| stdin.flush())
        };
        match result {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => {
                self.reset("its input pipe closed");
                Err(AutomationError::SidecarDisconnected(err.to_string()))
            }
            Err(err) => Err(AutomationError::Operation(format!(
                "write sidecar command: {err}"
            ))),
        }
    }

    /// Kills the sidecar (with anything it started) and reaps it.
    fn reset(&self, reason: &str) {
        let running = lock(&self.child).take();
        lock(&self.stdin).take();
        if let Some(running) = running {
            self.retire(running, reason);
        }
    }

    /// Ends and reaps a sidecar that is being replaced, recording how long it
    /// lived for the respawn backoff.
    fn retire(&self, mut running: RunningSidecar, reason: &str) {
        if matches!(running.child.try_wait(), Ok(None)) {
            let _ = pragma_platform::process::kill_tree(running.child.id());
            let _ = running.child.kill();
        }
        let _ = running.child.wait();
        let lived = running.started.elapsed();
        let mut backoff = lock(&self.backoff);
        if lived < HEALTHY_UPTIME {
            let delay = backoff.failed(Instant::now());
            drop(backoff);
            // The reason, not the uptime, is the message: an uptime that
            // differs every time would defeat the de-duplication.
            self.log.failure(
                "exit",
                &format!(
                    "automation sidecar stopped soon after starting ({reason}); restarting with \
                     backoff (next in {}s)",
                    delay.as_secs()
                ),
            );
        } else {
            backoff.succeeded();
            drop(backoff);
            self.log.clear("exit");
            eprintln!("automation sidecar stopped ({reason}); restarting it");
        }
    }

    /// Starts the sidecar unless one is running. Returns `true` when it started
    /// a new one (whose automations must then be loaded).
    fn ensure_running(&self) -> Result<bool, AutomationError> {
        let mut current = lock(&self.child);
        if let Some(running) = current.as_mut() {
            let reason = match running.child.try_wait() {
                Ok(None) => return Ok(false),
                Ok(Some(status)) => format!("exited: {status}"),
                Err(error) => format!("could not be polled: {error}"),
            };
            lock(&self.stdin).take();
            if let Some(running) = current.take() {
                self.retire(running, &reason);
            }
        }
        let now = Instant::now();
        {
            let backoff = lock(&self.backoff);
            if !backoff.ready(now) {
                return Err(AutomationError::SidecarUnavailable(format!(
                    "{}; next attempt in {}s",
                    lock(&self.last_error),
                    backoff.remaining(now).as_secs()
                )));
            }
        }
        let mut command = (self.make_command)();
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => return Err(self.spawn_failed(&error, now)),
        };
        if lock(&self.backoff).is_open() {
            // The circuit opened on a missing binary; it is back.
            lock(&self.backoff).succeeded();
            self.log
                .recovered("spawn", "automation sidecar is available again");
        }
        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AutomationError::Operation(
                "automation sidecar stdin missing".to_string(),
            ));
        };
        if let Err(error) = self.drain_output(&mut child) {
            // An undrained pipe would eventually stall the sidecar on a write.
            let _ = child.kill();
            let _ = child.wait();
            return Err(self.spawn_failed(&error, now));
        }
        *lock(&self.stdin) = Some(stdin);
        *current = Some(RunningSidecar {
            child,
            started: now,
        });
        Ok(true)
    }

    /// Starts the threads that read the sidecar's stdout (events) and stderr
    /// (logged), so neither pipe can fill up and stall it.
    fn drain_output(&self, child: &mut Child) -> std::io::Result<()> {
        if let Some(stdout) = child.stdout.take() {
            let tx = self.tx.clone();
            spawn_thread("automations-stdout", move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    match serde_json::from_str::<SidecarEvent>(&line) {
                        Ok(event) => {
                            let _ = tx.send(event);
                        }
                        Err(err) => {
                            eprintln!("automation sidecar emitted invalid JSON: {err}: {line}");
                        }
                    }
                }
            })?;
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_thread("automations-stderr", move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    eprintln!("automation sidecar: {line}");
                }
            })?;
        }
        Ok(())
    }

    /// Records a failed spawn. A missing (or non-executable) binary will not
    /// fix itself, so it opens the circuit; anything else backs off.
    fn spawn_failed(&self, error: &std::io::Error, now: Instant) -> AutomationError {
        let message = format!("spawn automation sidecar: {error}");
        let permanent = matches!(
            error.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
        );
        let mut backoff = lock(&self.backoff);
        if permanent {
            backoff.tripped(now);
        } else {
            backoff.failed(now);
        }
        drop(backoff);
        let line = if permanent {
            format!(
                "{message}; automations are paused and the sidecar is re-checked every {}s",
                RESPAWN_MAX.as_secs()
            )
        } else {
            format!("{message}; retrying with backoff")
        };
        self.log.failure("spawn", &line);
        lock(&self.last_error).clone_from(&message);
        AutomationError::SidecarUnavailable(message)
    }
}

fn load_command(info: &AutomationInfo, root: &str) -> Value {
    json!({
        "type": "load",
        "id": info.id,
        "path": info.path,
        "sourceVersion": info.source_version,
        "root": root,
        "scope": info.scope,
        "projectId": info.project_id,
        "worktreeId": info.worktree_id,
    })
}

fn sidecar_command() -> Command {
    if cfg!(debug_assertions) {
        let mut command = pragma_platform::process::command("bun");
        command
            .arg("packages/automations/src/cli.ts")
            .current_dir(workspace_root())
            .env("PRAGMA_AUTOMATIONS_CACHE", automation_cache_dir());
        command
    } else {
        let mut command =
            pragma_platform::process::command(sidecar_executable(&executable_name(SIDECAR_NAME)));
        command.env("PRAGMA_AUTOMATIONS_CACHE", automation_cache_dir());
        command
    }
}

fn automation_cache_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(".pragma/automation-cache")
}

fn read_state(path: &Path) -> PersistedState {
    let state = File::open(path)
        .ok()
        .and_then(|file| serde_json::from_reader(file).ok())
        .unwrap_or(PersistedState {
            trust: HashMap::new(),
            projects: Vec::new(),
        });
    // Trust is keyed by content hash so a cloned automation (same content, new
    // path) keeps its verdict. Older state keyed trust by the path-derived
    // automation id; re-key those records onto their content hash instead of
    // dropping them and forcing a re-approval.
    let trust = state
        .trust
        .into_values()
        .map(|record| (record.content_hash.clone(), record))
        .collect();
    PersistedState {
        trust,
        projects: state.projects,
    }
}

fn automation_files(dir: &Path) -> Result<Vec<PathBuf>, AutomationError> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(files),
        Err(err) => {
            return Err(AutomationError::Operation(format!(
                "read {}: {err}",
                dir.display()
            )))
        }
    };
    for entry in entries {
        let entry = entry.map_err(|err| AutomationError::Operation(err.to_string()))?;
        let path = entry.path();
        if path.is_dir() {
            files.extend(automation_files(&path)?);
        } else if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("ts" | "js")
        ) {
            files.push(path);
        }
    }
    Ok(files)
}

#[derive(Clone, Debug)]
struct Metadata {
    name: String,
    description: String,
    trigger_kind: AutomationTriggerKind,
    schedule: Option<String>,
}

fn parse_metadata(source: &str, path: &Path) -> Metadata {
    let fallback = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Automation")
        .replace(['-', '_'], " ");
    let trigger_kind = if source.contains("type: \"cron\"") || source.contains("type: 'cron'") {
        AutomationTriggerKind::Cron
    } else if source.contains("type: \"event\"") || source.contains("type: 'event'") {
        AutomationTriggerKind::Event
    } else {
        AutomationTriggerKind::Unknown
    };
    Metadata {
        name: string_property(source, "name").unwrap_or(fallback),
        description: string_property(source, "description").unwrap_or_default(),
        trigger_kind,
        schedule: string_property(source, "schedule"),
    }
}

fn string_property(source: &str, key: &str) -> Option<String> {
    let key_pos = source.find(key)?;
    let after_key = &source[key_pos + key.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    let quote = after_colon.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let mut escaped = false;
    let mut value = String::new();
    for ch in after_colon[1..].chars() {
        if escaped {
            value.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return Some(value);
        } else {
            value.push(ch);
        }
    }
    None
}

/// Deterministic, toolchain-stable hash used for automation IDs and content-trust
/// gating. Uses SHA-256 (not `DefaultHasher`, whose algorithm is not guaranteed
/// stable across Rust releases) truncated to 16 hex chars so persisted IDs and
/// trust records stay valid across binary rebuilds.
fn stable_hash(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(value.as_bytes());
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn now_minutes() -> u64 {
    now_seconds() / 60
}

fn cron_matches(schedule: &str, minute: u64) -> bool {
    let parts: Vec<&str> = schedule.split_whitespace().collect();
    let [minute_field, hour_field, day_field, month_field, weekday_field] = parts[..] else {
        return false;
    };
    // Derive the real calendar fields from a UTC timestamp instead of assuming
    // fixed 31-day months, so day-of-month and month cron fields fire correctly.
    let Some(when) = minute
        .checked_mul(60)
        .and_then(|secs| i64::try_from(secs).ok())
        .and_then(|secs| DateTime::<Utc>::from_timestamp(secs, 0))
    else {
        return false;
    };
    let minute_of_hour = u64::from(when.minute());
    let hour = u64::from(when.hour());
    let day = u64::from(when.day());
    let month = u64::from(when.month());
    let weekday = u64::from(when.weekday().num_days_from_sunday());
    field_matches(minute_field, minute_of_hour, 0, 59)
        && field_matches(hour_field, hour, 0, 23)
        && field_matches(day_field, day, 1, 31)
        && field_matches(month_field, month, 1, 12)
        && field_matches(weekday_field, weekday, 0, 6)
}

fn next_matching_minute(schedule: &str, start: u64) -> Option<u64> {
    (start + 1..=start + 60 * 24 * 31).find(|minute| cron_matches(schedule, *minute))
}

fn field_matches(field: &str, value: u64, min: u64, max: u64) -> bool {
    field
        .split(',')
        .any(|part| part_matches(part, value, min, max))
}

fn part_matches(part: &str, value: u64, min: u64, max: u64) -> bool {
    if part == "*" {
        return true;
    }
    if let Some(step) = part
        .strip_prefix("*/")
        .and_then(|raw| raw.parse::<u64>().ok())
    {
        return step != 0 && value.saturating_sub(min).is_multiple_of(step);
    }
    if let Some((start, end)) = part.split_once('-') {
        let Ok(start) = start.parse::<u64>() else {
            return false;
        };
        let Ok(end) = end.parse::<u64>() else {
            return false;
        };
        return value >= start && value <= end && start >= min && end <= max;
    }
    part.parse::<u64>()
        .is_ok_and(|parsed| parsed == value && parsed >= min && parsed <= max)
}

#[cfg(test)]
mod tests {
    use super::{
        cron_matches, parse_metadata, read_state, replace_if_changed, AutomationError,
        AutomationSidecar, PersistedState, SidecarEvent, TrustRecord, TrustVerdict,
    };

    fn missing_binary() -> std::process::Command {
        pragma_platform::process::command("/definitely/not/pragma-automations")
    }

    /// A missing sidecar binary is tried once, then refused fast until the
    /// circuit's re-check time — not respawned on every scan and cron tick.
    #[test]
    fn a_missing_sidecar_opens_the_circuit() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let sidecar = AutomationSidecar::with_command(tx, missing_binary);
        let first = sidecar.ensure_running().expect_err("missing binary");
        assert!(
            matches!(&first, AutomationError::SidecarUnavailable(message) if message.contains("spawn")),
            "{first:?}"
        );
        assert!(super::lock(&sidecar.backoff).is_open());
        for _ in 0..50 {
            let error = sidecar.ensure_running().expect_err("still missing");
            assert!(
                matches!(&error, AutomationError::SidecarUnavailable(message) if message.contains("next attempt")),
                "{error:?}"
            );
        }
        assert_eq!(super::lock(&sidecar.backoff).failures(), 1, "spawned once");
        assert!(!sidecar.is_running());
    }

    #[cfg(unix)]
    fn exits_immediately() -> std::process::Command {
        let mut command = pragma_platform::process::command("sh");
        command.args(["-c", "exit 0"]);
        command
    }

    /// A sidecar that exits right after starting is restarted with backoff,
    /// not on every request.
    #[cfg(unix)]
    #[test]
    fn a_crash_looping_sidecar_is_backed_off() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let sidecar = AutomationSidecar::with_command(tx, exits_immediately);
        assert!(sidecar.ensure_running().expect("first start"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while sidecar.is_running() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let error = sidecar.ensure_running().expect_err("backing off");
        assert!(
            matches!(error, AutomationError::SidecarUnavailable(_)),
            "{error:?}"
        );
        assert_eq!(super::lock(&sidecar.backoff).failures(), 1);
        assert!(
            super::lock(&sidecar.child).is_none(),
            "the dead child was reaped"
        );
    }

    #[test]
    fn malformed_cron_fields_never_match() {
        assert!(!cron_matches("* * * *", 123));
        assert!(!cron_matches("*/0 * * * *", 123));
        assert!(!cron_matches("a-b * * * *", 123));
        assert!(!cron_matches("* * * * *", u64::MAX));
    }

    #[test]
    fn read_state_rekeys_trust_onto_content_hash() {
        let dir = std::env::temp_dir().join(format!("pragma-trust-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("automations-state.json");
        // Legacy state keyed trust by the path-derived automation id. It must be
        // re-keyed onto the content hash so a cloned automation keeps its verdict.
        let legacy = PersistedState {
            trust: [(
                "automation-0123abcd".to_string(),
                TrustRecord {
                    verdict: TrustVerdict::Approved,
                    content_hash: "content-1".to_string(),
                },
            )]
            .into(),
            projects: Vec::new(),
        };
        std::fs::write(&path, serde_json::to_string(&legacy).unwrap()).unwrap();

        let state = read_state(&path);
        assert!(!state.trust.contains_key("automation-0123abcd"));
        assert_eq!(
            state.trust.get("content-1").map(|record| record.verdict),
            Some(TrustVerdict::Approved)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unchanged_scan_state_is_retained() {
        let mut current = vec!["automation-a".to_string()];
        assert!(!replace_if_changed(
            &mut current,
            vec!["automation-a".to_string()]
        ));
        assert!(replace_if_changed(
            &mut current,
            vec!["automation-b".to_string()]
        ));
        assert_eq!(current, ["automation-b"]);
    }

    #[test]
    fn parses_camel_case_sidecar_loaded_event() {
        let event: SidecarEvent = serde_json::from_str(
            r#"{"type":"loaded","id":"automation-1","name":"Watch","description":"d","triggerKind":"event","schedule":null}"#,
        )
        .expect("loaded event must parse");
        assert!(matches!(event, SidecarEvent::Loaded { .. }));
    }

    #[test]
    fn parses_static_metadata() {
        let metadata = parse_metadata(
            r#"export default defineAutomation({ name: "Nightly", description: "Runs", trigger: { type: "cron", schedule: "0 3 * * *" }, run() {} })"#,
            std::path::Path::new("nightly.ts"),
        );
        assert_eq!(metadata.name, "Nightly");
        assert_eq!(metadata.description, "Runs");
        assert_eq!(metadata.schedule.as_deref(), Some("0 3 * * *"));
    }

    #[test]
    fn matches_basic_cron_fields() {
        assert!(cron_matches("* * * * *", 123));
        assert!(cron_matches("*/5 * * * *", 125));
        assert!(!cron_matches("*/5 * * * *", 126));
    }

    #[test]
    fn derives_real_calendar_day_and_month() {
        // 2021-02-01 00:00 UTC = 1_612_137_600 s = 26_868_960 epoch-minutes.
        // A naive 31-day-month scheme would report day 1 of the "13th" cycle
        // here; the chrono-based derivation must report day 1, month 2, Monday.
        let feb_first = 26_868_960;
        assert!(cron_matches("0 0 1 2 *", feb_first));
        assert!(cron_matches("0 0 1 2 1", feb_first)); // Monday
        assert!(!cron_matches("0 0 1 1 *", feb_first)); // not January
        assert!(!cron_matches("0 0 32 * *", feb_first)); // no 32nd day
    }
}

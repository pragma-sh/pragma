//! Background delivery of agent alerts to paired phones.
//!
//! The gateway is the process a phone talks to, so it is also the process that
//! pushes to it: it subscribes to the host's agent status stream, decides which
//! reports are worth waking a phone for, and sends them through Expo. That keeps
//! push working while the desktop window is closed, as long as the host is up.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use pragma_constants::ProtocolEventKind;
use pragma_protocol::{
    read_frame, AgentAttentionKind, AgentStatus, EventFrame, Frame, ServerFrame, WorkspaceSnapshot,
};
use serde_json::{json, Value};

use crate::backoff::{Backoff, TransitionLog};
use crate::client::GatewayClient;
use crate::devices::DeviceRegistry;
use crate::error::GatewayError;

use super::expo::{self, PushMessage};
use super::presence::DesktopPresence;
use super::text::{alert_body, alert_title};
use super::workspace::WorkspaceMirror;

/// First wait before reconnecting a dropped host event stream.
const RECONNECT_INITIAL: Duration = Duration::from_secs(1);
/// Longest wait between reconnect attempts while the host stays down.
const RECONNECT_MAX: Duration = Duration::from_mins(1);
/// A stream that stayed up this long resets the reconnect backoff.
const RECONNECT_STABLE_AFTER: Duration = Duration::from_secs(30);
/// Distinct delivery errors remembered for de-duplication before the set is
/// cleared (so a long-lived gateway eventually repeats a still-current error).
const LOGGED_ERRORS_CAP: usize = 256;
/// How long a resolved agent catalog is reused before a name miss refetches it.
const CATALOG_TTL: Duration = Duration::from_mins(1);

/// Everything the push threads need from the gateway.
#[derive(Clone)]
pub struct PushWorker {
    client: GatewayClient,
    devices: Arc<Mutex<DeviceRegistry>>,
    presence: DesktopPresence,
    workspace: WorkspaceMirror,
    http: reqwest::blocking::Client,
    latch: Arc<Mutex<HashMap<String, AgentStatus>>>,
    catalog: Arc<Mutex<AgentNames>>,
    /// Delivery errors already logged: each distinct one is printed once.
    logged_errors: Arc<Mutex<HashSet<String>>>,
}

#[derive(Default)]
struct AgentNames {
    names: HashMap<String, String>,
    fetched_at: Option<Instant>,
}

impl PushWorker {
    /// Creates a worker. Returns `None` when no HTTP client can be built, which
    /// leaves the rest of the gateway working without push.
    #[must_use]
    pub fn new(
        client: GatewayClient,
        devices: Arc<Mutex<DeviceRegistry>>,
        presence: DesktopPresence,
    ) -> Option<Self> {
        let http = reqwest::blocking::Client::builder().build().ok()?;
        Some(Self {
            client,
            devices,
            presence,
            workspace: WorkspaceMirror::default(),
            http,
            latch: Arc::new(Mutex::new(HashMap::new())),
            catalog: Arc::new(Mutex::new(AgentNames::default())),
            logged_errors: Arc::new(Mutex::new(HashSet::new())),
        })
    }

    /// Starts the workspace-mirror and agent-status threads. Both reconnect for
    /// as long as the gateway runs; a host restart is an ordinary reconnect,
    /// paced by exponential backoff with jitter.
    pub fn start(&self) {
        let mirror_worker = self.clone();
        thread::spawn(move || {
            reconnect_forever("push: workspace mirror", |connected| {
                mirror_worker.mirror_workspace(connected)
            });
        });
        let alert_worker = self.clone();
        thread::spawn(move || {
            reconnect_forever("push: agent stream", |connected| {
                alert_worker.watch_agents(connected)
            });
        });
    }

    /// Sends one notification to every registered phone, outside the agent
    /// stream. Used by `POST /v1/push/test`, whose whole purpose is telling the
    /// user why a phone is not being woken — so Expo's per-message rejections
    /// come back with the count rather than only reaching the log.
    pub fn notify_all(&self, title: &str, body: &str, data: &Value) -> Result<TestReport, String> {
        let tokens = self.push_tokens();
        if tokens.is_empty() {
            return Ok(TestReport::default());
        }
        let messages: Vec<PushMessage> = tokens
            .into_iter()
            .map(|token| PushMessage {
                to: token,
                title: title.to_string(),
                body: body.to_string(),
                data: data.clone(),
                sound: "default",
            })
            .collect();
        let sent = messages.len();
        let outcome = expo::send(&self.http, &messages)?;
        self.forget(&outcome.dead);
        Ok(TestReport {
            sent,
            errors: outcome.errors,
        })
    }

    fn mirror_workspace(&self, connected: &mut dyn FnMut()) -> Result<(), StreamEnd> {
        let mut stream = self
            .client
            .subscribe_stream(ProtocolEventKind::Workspace, None, None)
            .map_err(StreamEnd::Connect)?;
        connected();
        loop {
            let Frame::Json(bytes) = read_frame(&mut stream).map_err(StreamEnd::Read)? else {
                continue;
            };
            let Ok(ServerFrame::Event(
                EventFrame::Snapshot {
                    subscription: ProtocolEventKind::Workspace,
                    payload,
                }
                | EventFrame::Delta {
                    subscription: ProtocolEventKind::Workspace,
                    payload,
                },
            )) = serde_json::from_slice::<ServerFrame>(&bytes)
            else {
                continue;
            };
            if let Ok(snapshot) = serde_json::from_value::<WorkspaceSnapshot>(payload) {
                self.workspace.replace(snapshot);
            }
        }
    }

    fn watch_agents(&self, connected: &mut dyn FnMut()) -> Result<(), StreamEnd> {
        let mut stream = self
            .client
            .subscribe_agents_stream()
            .map_err(StreamEnd::Connect)?;
        connected();
        loop {
            let Frame::Json(bytes) = read_frame(&mut stream).map_err(StreamEnd::Read)? else {
                continue;
            };
            if let Ok(ServerFrame::Event(EventFrame::Agent {
                worktree_id,
                tab_id,
                agent,
                status,
                attention_kind,
                request_id,
                ..
            })) = serde_json::from_slice::<ServerFrame>(&bytes)
            {
                self.handle_report(&Report {
                    worktree_id,
                    tab_id,
                    agent,
                    status,
                    attention_kind,
                    request_id,
                });
            }
        }
    }

    fn handle_report(&self, report: &Report) {
        let Some(status) = report.status else {
            return;
        };
        if matches!(status, AgentStatus::Running | AgentStatus::Cleared) {
            // The agent moved on, so its next completion is a new event.
            self.release(report);
            return;
        }
        if !matches!(status, AgentStatus::Done | AgentStatus::Attention) || !self.latch(report) {
            return;
        }
        // The user is at the desktop and already saw the toast and the banner.
        if self.presence.desktop_focused() {
            return;
        }
        if let Err(error) = self.push(report) {
            self.log_once(&format!("push: could not deliver an agent alert: {error}"));
        }
    }

    fn push(&self, report: &Report) -> Result<(), String> {
        let tokens = self.push_tokens();
        if tokens.is_empty() {
            return Ok(());
        }
        let location = self.workspace.locate(&report.worktree_id, &report.tab_id);
        let title = alert_title(
            report.status,
            report.attention_kind,
            &self.agent_name(&report.agent),
        );
        let body = alert_body(&location);
        let data = json!({
            "worktreeId": report.worktree_id,
            "tabId": report.tab_id,
            "agent": report.agent,
        });
        let messages: Vec<PushMessage> = tokens
            .into_iter()
            .map(|token| PushMessage {
                to: token,
                title: title.clone(),
                body: body.clone(),
                data: data.clone(),
                sound: "default",
            })
            .collect();
        let outcome = expo::send(&self.http, &messages)?;
        for error in &outcome.errors {
            // A rejection every phone shares (an APNs key the project never got,
            // say) is otherwise invisible: the send "succeeded" and nothing was
            // delivered. Printed once per distinct reason, not per alert.
            self.log_once(&format!("push: expo rejected an agent alert: {error}"));
        }
        self.forget(&outcome.dead);
        Ok(())
    }

    /// Prints `line` unless the same line was already printed.
    fn log_once(&self, line: &str) {
        let Ok(mut logged) = self.logged_errors.lock() else {
            eprintln!("{line}");
            return;
        };
        if logged.contains(line) {
            return;
        }
        if logged.len() >= LOGGED_ERRORS_CAP {
            logged.clear();
        }
        logged.insert(line.to_string());
        eprintln!("{line}");
    }

    fn push_tokens(&self) -> Vec<String> {
        self.devices
            .lock()
            .map(|devices| devices.push_tokens())
            .unwrap_or_default()
    }

    fn forget(&self, tokens: &[String]) {
        if tokens.is_empty() {
            return;
        }
        let Ok(devices) = self.devices.lock() else {
            return;
        };
        for token in tokens {
            if let Err(error) = devices.forget_push_token(token) {
                eprintln!("push: could not drop a dead token: {error}");
            }
        }
    }

    /// Records that this status has been pushed, returning whether it is new.
    /// Mirrors the desktop's alert latch: the host replays its whole status
    /// snapshot on every reconnect, so without this a reconnect would re-push
    /// completions the user has already been told about.
    fn latch(&self, report: &Report) -> bool {
        let Ok(mut latch) = self.latch.lock() else {
            return false;
        };
        let key = report.latch_key();
        let Some(status) = report.status else {
            return false;
        };
        if latch.get(&key) == Some(&status) {
            return false;
        }
        latch.insert(key, status);
        true
    }

    fn release(&self, report: &Report) {
        if let Ok(mut latch) = self.latch.lock() {
            latch.remove(&report.latch_key());
        }
    }

    /// Resolves an agent's display name from the host's plugin catalog, falling
    /// back to the reported id. Reports carry the final segment of a catalog id
    /// (`claude` for `pragma.claude`), so both forms are indexed.
    fn agent_name(&self, agent_id: &str) -> String {
        if let Some(name) = self.cached_agent_name(agent_id, false) {
            return name;
        }
        self.cached_agent_name(agent_id, true)
            .unwrap_or_else(|| agent_id.to_string())
    }

    fn cached_agent_name(&self, agent_id: &str, refresh: bool) -> Option<String> {
        let mut catalog = self.catalog.lock().ok()?;
        let stale = catalog
            .fetched_at
            .is_none_or(|fetched| fetched.elapsed() > CATALOG_TTL);
        if refresh && stale {
            catalog.names = self.fetch_agent_names();
            catalog.fetched_at = Some(Instant::now());
        }
        catalog.names.get(agent_id).cloned()
    }

    fn fetch_agent_names(&self) -> HashMap<String, String> {
        let Ok(catalog) = self.client.agent_catalog() else {
            return HashMap::new();
        };
        let Some(agents) = catalog.get("agents").and_then(Value::as_array) else {
            return HashMap::new();
        };
        let mut names = HashMap::new();
        for agent in agents {
            let (Some(id), Some(name)) = (
                agent.get("id").and_then(Value::as_str),
                agent.get("name").and_then(Value::as_str),
            ) else {
                continue;
            };
            names.insert(id.to_string(), name.to_string());
            if let Some((_, runtime_id)) = id.rsplit_once('.') {
                names
                    .entry(runtime_id.to_string())
                    .or_insert_with(|| name.to_string());
            }
        }
        names
    }
}

/// Why a push stream stopped.
#[derive(Debug)]
enum StreamEnd {
    /// The subscription could not be opened (the host is down or refused it).
    Connect(GatewayError),
    /// An established stream broke.
    Read(pragma_protocol::ProtocolError),
}

impl std::fmt::Display for StreamEnd {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect(error) => write!(formatter, "{error}"),
            Self::Read(error) => write!(formatter, "stream ended: {error}"),
        }
    }
}

/// Runs `connect` (which blocks for one stream's lifetime and calls its
/// argument once the subscription is open) forever, backing off between
/// attempts and logging only changes: the first failure of a streak, a
/// different failure, and the reconnect. An outage of the server itself is
/// already logged once by [`GatewayClient`], so it is not repeated here.
fn reconnect_forever(
    name: &'static str,
    mut connect: impl FnMut(&mut dyn FnMut()) -> Result<(), StreamEnd>,
) {
    let mut backoff = Backoff::new(RECONNECT_INITIAL, RECONNECT_MAX, RECONNECT_STABLE_AFTER);
    let mut log = TransitionLog::new(name);
    loop {
        let started = Instant::now();
        let outcome = connect(&mut || {
            if let Some(line) = log.recovered() {
                eprintln!("{line}");
            }
        });
        let delay = backoff.next_delay(started);
        let line = match outcome {
            Err(StreamEnd::Read(error)) => log.failed(&format!("disconnected: {error}")),
            // `GatewayClient` logs the outage itself; just remember it so the
            // reconnect is announced.
            Err(StreamEnd::Connect(error)) if error.is_server_outage() => {
                let _ = log.failed("waiting for pragma-server");
                None
            }
            Err(StreamEnd::Connect(error)) => log.failed(&format!("could not subscribe: {error}")),
            Ok(()) => None,
        };
        if let Some(line) = line {
            eprintln!("{line}; retrying in {delay:?}");
        }
        thread::sleep(delay);
    }
}

/// What `POST /v1/push/test` observed, so a user can tell "no phones are
/// registered" apart from "the push service refused every message".
#[derive(Debug, Default)]
pub struct TestReport {
    /// How many phones the notification was addressed to.
    pub sent: usize,
    /// One line per message Expo refused.
    pub errors: Vec<String>,
}

/// The parts of an agent event push cares about.
struct Report {
    worktree_id: String,
    tab_id: String,
    agent: String,
    status: Option<AgentStatus>,
    attention_kind: Option<AgentAttentionKind>,
    request_id: Option<String>,
}

impl Report {
    /// Identity of one alertable occurrence. A command approval is keyed by its
    /// request id too, so a second command is a second alert.
    fn latch_key(&self) -> String {
        let request_id = match self.attention_kind {
            Some(AgentAttentionKind::Command) => self.request_id.as_deref().unwrap_or_default(),
            _ => "",
        };
        format!(
            "{}\u{0}{}\u{0}{}\u{0}{request_id}",
            self.worktree_id, self.tab_id, self.agent
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Report;
    use pragma_protocol::{AgentAttentionKind, AgentStatus};

    fn report(attention_kind: Option<AgentAttentionKind>, request_id: Option<&str>) -> Report {
        Report {
            worktree_id: "worktree-1".to_string(),
            tab_id: "tab-1".to_string(),
            agent: "claude".to_string(),
            status: Some(AgentStatus::Attention),
            attention_kind,
            request_id: request_id.map(str::to_string),
        }
    }

    #[test]
    fn command_approvals_key_on_their_request() {
        assert_ne!(
            report(Some(AgentAttentionKind::Command), Some("req-1")).latch_key(),
            report(Some(AgentAttentionKind::Command), Some("req-2")).latch_key()
        );
    }

    #[test]
    fn other_reports_ignore_the_request_id() {
        assert_eq!(
            report(Some(AgentAttentionKind::Question), Some("req-1")).latch_key(),
            report(Some(AgentAttentionKind::Question), Some("req-2")).latch_key()
        );
    }
}

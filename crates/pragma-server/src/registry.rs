use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::ai::{AiError, AiHost, CommitAndDraftRequest};
use crate::github::GithubHost;
use pragma_constants::{
    AgentSessionLaunchPayload, NewWorktreeSpec, OpenPort, ProtocolEventKind, SessionInfo,
    ShellProfile, Tab, TabKind, ViewportLease, Worktree, CONSTANTS,
};
use pragma_core::git::GitRequest;
use pragma_core::scripts::{ScriptListResult, ScriptListing, ScriptRun};
use pragma_core::tabs::TabAgentMetadata;
use pragma_core::watcher::WorktreeWatcher;
use pragma_platform::ipc::LocalStream;
use pragma_protocol::{
    AgentAnswer, AgentDecision, AgentInput, AgentInterrupt, AgentMessage, AgentReportPayload,
    AgentStatus, ControlResult, EventFrame, WorkspaceSnapshot,
};
use serde_json::{json, Value};
use thiserror::Error;
use uuid::Uuid;

use crate::agent_options::{self, AgentLaunchOptions};
use crate::automations::{AutomationError, AutomationsRegistry};
use crate::invocations::{invocations_path, InvocationStore};
use crate::plugins_host::{PluginsError, PluginsRegistry};
use crate::ports::{self, SessionOwner};
use crate::session::{Session, SessionError};
use crate::tunnel::{TunnelError, TunnelRegistry};
use crate::watchers::{DesiredWatcher, WatcherSupervisor};
use crate::worktree_scripts;

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("session already exists: {0}")]
    AlreadyExists(String),
    #[error("session not found: {0}")]
    NotFound(String),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("filesystem watcher failed: {0}")]
    Watcher(String),
    #[error("port inspection failed: {0}")]
    Ports(String),
    #[error("project scripts: {0}")]
    Scripts(String),
    #[error("lock poisoned")]
    LockPoisoned,
}

/// The controller (the GUI app) reply forwarding is done on the controller's
/// own connection thread (it reads `ControlResult` frames and calls
/// `route_control_result`); this type is just the writer the server forwards
/// `Control` envelopes to.
pub type ControllerWriter = Arc<Mutex<LocalStream>>;

/// File beside `daemon.sock` holding the last published workspace snapshot.
/// Persisted so controller-free (headless) agent launches keep working after
/// the server restarts while the desktop app stays closed.
const WORKSPACE_SNAPSHOT_FILE: &str = "workspace.json";

/// Terminal tabs this host created itself, and the ones it has closed. Kept
/// beside the socket so a phone-opened terminal survives a server restart, and
/// a phone-closed one is not resurrected by a stale desktop publish.
const MANAGED_TABS_FILE: &str = "managed-tabs.json";
/// How many closed-tab ids to remember. A tombstone only has to outlive the
/// stale snapshot that would resurrect its tab, which is one desktop publish.
const TOMBSTONE_LIMIT: usize = 512;

const AGENT_DECISION_REPLAY_WINDOW: Duration = Duration::from_secs(5);
const AGENT_DECISION_REPLAY_LIMIT: usize = 64;
/// Newest chat messages retained per agent session for subscriber replay, so a
/// client attaching mid-session (a paired phone opening a chat) sees the
/// conversation so far instead of an empty transcript.
const AGENT_MESSAGE_REPLAY_LIMIT: usize = 200;
/// File deltas are advisory invalidations. Bound each subscriber so a build
/// cannot enqueue millions of path events behind a slow client.
const FILE_EVENT_CHANNEL_CAPACITY: usize = 64;
/// Grid a server-owned agent session starts on. No client has attached yet, so
/// this is what the TUI first lays itself out for; an attaching desktop resizes
/// it to the real viewport.
pub(crate) const AGENT_SESSION_COLS: u16 = 120;
pub(crate) const AGENT_SESSION_ROWS: u16 = 40;
pub struct Registry {
    sessions: Arc<Mutex<HashMap<String, Arc<Session>>>>,
    socket_path: PathBuf,
    /// Directory beside the socket where server-owned state (the persisted
    /// workspace snapshot) lives.
    server_dir: PathBuf,
    agent_statuses: Arc<Mutex<HashMap<AgentKey, AgentReportPayload>>>,
    recent_agent_decisions: Mutex<Vec<RecentAgentDecision>>,
    recent_agent_answers: Mutex<Vec<RecentAgentAnswer>>,
    /// Chat-message history per live agent session (bounded, newest kept),
    /// replayed to new agent subscribers. Dropped with the session's tab.
    recent_agent_messages: Arc<Mutex<HashMap<AgentKey, Vec<AgentMessage>>>>,
    agent_subscribers: Mutex<Vec<Sender<EventFrame>>>,
    /// Subscribers to durable agent-status snapshots for generic protocol clients.
    agent_status_subscribers: Mutex<Vec<Sender<EventFrame>>>,
    // `Arc`-wrapped (rather than a bare `Mutex`) so a watcher's own callback
    // can hold a handle back to this map and remove its own entry once its
    // last subscriber disconnects — see `start_file_watcher`.
    file_watchers: Arc<Mutex<HashMap<String, WorktreeFileWatch>>>,
    /// Connected desktop controllers; the newest (at the end) is active.
    /// Older connections stay available if a newer app instance disconnects.
    controllers: Mutex<Vec<ControllerWriter>>,
    /// In-flight brokered control requests keyed by `request_id`, each waiting
    /// for the controller's `ControlResult` reply.
    pending: Mutex<HashMap<String, Sender<ControlResult>>>,
    /// Latest workspace mirror the desktop app published (projects/worktrees/tabs).
    /// Cached so a remote subscriber (e.g. a paired phone) attaching just after a
    /// publish still gets the current state as its snapshot.
    workspace: Mutex<Option<WorkspaceSnapshot>>,
    /// Subscribers to the workspace snapshot-then-delta stream. A publish replaces
    /// the snapshot and fans a full-snapshot `Delta` to all live subscribers; v1
    /// keeps deltas trivial (every delta is a full replacement).
    workspace_subscribers: Mutex<Vec<Sender<EventFrame>>>,
    /// Terminal tabs the host created, and the ids of tabs clients have closed.
    managed_tabs: Mutex<ManagedTabs>,
    /// The host's GitHub credential and the operations that use it.
    github: GithubHost,
    /// AI jobs, and the sidecar that runs them.
    ai: Arc<AiHost>,
    /// One lock per project, so an AI commit started from a phone and one
    /// started from the desktop cannot stage against each other's index.
    git_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Live script runs by run id. Not persisted: a run is its terminals, and
    /// those do not survive a server restart either.
    script_runs: Mutex<HashMap<String, ScriptRun>>,
    /// Home directory whose `.pragma/config.json` holds this host's global
    /// lifecycle scripts. `None` in tests, which must never run the
    /// developer's own global setup.
    scripts_home: Option<PathBuf>,
    automations: Arc<AutomationsRegistry>,
    plugins: Arc<PluginsRegistry>,
    tunnel: Arc<TunnelRegistry>,
    /// Owns one `pragma-watch` sidecar per live agent session — the process
    /// that types a phone's interjections, answers, and verdicts into the
    /// agent's TUI. See `crate::watchers`.
    watchers: WatcherSupervisor,
    /// Durable fanout record: the parent/attempt relation, the captured base
    /// commit, and the finalize stage. Host-owned so a fanout survives the
    /// desktop being closed or the server restarting.
    fanouts: Arc<crate::fanouts::FanoutStore>,
    /// The computer-use engine: sessions, leases, policy, and the helper.
    computer: Arc<crate::computer::ComputerService>,
    /// Host-owned account providers: logins, bindings, hidden sign-in
    /// terminals, and the env every launch path resolves through.
    pub(crate) accounts: crate::accounts::AccountsHost,
    /// Durable prepared/in-flight agent invocations, so a crash or a
    /// native-update quit can resume the harness conversation. See
    /// [`crate::agent_resume`].
    pub(crate) invocations: InvocationStore,
    /// Serializes restores per tab: one owner runs a restore and every other
    /// caller waits for its outcome instead of racing a second spawn.
    pub(crate) restore: Arc<crate::agent_resume::RestoreCoordinator>,
    /// The plugin `launch.resume` callback a restore runs through. Tests may
    /// substitute a deterministic one; production uses the plugins sidecar.
    pub(crate) resume_callback: Mutex<Arc<dyn crate::agent_resume::ResumeCallback>>,
    /// One lock per tab, serializing a restore's final revalidate-and-spawn
    /// against a close, kill, or new launch for the same tab.
    pub(crate) tab_gates: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The `pragma-cli` a wrapped invocation runs. Resolved once from the CLI
    /// this server exports into its sessions; tests substitute a fake.
    pub(crate) agent_run_binary: String,
}

type AgentKey = (String, String, String);

/// An agent's catalog launch resolved for one selection.
struct ResolvedAgentLaunch {
    /// The catalog `launch` config (startup input, prefill timing).
    spec: Value,
    /// The agent's literal argv, before model/reasoning/mode args are applied.
    /// A durable invocation records exactly this, so a resume callback can
    /// rebuild it from the harness session alone.
    parts: Vec<String>,
    /// Raw model snippet that bypasses catalog model/reasoning args, if any.
    model_cmd: Option<String>,
    agent_name: String,
    /// The full catalog entry, for slash-command lookup.
    agent: Value,
    /// Whether the plugin declared a `launch.resume` callback, so this launch
    /// can be wrapped and recorded for crash/update resume.
    supports_resume: bool,
}

/// One server-owned agent launch. Shared by the controller-free
/// `agentSessionLaunch` and by every fanout attempt so both build the command,
/// tag the tab, and start the watcher identically.
#[derive(Debug, Clone)]
pub struct AgentLaunch {
    pub project_id: String,
    pub worktree_id: String,
    /// Trusted absolute checkout path the session opens in.
    pub cwd: String,
    /// Fully qualified plugin catalog id.
    pub agent_id: String,
    pub model_id: Option<String>,
    pub reasoning_id: Option<String>,
    /// Raw model snippet that bypasses catalog model/reasoning args.
    pub model_cmd: Option<String>,
    /// Mode, permission mode, and slash command; defaults select the agent's own.
    pub options: AgentLaunchOptions,
    pub prompt: Option<String>,
    /// Set when this session is one attempt of a fanout.
    pub fanout: Option<FanoutMembership>,
}

/// The fanout identity a session carries: recorded on the mirrored tab and
/// exported into the session's environment so an agent (or `pragma-cli`
/// running inside it) can address its own fanout without being told.
#[derive(Debug, Clone)]
pub struct FanoutMembership {
    pub fanout_id: String,
    pub member_id: String,
}

fn optional_str(value: &Value) -> Option<&str> {
    if value.is_null() {
        None
    } else {
        value.as_str()
    }
}

/// Reads the persisted workspace snapshot from `server_dir`, or `None` when no
/// snapshot has ever been published (or the file is unreadable/corrupt — a
/// stale mirror is strictly worse than an empty one the desktop republishes).
fn load_workspace_snapshot(server_dir: &Path) -> Option<WorkspaceSnapshot> {
    let contents = std::fs::read_to_string(server_dir.join(WORKSPACE_SNAPSHOT_FILE)).ok()?;
    serde_json::from_str(&contents).ok()
}

/// Persists the workspace snapshot beside the socket. Best-effort: a failed
/// write only costs headless launches after a future server restart.
fn persist_workspace_snapshot(server_dir: &Path, snapshot: &WorkspaceSnapshot) {
    let Ok(contents) = serde_json::to_string(snapshot) else {
        return;
    };
    if let Err(error) = std::fs::write(server_dir.join(WORKSPACE_SNAPSHOT_FILE), contents) {
        eprintln!("failed to persist workspace snapshot: {error}");
    }
}

/// Runs one `pragma-core` git operation locally (the same operations the
/// desktop routes through host RPC), mapping failures to launch errors.
fn run_core_git(request: &GitRequest) -> Result<(), String> {
    let payload = serde_json::to_value(request).map_err(|error| error.to_string())?;
    pragma_core::git::handle(payload)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// UTC timestamp in the `YYYY-MM-DD HH:MM:SS` format the desktop's `SQLite`
/// rows use, so headless-created snapshot rows sort alongside DB-created ones.
fn now_timestamp() -> String {
    chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Renders an agent's launch command for the shell the session actually runs.
///
/// The command is *typed into* a live interactive shell, so it must be quoted
/// the way *that* shell parses it — POSIX quoting typed into PowerShell mangles
/// every Windows path with a space in it, and PowerShell quoting typed into a
/// POSIX shell leaves a literal `'` in an argument. `program` is always the
/// session's own [`Session::shell_program`], never a re-resolution: the spawn
/// may have picked a project `terminal.shell` override, a WSL backend, or the
/// platform default, and only the program that is actually running can parse
/// what is typed into it.
pub(crate) fn agent_command_line(parts: &[String], program: &str) -> String {
    pragma_platform::shell::interactive_command_line(program, parts)
}

/// Alternate-screen enter sequences a TUI emits once it takes the terminal.
const ALT_SCREEN_SEQUENCES: [&[u8]; 3] = [b"\x1b[?1049h", b"\x1b[?1047h", b"\x1b[?47h"];
const ALT_SCREEN_POLL: Duration = Duration::from_millis(200);

/// Waits (bounded by [`ALT_SCREEN_EXTRA_WAIT`]) for the session's TUI to enter
/// the alternate screen. Returns immediately when the screen is already taken;
/// falls through after the cap so a TUI that never announces the alternate
/// screen still receives its prefill.
fn wait_for_alt_screen(session: &Session) {
    let entered = || {
        ALT_SCREEN_SEQUENCES
            .iter()
            .any(|sequence| session.output_contains(sequence))
    };
    if entered() {
        return;
    }
    let deadline = Instant::now()
        + Duration::from_millis(pragma_constants::CONSTANTS.agents.alt_screen_extra_wait_ms);
    while Instant::now() < deadline {
        thread::sleep(ALT_SCREEN_POLL);
        if entered() {
            thread::sleep(Duration::from_millis(
                pragma_constants::CONSTANTS.agents.alt_screen_settle_ms,
            ));
            return;
        }
    }
}

fn schedule_agent_launch(
    session: &Session,
    launch: &Value,
    parts: &[String],
    model_cmd: Option<&str>,
    prompt: Option<&str>,
) {
    let command = match model_cmd.map(str::trim).filter(|cmd| !cmd.is_empty()) {
        Some(model_cmd) => format!(
            "{} {model_cmd}",
            agent_command_line(parts, session.shell_program())
        ),
        None => agent_command_line(parts, session.shell_program()),
    };
    thread::sleep(Duration::from_millis(
        pragma_constants::CONSTANTS.agents.start_delay_ms,
    ));
    let _ = session.write(&format!("{command}\r"));
    let mut elapsed_ms = 0;
    for input in launch["startupInput"].as_array().into_iter().flatten() {
        let delay_ms = input["delayMs"].as_u64().unwrap_or(0);
        thread::sleep(Duration::from_millis(delay_ms.saturating_sub(elapsed_ms)));
        elapsed_ms = elapsed_ms.max(delay_ms);
        if let Some(data) = input["data"].as_str() {
            let _ = session.write(data);
        }
    }
    let Some(prompt) = prompt.filter(|prompt| !prompt.trim().is_empty()) else {
        return;
    };
    let prefill_delay_ms = launch["prefillDelayMs"].as_u64().unwrap_or(2_500);
    thread::sleep(Duration::from_millis(
        prefill_delay_ms.saturating_sub(elapsed_ms),
    ));
    // Plain-mode CLIs have no alternate-screen signal and keep the fixed-delay
    // behavior; TUI (bracketed) prefills wait for the screen takeover.
    if launch["prefillMode"] != "plain" {
        wait_for_alt_screen(session);
    }
    let body = if launch["prefillMode"] == "plain" {
        prompt.to_string()
    } else {
        format!("\u{1b}[200~{prompt}\u{1b}[201~")
    };
    let _ = session.write(&body);
    thread::sleep(Duration::from_millis(
        launch["prefillSubmitDelayMs"].as_u64().unwrap_or(200),
    ));
    let _ = session.write(launch["prefillSubmit"].as_str().unwrap_or("\r"));
}

struct RecentAgentDecision {
    decision: AgentDecision,
    recorded_at: Instant,
}

struct RecentAgentAnswer {
    answer: AgentAnswer,
    recorded_at: Instant,
}

/// One live filesystem watcher for a worktree plus the set of subscribers it
/// fans changes out to. Both the watcher and the subscriber list are shared
/// (`Arc`) so the watcher's background callback can broadcast without holding
/// the registry lock.
struct WorktreeFileWatch {
    subscribers: Arc<Mutex<Vec<SyncSender<EventFrame>>>>,
    /// The trusted absolute path the watcher is rooted at, so a worktree
    /// deletion (`kill_for_cwd`) can find and tear down the matching watcher.
    root: String,
    // Kept alive for the worktree's watch lifetime; dropping it stops watching.
    _watcher: WorktreeWatcher,
}

/// Host-created terminal tabs plus the ids of tabs a client has closed.
///
/// The desktop's `SQLite` rows remain the source of truth for tabs *it* made;
/// this is the other half, the tabs the host owns. Both halves have to be
/// authoritative for the sessions they created, or a desktop publish that
/// happened not to know about a phone-opened tab would erase it — and a
/// publish written before a phone closed one would bring it back.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedTabs {
    #[serde(default)]
    tabs: Vec<Tab>,
    /// Closed tab ids, newest last.
    #[serde(default)]
    tombstones: Vec<String>,
    /// Client request id to the tab it created, so a retried open — a double
    /// tap, or a retry after a lost response — returns the same tab instead of
    /// opening a second shell.
    #[serde(default)]
    requests: HashMap<String, String>,
}

/// Reads the managed-tab store, or an empty one when absent or unreadable.
fn load_managed_tabs(server_dir: &Path) -> ManagedTabs {
    std::fs::read_to_string(server_dir.join(MANAGED_TABS_FILE))
        .ok()
        .and_then(|contents| serde_json::from_str(&contents).ok())
        .unwrap_or_default()
}

/// Persists the managed-tab store. Best-effort: a failed write costs a
/// phone-opened terminal its durability across a server restart.
fn persist_managed_tabs(server_dir: &Path, managed: &ManagedTabs) {
    let Ok(contents) = serde_json::to_string(managed) else {
        return;
    };
    if let Err(error) = std::fs::write(server_dir.join(MANAGED_TABS_FILE), contents) {
        eprintln!("failed to persist managed tabs: {error}");
    }
}

fn prune_agent_decisions(decisions: &mut Vec<RecentAgentDecision>) {
    decisions.retain(|entry| entry.recorded_at.elapsed() <= AGENT_DECISION_REPLAY_WINDOW);
}

fn prune_agent_answers(answers: &mut Vec<RecentAgentAnswer>) {
    answers.retain(|entry| entry.recorded_at.elapsed() <= AGENT_DECISION_REPLAY_WINDOW);
}

impl Registry {
    /// `pragma-cli agent run --run-id <id> -- <argv…>`: the one wrapper every
    /// tracked invocation runs under. The binary is the CLI this server
    /// exports into its sessions, so the command never depends on what a
    /// shell's `PATH` happens to resolve.
    pub(crate) fn wrap_agent_run(&self, run_id: &str, argv: &[String]) -> Vec<String> {
        let mut wrapped = vec![
            self.agent_run_binary.clone(),
            "agent".to_string(),
            "run".to_string(),
            "--run-id".to_string(),
            run_id.to_string(),
            "--".to_string(),
        ];
        wrapped.extend(argv.iter().cloned());
        wrapped
    }

    pub fn new(socket_path: PathBuf, server_dir: PathBuf, _workspace_root: PathBuf) -> Self {
        let plugins = PluginsRegistry::new(server_dir.clone());
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            socket_path,
            agent_statuses: Arc::new(Mutex::new(HashMap::new())),
            recent_agent_decisions: Mutex::new(Vec::new()),
            recent_agent_answers: Mutex::new(Vec::new()),
            recent_agent_messages: Arc::new(Mutex::new(HashMap::new())),
            agent_subscribers: Mutex::new(Vec::new()),
            agent_status_subscribers: Mutex::new(Vec::new()),
            file_watchers: Arc::new(Mutex::new(HashMap::new())),
            controllers: Mutex::new(Vec::new()),
            pending: Mutex::new(HashMap::new()),
            workspace: Mutex::new(load_workspace_snapshot(&server_dir)),
            managed_tabs: Mutex::new(load_managed_tabs(&server_dir)),
            github: GithubHost::new(&server_dir),
            ai: Arc::new(AiHost::new(&server_dir)),
            git_locks: Mutex::new(HashMap::new()),
            script_runs: Mutex::new(HashMap::new()),
            scripts_home: if cfg!(test) {
                None
            } else {
                pragma_platform::path::home_dir()
            },
            workspace_subscribers: Mutex::new(Vec::new()),
            automations: AutomationsRegistry::new(server_dir.clone()),
            plugins: Arc::clone(&plugins),
            tunnel: TunnelRegistry::new(server_dir.clone()),
            watchers: WatcherSupervisor::new(server_dir.clone()),
            fanouts: {
                let store = Arc::new(crate::fanouts::FanoutStore::load(&server_dir));
                // Anything that was live when this host last stopped is
                // interrupted, never silently re-prompted.
                store.reconcile_after_restart();
                store
            },
            accounts: crate::accounts::AccountsHost::new(),
            computer: {
                let computer = crate::computer::ComputerService::new(&server_dir);
                computer.start_sweeper();
                computer
            },
            resume_callback: Mutex::new(
                Arc::clone(&plugins) as Arc<dyn crate::agent_resume::ResumeCallback>
            ),
            invocations: {
                let store = match InvocationStore::open(&invocations_path(&server_dir)) {
                    Ok(store) => store,
                    Err(error) => {
                        eprintln!("agent invocations: durable store unavailable: {error}");
                        InvocationStore::unavailable(error.to_string())
                    }
                };
                // Completion journal entries come first: a wrapper that could
                // not reach the server after its child exited recorded the
                // intentional exit beside the socket, and it must not be
                // mistaken for a crash by the reconciliation below.
                if let Err(error) =
                    store.replay_completions(&crate::invocations::completions_dir(&server_dir))
                {
                    eprintln!("agent invocations: completion replay failed: {error}");
                }
                // Anything the previous process left active was interrupted by
                // definition; a record that never started is not restored.
                if let Err(error) = store.reconcile_after_restart() {
                    eprintln!("agent invocations: startup reconciliation failed: {error}");
                }
                store
            },
            restore: Arc::new(crate::agent_resume::RestoreCoordinator::new()),
            tab_gates: Mutex::new(HashMap::new()),
            agent_run_binary: crate::session::pragma_cli_path().map_or_else(
                || "pragma-cli".to_string(),
                |path| path.to_string_lossy().into_owned(),
            ),
            server_dir,
        }
    }

    /// Routes an `accounts` RPC to the host account providers.
    pub fn handle_accounts_rpc(
        &self,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.accounts.handle(self, payload)
    }

    /// Keeps every shared sign-in on its newest token (see
    /// `AccountsHost::sync_all_token_groups`).
    pub fn sync_account_tokens(&self) {
        self.accounts.sync_all_token_groups(self);
    }

    /// The plugin catalog host, for account callbacks that run in its sidecar.
    pub fn plugins(&self) -> &Arc<PluginsRegistry> {
        &self.plugins
    }

    pub fn handle_tunnel_rpc(
        &self,
        payload: &serde_json::Value,
    ) -> Result<serde_json::Value, TunnelError> {
        self.tunnel.handle_rpc(payload)
    }

    /// Routes a `plugins` RPC (catalog, registerRoots, readAsset, reload) to the
    /// plugin catalog host.
    pub fn handle_plugins_rpc(
        &self,
        payload: &serde_json::Value,
    ) -> Result<serde_json::Value, PluginsError> {
        self.plugins.handle_rpc(payload)
    }

    /// Serves the `github` RPC domain. The token stays on the host; the answers
    /// carry pull requests and logins, never credentials.
    pub fn handle_github_rpc(
        &self,
        payload: &serde_json::Value,
    ) -> Result<serde_json::Value, crate::github::GithubError> {
        self.github.handle_rpc(payload)
    }

    /// Serves the `ai` RPC domain: model availability, and the commit-and-draft
    /// job a client starts and then polls.
    pub fn handle_ai_rpc(&self, payload: &serde_json::Value) -> Result<serde_json::Value, AiError> {
        let action = payload
            .get("action")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        match action {
            "status" => Ok(AiHost::status()),
            "commitAndDraftPullRequest" => self.start_commit_and_draft(payload),
            "generateCommitMessage" => {
                let (worktree, _) = self.ai_worktree(payload)?;
                AiHost::commit_message(Path::new(&worktree.path))
            }
            "generatePullRequestDraft" => {
                let (worktree, parent) = self.ai_worktree(payload)?;
                AiHost::pull_request_draft(
                    Path::new(&worktree.path),
                    parent
                        .as_ref()
                        .map_or("main", |parent| parent.branch.as_str()),
                    parent
                        .as_ref()
                        .map(|parent| Path::new(parent.path.as_str())),
                )
            }
            "inlineEdit" => {
                let (worktree, _) = self.ai_worktree(payload)?;
                AiHost::inline_edit(Path::new(&worktree.path), payload)
            }
            "ask" => {
                let (worktree, _) = self.ai_worktree(payload)?;
                AiHost::ask(Path::new(&worktree.path), payload)
            }
            "getRun" => {
                let job_id = required_field(payload, "runId")?;
                let job = self.ai.job(&job_id)?;
                serde_json::to_value(job).map_err(|error| AiError::Operation(error.to_string()))
            }
            "cancelRun" => {
                let job_id = required_field(payload, "runId")?;
                self.ai.cancel(&job_id)?;
                Ok(serde_json::json!({ "ok": true }))
            }
            other => Err(AiError::InvalidRequest(format!(
                "unknown ai action: {other}"
            ))),
        }
    }

    /// The worktree an AI request names, and the worktree it branched from.
    fn ai_worktree(
        &self,
        payload: &serde_json::Value,
    ) -> Result<(Worktree, Option<Worktree>), AiError> {
        let worktree_id = required_field(payload, "worktreeId")?;
        self.worktree_with_parent(&worktree_id)
            .map_err(AiError::Operation)
    }

    /// Resolves what the job needs — the worktree, its parent branch, the
    /// project's lock — and hands it to the AI host.
    fn start_commit_and_draft(
        &self,
        payload: &serde_json::Value,
    ) -> Result<serde_json::Value, AiError> {
        let worktree_id = required_field(payload, "worktreeId")?;
        let request_id = required_field(payload, "requestId")?;
        let (worktree, parent) = self
            .worktree_with_parent(&worktree_id)
            .map_err(AiError::Operation)?;
        let project_lock = self.git_lock(&worktree.project_id)?;
        let job = self.ai.start_commit_and_draft(CommitAndDraftRequest {
            worktree_id,
            request_id,
            root: PathBuf::from(&worktree.path),
            parent_branch: parent
                .as_ref()
                .map_or_else(|| "main".to_string(), |parent| parent.branch.clone()),
            parent_path: parent.as_ref().map(|parent| PathBuf::from(&parent.path)),
            project_lock,
        })?;
        serde_json::to_value(job).map_err(|error| AiError::Operation(error.to_string()))
    }

    /// A worktree and the worktree it branched from, when it has one.
    fn worktree_with_parent(
        &self,
        worktree_id: &str,
    ) -> Result<(Worktree, Option<Worktree>), String> {
        let workspace = self
            .workspace
            .lock()
            .map_err(|_| "workspace lock poisoned".to_string())?;
        let snapshot = workspace
            .as_ref()
            .ok_or_else(|| "no workspace snapshot yet".to_string())?;
        let worktree = snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.id == worktree_id)
            .cloned()
            .ok_or_else(|| format!("worktree not found: {worktree_id}"))?;
        let parent = worktree.parent_id.as_ref().and_then(|parent_id| {
            snapshot
                .worktrees
                .iter()
                .find(|candidate| &candidate.id == parent_id)
                .cloned()
        });
        Ok((worktree, parent))
    }

    /// The lock guarding git operations in one project.
    pub fn git_lock(&self, project_id: &str) -> Result<Arc<Mutex<()>>, AiError> {
        let mut locks = self.git_locks.lock().map_err(|_| AiError::LockPoisoned)?;
        Ok(Arc::clone(
            locks
                .entry(project_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        ))
    }

    pub fn handle_automation_rpc(
        &self,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, AutomationError> {
        self.automations.handle_rpc(payload)
    }

    /// Lists listeners attributable to terminal sessions in requested worktrees.
    pub fn list_open_ports(&self, worktree_ids: &[String]) -> Result<Vec<OpenPort>, RegistryError> {
        let allowed = worktree_ids
            .iter()
            .map(String::as_str)
            .collect::<std::collections::HashSet<_>>();
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let owners = sessions
            .values()
            .filter(|session| allowed.contains(session.worktree_id()))
            .filter_map(|session| {
                Some(SessionOwner {
                    tab_id: session.id().to_string(),
                    worktree_id: session.worktree_id().to_string(),
                    root_pid: session.live_root_pid()?,
                })
            })
            .collect::<Vec<_>>();
        drop(sessions);
        ports::list_open_ports(&owners).map_err(RegistryError::Ports)
    }

    pub fn subscribe_automation_pending(
        &self,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), AutomationError> {
        self.automations.subscribe_pending()
    }

    pub fn subscribe_automations_changed(
        &self,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), AutomationError> {
        self.automations.subscribe_changed()
    }

    /// Stores the latest workspace mirror and fans a `Delta` carrying the full
    /// replacement snapshot to all live subscribers. v1 keeps deltas trivial
    /// (the delta is the whole snapshot); row-level deltas are a later
    /// optimization. Mirrors `broadcast_agent`: dead subscribers are pruned.
    pub fn publish_workspace(&self, mut snapshot: WorkspaceSnapshot) {
        // Host-owned tabs are re-asserted before the snapshot is adopted, not
        // after: what is stored and what is broadcast must be the same thing.
        self.apply_managed_tabs(&mut snapshot);
        let payload = if let Ok(mut guard) = self.workspace.lock() {
            if let Some(current) = guard.as_ref() {
                preserve_daemon_tab_metadata(current, &mut snapshot);
            }
            persist_workspace_snapshot(&self.server_dir, &snapshot);
            *guard = Some(snapshot);
            guard
                .as_ref()
                .and_then(|workspace| serde_json::to_value(workspace).ok())
                .unwrap_or(serde_json::Value::Null)
        } else {
            serde_json::Value::Null
        };
        self.broadcast_workspace(&EventFrame::Delta {
            subscription: ProtocolEventKind::Workspace,
            payload,
        });
        // A publish is how a desktop-started agent tab first becomes visible
        // here, and how a tab that dropped its agent stops being one.
        self.reconcile_watchers();
    }

    /// Applies a server-originated mutation (a headless launch creating a
    /// worktree/tab) to the mirrored snapshot, persists it, and fans the full
    /// replacement out to workspace subscribers — so a paired phone sees the
    /// new rows immediately even though the desktop app is closed. The desktop
    /// remains the source of truth: its next publish replaces this snapshot
    /// (it adopts headless worktrees from disk before publishing).
    fn mutate_workspace<T>(
        &self,
        mutate: impl FnOnce(&mut WorkspaceSnapshot) -> Result<T, String>,
    ) -> Result<T, String> {
        let (result, payload) = {
            let mut guard = self
                .workspace
                .lock()
                .map_err(|_| "workspace lock poisoned".to_string())?;
            let snapshot = guard
                .as_mut()
                .ok_or_else(|| "desktop has not published a workspace snapshot".to_string())?;
            let result = mutate(snapshot)?;
            persist_workspace_snapshot(&self.server_dir, snapshot);
            (
                result,
                serde_json::to_value(&*snapshot).unwrap_or(serde_json::Value::Null),
            )
        };
        self.broadcast_workspace(&EventFrame::Delta {
            subscription: ProtocolEventKind::Workspace,
            payload,
        });
        Ok(result)
    }

    /// Opens a terminal tab and its PTY, owned by this host.
    ///
    /// Idempotent per `request_id`: a double tap on a phone, or a retry after a
    /// lost response, returns the tab already created rather than opening a
    /// second shell. The shell is left to the server to resolve, so a
    /// phone-opened terminal follows the project's configured default.
    pub fn open_terminal_tab(
        &self,
        worktree_id: &str,
        request_id: &str,
        title: Option<&str>,
    ) -> Result<Tab, RegistryError> {
        if let Some(existing) = self.tab_for_request(request_id)? {
            return Ok(existing);
        }
        let (project_id, cwd) = self.worktree_location(worktree_id)?;
        let tab_id = uuid::Uuid::new_v4().to_string();
        self.spawn(
            tab_id.clone(),
            worktree_id.to_string(),
            cwd,
            AGENT_SESSION_COLS,
            AGENT_SESSION_ROWS,
            None,
        )?;
        let tab = Tab {
            id: tab_id.clone(),
            project_id,
            worktree_id: worktree_id.to_string(),
            kind: TabKind::Terminal,
            title: title.map(str::to_string),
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
            user_renamed: title.is_some(),
            shell: None,
            order_index: 0,
            created_at: now_timestamp(),
        };
        {
            let mut managed = self
                .managed_tabs
                .lock()
                .map_err(|_| RegistryError::LockPoisoned)?;
            managed.tabs.push(tab.clone());
            managed.requests.insert(request_id.to_string(), tab_id);
            managed.tombstones.retain(|id| id != &tab.id);
            persist_managed_tabs(&self.server_dir, &managed);
        }
        let mirrored = tab.clone();
        if let Err(error) = self.mutate_workspace(|snapshot| {
            snapshot.tabs.push(Tab {
                order_index: next_order_index(snapshot, &mirrored.worktree_id),
                ..mirrored
            });
            Ok(())
        }) {
            // The snapshot only exists once a desktop has published one; the
            // tab and its PTY are real either way, and `managed_tabs` is what
            // makes them visible to the next publish.
            eprintln!("open terminal: failed to mirror tab: {error}");
        }
        Ok(tab)
    }

    /// Closes a tab: ends its PTY and stops it being a tab anywhere.
    ///
    /// This is a cross-device effect by design — the desktop loses the tab too
    /// — so the tombstone matters as much as the removal: a desktop snapshot
    /// composed before the close must not bring the tab back.
    pub fn close_tab(&self, tab_id: &str) -> Result<(), RegistryError> {
        // Suppression comes first: the tombstone and the ended record must be
        // visible to a restore that is between its resume callback and its
        // spawn, and the tab gate makes that check and the spawn atomic.
        {
            let mut managed = self
                .managed_tabs
                .lock()
                .map_err(|_| RegistryError::LockPoisoned)?;
            managed.tabs.retain(|tab| tab.id != tab_id);
            managed.requests.retain(|_, id| id != tab_id);
            managed.tombstones.retain(|id| id != tab_id);
            managed.tombstones.push(tab_id.to_string());
            let overflow = managed.tombstones.len().saturating_sub(TOMBSTONE_LIMIT);
            managed.tombstones.drain(..overflow);
            persist_managed_tabs(&self.server_dir, &managed);
        }
        // The session may already have been gone (an interrupted record has no
        // PTY to kill), but closing the tab is still an explicit end: nothing
        // may restore it.
        self.end_invocations_for_tab(tab_id);
        // A tab whose shell already exited is still closable: the row is what
        // the user is removing.
        match self.kill(tab_id) {
            Ok(()) | Err(RegistryError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
        let _ = self.mutate_workspace(|snapshot| {
            snapshot.tabs.retain(|tab| tab.id != tab_id);
            Ok(())
        });
        // A closed tab's agent cannot call `computer end`; release its apps.
        self.computer.end_tab(tab_id);
        Ok(())
    }

    /// The host-owned tabs for the given worktrees, for a desktop adopting them.
    pub fn managed_tabs_for(&self, worktree_ids: &[String]) -> Result<Vec<Tab>, RegistryError> {
        Ok(self
            .managed_tabs
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .tabs
            .iter()
            .filter(|tab| worktree_ids.iter().any(|id| id == &tab.worktree_id))
            .cloned()
            .collect())
    }

    /// Ids of tabs closed through this host, for a desktop pruning its own rows.
    pub fn closed_tab_ids(&self) -> Result<Vec<String>, RegistryError> {
        Ok(self
            .managed_tabs
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .tombstones
            .clone())
    }

    fn tab_for_request(&self, request_id: &str) -> Result<Option<Tab>, RegistryError> {
        let managed = self
            .managed_tabs
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let Some(tab_id) = managed.requests.get(request_id) else {
            return Ok(None);
        };
        Ok(managed.tabs.iter().find(|tab| &tab.id == tab_id).cloned())
    }

    /// The project and absolute path a worktree row names.
    pub(crate) fn worktree_location(
        &self,
        worktree_id: &str,
    ) -> Result<(String, String), RegistryError> {
        let workspace = self
            .workspace
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        workspace
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .worktrees
                    .iter()
                    .find(|worktree| worktree.id == worktree_id)
            })
            .map(|worktree| (worktree.project_id.clone(), worktree.path.clone()))
            .ok_or_else(|| RegistryError::NotFound(worktree_id.to_string()))
    }

    /// The home directory this host's global lifecycle scripts are read from.
    pub(crate) fn scripts_home(&self) -> Option<&Path> {
        self.scripts_home.as_deref()
    }

    /// Points global-script lookups at `home`, for tests that exercise them.
    #[cfg(test)]
    pub(crate) fn with_scripts_home(mut self, home: &Path) -> Self {
        self.scripts_home = Some(home.to_path_buf());
        self
    }

    /// Lists a project's named run scripts, and which are running here.
    ///
    /// The config is read from the *project root*, never from the worktree the
    /// script will run in: a child worktree is a checkout that may predate the
    /// script being added, and running a stale copy of one is worse than
    /// running none.
    pub fn list_scripts(&self, worktree_id: &str) -> Result<ScriptListResult, RegistryError> {
        let (project_id, cwd) = self.worktree_location(worktree_id)?;
        let root = self.project_root(&project_id).unwrap_or(cwd);
        let config = match worktree_scripts::effective_scripts(self.scripts_home(), &root) {
            Ok(config) => config,
            Err(error) => {
                // A malformed config is shown as the error it is. An empty list
                // would claim the project has no scripts, which is a different
                // thing and hides the typo that caused this.
                return Ok(ScriptListResult {
                    scripts: Vec::new(),
                    error: Some(error),
                });
            }
        };
        let runs = self
            .script_runs
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let scripts = config
            .run_scripts
            .iter()
            .map(|(name, definition)| ScriptListing {
                name: name.clone(),
                icon: definition.icon.clone(),
                command_count: pragma_core::scripts::flatten_commands(&definition.command)
                    .map_or(0, |commands| commands.len()),
                run: runs
                    .values()
                    .find(|run| run.worktree_id == worktree_id && &run.name == name)
                    .cloned(),
            })
            .collect();
        Ok(ScriptListResult {
            scripts,
            error: None,
        })
    }

    /// Starts a named script in a worktree, or returns the run already going.
    ///
    /// One run per script per worktree: a second tap while a dev server is
    /// already up should show it, not start a second one fighting for the same
    /// port. `request_id` covers the narrower case of the *same* tap arriving
    /// twice after a retry.
    pub fn run_script(
        &self,
        worktree_id: &str,
        name: &str,
        request_id: &str,
    ) -> Result<ScriptRun, RegistryError> {
        if let Some(existing) = self.existing_run(worktree_id, name)? {
            return Ok(existing);
        }
        let (project_id, cwd) = self.worktree_location(worktree_id)?;
        let root = self.project_root(&project_id).unwrap_or(cwd);
        let config = worktree_scripts::effective_scripts(self.scripts_home(), &root)
            .map_err(RegistryError::Scripts)?;
        let definition = config
            .run_scripts
            .get(name)
            .ok_or_else(|| RegistryError::NotFound(format!("script `{name}`")))?;
        let commands = pragma_core::scripts::flatten_commands(&definition.command)
            .map_err(|error| RegistryError::Scripts(error.to_string()))?;
        if commands.is_empty() {
            return Err(RegistryError::Scripts(format!(
                "script `{name}` has no commands"
            )));
        }
        let run_id = uuid::Uuid::new_v4().to_string();
        let mut tab_ids = Vec::with_capacity(commands.len());
        for (index, command) in commands.iter().enumerate() {
            // One tab per command, titled by the script: on a phone these are
            // rows to pick between, and on the desktop they are the panes the
            // script's split tree arranges.
            let tab = self.open_terminal_tab(
                worktree_id,
                &format!("{request_id}:{index}"),
                Some(&script_tab_title(name, index, commands.len())),
            )?;
            // The command is typed into the live shell rather than replacing
            // it, so the terminal survives the command exiting and shows why.
            if let Err(error) = self.write(&tab.id, &format!("{command}\r")) {
                eprintln!("script {name}: failed to send command {index}: {error}");
            }
            tab_ids.push(tab.id);
        }
        let run = ScriptRun {
            run_id: run_id.clone(),
            worktree_id: worktree_id.to_string(),
            name: name.to_string(),
            tab_ids,
        };
        let mut runs = self
            .script_runs
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        runs.insert(run_id, run.clone());
        Ok(run)
    }

    /// Ends a run and closes the terminals it opened. Idempotent.
    pub fn stop_script(&self, run_id: &str) -> Result<(), RegistryError> {
        let run = self
            .script_runs
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .remove(run_id);
        let Some(run) = run else {
            return Ok(());
        };
        for tab_id in &run.tab_ids {
            if let Err(error) = self.close_tab(tab_id) {
                eprintln!(
                    "stop script {}: failed to close {tab_id}: {error}",
                    run.name
                );
            }
        }
        Ok(())
    }

    /// The run already going for this script in this worktree, if any.
    ///
    /// A run whose terminals have all been closed — from the desktop, or by the
    /// user closing the last row — is not a run any more, so it is forgotten
    /// here rather than blocking a fresh start forever.
    fn existing_run(
        &self,
        worktree_id: &str,
        name: &str,
    ) -> Result<Option<ScriptRun>, RegistryError> {
        let live: std::collections::HashSet<String> = self
            .sessions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .keys()
            .cloned()
            .collect();
        let mut runs = self
            .script_runs
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        runs.retain(|_, run| run.tab_ids.iter().any(|tab_id| live.contains(tab_id)));
        Ok(runs
            .values()
            .find(|run| run.worktree_id == worktree_id && run.name == name)
            .cloned())
    }

    /// Re-asserts host-owned tabs over a snapshot the desktop just published.
    ///
    /// The desktop publishes its own durable rows, which know nothing about a
    /// tab a phone opened a moment ago and may still carry one a phone just
    /// closed. Neither is a conflict to resolve: for tabs the host created,
    /// the host is authoritative.
    fn apply_managed_tabs(&self, snapshot: &mut WorkspaceSnapshot) {
        let Ok(managed) = self.managed_tabs.lock() else {
            return;
        };
        snapshot
            .tabs
            .retain(|tab| !managed.tombstones.iter().any(|id| id == &tab.id));
        for tab in &managed.tabs {
            if snapshot.tabs.iter().any(|existing| existing.id == tab.id) {
                continue;
            }
            snapshot.tabs.push(Tab {
                order_index: next_order_index(snapshot, &tab.worktree_id),
                ..tab.clone()
            });
        }
    }

    /// Persists a launched agent's identity and default title on its owning host.
    pub fn set_tab_agent(&self, tab: Tab, agent_id: &str, title: &str) -> Result<(), String> {
        if self
            .workspace
            .lock()
            .map_err(|_| "workspace lock poisoned".to_string())?
            .is_none()
        {
            self.publish_workspace(WorkspaceSnapshot {
                projects: Vec::new(),
                worktrees: Vec::new(),
                tabs: vec![tab.clone()],
            });
        }
        self.mutate_workspace(|snapshot| {
            let index = snapshot
                .tabs
                .iter()
                .position(|existing| existing.id == tab.id);
            let index = index.unwrap_or_else(|| {
                snapshot.tabs.push(tab);
                snapshot.tabs.len() - 1
            });
            let tab = &mut snapshot.tabs[index];
            tab.agent_id = Some(agent_id.to_string());
            if !tab.user_renamed {
                tab.title = Some(title.to_string());
            }
            Ok(())
        })
    }

    /// Updates a session-reported title only when the tab is daemon-owned by an agent.
    pub fn set_agent_tab_title(&self, tab_id: &str, title: &str) -> Result<(), String> {
        self.mutate_workspace(|snapshot| {
            let tab = snapshot
                .tabs
                .iter_mut()
                .find(|tab| tab.id == tab_id)
                .ok_or_else(|| format!("tab not found: {tab_id}"))?;
            if tab.agent_id.is_some() && !tab.user_renamed {
                tab.title = Some(title.to_string());
            }
            Ok(())
        })
    }

    /// Brings the running `pragma-watch` set in line with the live agent
    /// sessions. Called on a timer, and directly after anything that changes
    /// the set (a headless launch, a fresh workspace publish) so a new session
    /// does not wait out a full tick for its watcher.
    pub fn reconcile_watchers(&self) {
        let desired = self.desired_watchers();
        self.watchers.reconcile(&self.plugins, &desired, &|entry| {
            self.invocations.fresh_launch_selection(
                &entry.worktree_id,
                &entry.tab_id,
                crate::watchers::LAUNCH_SELECTION_WINDOW_SECS,
            )
        });
    }

    /// Replaces a tab's watcher so the one that runs was started with the
    /// launch just prepared there, and so receives its selection.
    pub(crate) fn restart_watcher_for_launch(&self, tab_id: &str) {
        self.watchers.restart(tab_id);
        self.reconcile_watchers();
    }

    /// One entry per live session whose mirrored tab or runtime report identifies an agent.
    ///
    /// Both halves matter: the session map proves the PTY is still running
    /// (the desktop's snapshot can outlive it, and does after a crash). The
    /// snapshot carries launched agent ids; runtime reports identify manually
    /// started agents in otherwise-plain terminal tabs.
    fn desired_watchers(&self) -> Vec<DesiredWatcher> {
        // The two locks are taken in sequence, never nested: the session map is
        // copied out and released before the workspace lock is acquired.
        let live: HashMap<String, String> = {
            let Ok(sessions) = self.sessions.lock() else {
                return Vec::new();
            };
            sessions
                .values()
                .map(|session| (session.id().to_string(), session.worktree_id().to_string()))
                .collect()
        };
        let reported = self
            .agent_statuses
            .lock()
            .map(|statuses| statuses.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let Ok(workspace) = self.workspace.lock() else {
            return Vec::new();
        };
        let Some(snapshot) = workspace.as_ref() else {
            return Vec::new();
        };
        snapshot
            .tabs
            .iter()
            .filter(|tab| matches!(tab.kind, TabKind::Terminal))
            .filter_map(|tab| {
                let worktree_id = live.get(&tab.id)?;
                let agent_id = tab.agent_id.clone().or_else(|| {
                    let mut agents = reported
                        .iter()
                        .filter(|(reported_worktree, reported_tab, _)| {
                            reported_worktree == worktree_id && reported_tab == &tab.id
                        })
                        .map(|(_, _, agent)| agent);
                    let first = agents.next()?.clone();
                    agents.all(|agent| agent == &first).then_some(first)
                })?;
                Some(DesiredWatcher {
                    tab_id: tab.id.clone(),
                    worktree_id: worktree_id.clone(),
                    agent_id,
                })
            })
            .collect()
    }

    /// Returns daemon-owned agent identity/title metadata for locally persisted tabs.
    pub fn tab_agent_metadata(&self, tab_ids: &[String]) -> Result<Vec<TabAgentMetadata>, String> {
        let workspace = self
            .workspace
            .lock()
            .map_err(|_| "workspace lock poisoned".to_string())?;
        let snapshot = workspace
            .as_ref()
            .ok_or_else(|| "desktop has not published a workspace snapshot".to_string())?;
        Ok(snapshot
            .tabs
            .iter()
            .filter(|tab| tab_ids.contains(&tab.id))
            .filter_map(|tab| {
                tab.agent_id.as_ref().map(|agent_id| TabAgentMetadata {
                    tab_id: tab.id.clone(),
                    agent_id: agent_id.clone(),
                    title: tab.title.clone(),
                })
            })
            .collect())
    }

    /// Launches an agent when no desktop controller is connected: resolves an
    /// existing mirrored worktree — or creates a fresh git worktree via
    /// `pragma-core` — spawns the PTY, schedules the agent's startup/prefill
    /// input, and merges the new worktree/tab into the mirrored snapshot so a
    /// paired phone sees them immediately. The desktop adopts headless-created
    /// worktrees from disk on its next publish.
    pub fn launch_agent_headless(&self, payload: Value) -> Result<Value, String> {
        let args: AgentSessionLaunchPayload =
            serde_json::from_value(payload).map_err(|error| error.to_string())?;
        let project_root = self.mirrored_project_path(&args.project_id)?;
        self.plugins
            .ensure_root(&project_root)
            .map_err(|error| error.to_string())?;
        let (worktree_id, cwd) = match (args.worktree_id, args.new_worktree) {
            (Some(_), Some(_)) => {
                return Err(
                    "agentSessionLaunch: provide either worktreeId or newWorktree, not both"
                        .to_string(),
                );
            }
            (None, None) => {
                return Err("agentSessionLaunch: worktreeId or newWorktree is required".to_string());
            }
            (Some(id), None) => {
                let cwd = self.mirrored_worktree_path(&args.project_id, &id)?;
                (id, cwd)
            }
            (None, Some(spec)) => self.create_worktree_headless(&args.project_id, &spec)?,
        };
        let tab_id = self.launch_agent_session(&AgentLaunch {
            project_id: args.project_id.clone(),
            worktree_id: worktree_id.clone(),
            cwd,
            agent_id: args.agent_id.clone(),
            model_id: args.model_id.clone(),
            reasoning_id: args.reasoning_id.clone(),
            model_cmd: args.model_cmd.clone(),
            options: AgentLaunchOptions {
                mode_id: args.mode_id.clone(),
                permission_mode_id: args.permission_mode_id.clone(),
                slash_command: args.slash_command.clone(),
            },
            prompt: args.prompt.clone(),
            fanout: None,
        })?;
        Ok(json!({ "worktreeId": worktree_id, "tabId": tab_id }))
    }

    /// Opens one agent-owned terminal tab: resolves the launch command from the
    /// catalog, spawns the PTY, schedules the startup/prefill input, mirrors the
    /// tab, and starts its watcher.
    ///
    /// This is the single server-owned launch path. Both the controller-free
    /// `agentSessionLaunch` and every fanout attempt go through it, so the two
    /// cannot drift in command construction, tagging, or watcher supervision.
    pub fn launch_agent_session(&self, launch: &AgentLaunch) -> Result<String, String> {
        let resolved = self.resolve_agent_launch(
            &launch.agent_id,
            launch.model_id.as_deref(),
            launch.reasoning_id.as_deref(),
            launch.model_cmd.as_deref(),
            &launch.options,
        )?;
        let prompt = agent_options::launch_prompt(
            &resolved.agent,
            launch.options.slash_command.as_deref(),
            launch.prompt.as_deref(),
        )?;
        let mut selection = crate::agent_resume::selection_from_launch(launch);
        // Record the effective mode and permission mode, so a resume does not
        // silently pick up a future default change.
        agent_options::effective_selection(&resolved.agent, &mut selection)?;
        let ResolvedAgentLaunch {
            spec,
            parts,
            model_cmd,
            agent_name,
            supports_resume,
            ..
        } = resolved;
        let tab_id = Uuid::new_v4().to_string();
        // A server-owned launch of an opted-in agent is recorded exactly like
        // the desktop's `prepareAgentLaunch`: the same durable primitive, so
        // both paths restore identically after a crash or update. A raw
        // `modelCmd` snippet cannot be reconstructed as argv, so it stays on
        // the untracked path rather than recording a command a resume could
        // not reproduce.
        let parts = if supports_resume && model_cmd.is_none() {
            let project_root = self.mirrored_project_path(&launch.project_id).ok();
            let accounts = self.accounts.effective_references(
                self,
                &launch.agent_id,
                project_root.as_deref(),
            )?;
            let run_id = self.prepare_invocation(
                &tab_id,
                &launch.worktree_id,
                &launch.project_id,
                &launch.cwd,
                &launch.agent_id,
                &parts,
                selection,
                None,
                accounts,
            )?;
            self.wrap_agent_run(&run_id, &parts)
        } else {
            parts
        };
        let project_root = self.mirrored_project_path(&launch.project_id).ok();
        let account_env = self.accounts.launch_env(
            self,
            &launch.agent_id,
            project_root.as_deref(),
            Some(&tab_id),
        );
        // A server-owned launch has no shell picker behind it, so the project's
        // own configured shell decides.
        let _events = self
            .spawn_agent_session(
                &tab_id,
                &launch.worktree_id,
                &launch.cwd,
                launch.fanout.as_ref(),
                &account_env,
            )
            .map_err(|error| error.to_string())?;
        let session = self
            .sessions
            .lock()
            .map_err(|_| "sessions lock poisoned".to_string())?
            .get(&tab_id)
            .cloned()
            .ok_or_else(|| "spawned session disappeared".to_string())?;
        thread::spawn(move || {
            schedule_agent_launch(
                &session,
                &spec,
                &parts,
                model_cmd.as_deref(),
                prompt.as_deref(),
            );
        });
        self.append_mirrored_tab(
            &launch.project_id,
            &launch.worktree_id,
            &tab_id,
            &launch.agent_id,
            &agent_name,
            launch.fanout.as_ref(),
        );
        // The tab is only now in the mirrored snapshot, which is where the
        // watcher set is derived from — without this the client that launched
        // the agent would wait out a reconcile tick before it could reply.
        self.reconcile_watchers();
        Ok(tab_id)
    }

    /// The computer-use engine this host owns.
    pub fn computer(&self) -> &Arc<crate::computer::ComputerService> {
        &self.computer
    }

    /// The durable fanout record this host owns.
    pub fn fanouts(&self) -> &Arc<crate::fanouts::FanoutStore> {
        &self.fanouts
    }

    /// Absolute project root from the mirrored workspace.
    pub fn project_root(&self, project_id: &str) -> Result<String, String> {
        self.mirrored_project_path(project_id)
    }

    /// Every worktree the mirrored workspace knows about.
    pub fn mirrored_worktrees(&self) -> Vec<Worktree> {
        self.workspace
            .lock()
            .ok()
            .and_then(|workspace| {
                workspace
                    .as_ref()
                    .map(|snapshot| snapshot.worktrees.clone())
            })
            .unwrap_or_default()
    }

    /// Adds a server-created worktree to the mirrored snapshot.
    pub fn insert_mirrored_worktree(&self, worktree: Worktree) -> Result<(), String> {
        self.mutate_workspace(|snapshot| {
            snapshot
                .worktrees
                .retain(|existing| existing.id != worktree.id);
            snapshot.worktrees.push(worktree);
            Ok(())
        })
    }

    /// Drops a worktree (and its tabs) from the mirrored snapshot after the
    /// checkout itself is gone.
    pub fn remove_mirrored_worktree(&self, worktree_id: &str) {
        let _ = self.mutate_workspace(|snapshot| {
            snapshot
                .worktrees
                .retain(|existing| existing.id != worktree_id);
            snapshot.tabs.retain(|tab| tab.worktree_id != worktree_id);
            Ok(())
        });
    }

    /// The plugin catalog, with `root` registered first so a project's own
    /// plugins are resolved before it is read.
    pub fn project_catalog(&self, project_root: &str) -> Result<Value, String> {
        self.plugins
            .ensure_root(project_root)
            .map_err(|error| error.to_string())?;
        self.plugins
            .handle_rpc(&json!({ "action": "catalog" }))
            .map_err(|error| error.to_string())
    }

    /// Bounded tail of a live session's output: `(raw bytes, plain text)`.
    pub fn session_output(&self, tab_id: &str, lines: usize) -> Result<(Vec<u8>, String), String> {
        let session = self
            .sessions
            .lock()
            .map_err(|_| "sessions lock poisoned".to_string())?
            .get(tab_id)
            .cloned()
            .ok_or_else(|| format!("no live session for tab {tab_id}"))?;
        let raw = session.scrollback_bytes();
        let text = pragma_protocol::scrollback::plain_text(&raw, lines);
        Ok((raw, text))
    }

    /// A session's raw scrollback and whether its shell has exited, or `None`
    /// once the session is gone.
    pub fn session_scrollback(&self, session_id: &str) -> Option<(Vec<u8>, bool)> {
        let session = self.sessions.lock().ok()?.get(session_id).cloned()?;
        Some((session.scrollback_bytes(), session.has_exited()))
    }

    /// True when a watcher is attached to this session.
    pub fn has_watcher(&self, tab_id: &str) -> bool {
        self.watchers.is_watching(tab_id)
    }

    /// True when a session is still live.
    pub fn has_live_session(&self, tab_id: &str) -> bool {
        self.sessions
            .lock()
            .is_ok_and(|sessions| sessions.contains_key(tab_id))
    }

    /// How many terminal sessions are live, for the termination log line.
    pub fn live_session_count(&self) -> usize {
        self.sessions.lock().map_or_else(
            |poisoned| poisoned.into_inner().len(),
            |sessions| sessions.len(),
        )
    }

    /// The mirrored row for a tab, cloned out of the workspace snapshot. Used
    /// by launch preparation (the tab's shell) and restore (its shell and
    /// fanout identity).
    pub(crate) fn mirrored_tab(&self, tab_id: &str) -> Option<Tab> {
        self.workspace
            .lock()
            .ok()?
            .as_ref()?
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .cloned()
    }

    /// True when a tab was closed through this host; it must never be restored.
    pub(crate) fn tab_is_tombstoned(&self, tab_id: &str) -> bool {
        self.managed_tabs
            .lock()
            .is_ok_and(|managed| managed.tombstones.iter().any(|id| id == tab_id))
    }

    /// True when the mirrored workspace still carries the tab, so a proactive
    /// restore is allowed to bring its session back.
    pub(crate) fn tab_is_open(&self, tab_id: &str) -> bool {
        if self.tab_is_tombstoned(tab_id) {
            return false;
        }
        self.workspace.lock().is_ok_and(|workspace| {
            workspace
                .as_ref()
                .is_some_and(|snapshot| snapshot.tabs.iter().any(|tab| tab.id == tab_id))
        })
    }

    /// Ends every live invocation record for a tab whose session is gone, so a
    /// later restart never resurrects a session the user deliberately left.
    fn end_invocations_for_tab(&self, tab_id: &str) {
        if let Err(error) = self.invocations.end_for_tab(tab_id) {
            eprintln!("agent invocations: could not end records for tab {tab_id}: {error}");
        }
    }

    /// The completion journal directory beside the socket, for re-reading a
    /// delayed wrapper's exit just before a restore rotates an execution.
    pub(crate) fn completions_dir(&self) -> PathBuf {
        crate::invocations::completions_dir(&self.server_dir)
    }

    /// The lifecycle gate for one tab. A restore holds it across its final
    /// revalidation, spawn, and command write; a close, kill, session exit, or
    /// new launch holds it while it retires the tab's records, so the two can
    /// never interleave into a session nobody owns.
    pub(crate) fn tab_gate(&self, tab_id: &str) -> Arc<Mutex<()>> {
        let mut gates = self
            .tab_gates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(
            gates
                .entry(tab_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    /// Drops a session this process just spawned but could not hand its command
    /// to. Never takes the tab gate: every caller already holds it.
    pub(crate) fn discard_session(&self, session_id: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            if let Some(session) = sessions.remove(session_id) {
                let _ = session.kill();
            }
        }
        self.clear_agents_for_tab(session_id);
    }

    /// Spawns an agent session's PTY, exporting the fanout identity when the
    /// session is one attempt of a fanout.
    fn spawn_agent_session(
        &self,
        tab_id: &str,
        worktree_id: &str,
        cwd: &str,
        fanout: Option<&FanoutMembership>,
        account_env: &[(String, String)],
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        let mut env = fanout.map_or_else(Vec::new, |fanout| {
            vec![
                (
                    pragma_constants::CONSTANTS.fanout.env_fanout_id.clone(),
                    fanout.fanout_id.clone(),
                ),
                (
                    pragma_constants::CONSTANTS.fanout.env_member_id.clone(),
                    fanout.member_id.clone(),
                ),
            ]
        });
        env.extend_from_slice(account_env);
        self.spawn_with_env(
            tab_id.to_string(),
            worktree_id.to_string(),
            cwd.to_string(),
            AGENT_SESSION_COLS,
            AGENT_SESSION_ROWS,
            None,
            &env,
        )
    }

    fn mirrored_project_path(&self, project_id: &str) -> Result<String, String> {
        let workspace = self
            .workspace
            .lock()
            .map_err(|_| "workspace lock poisoned".to_string())?;
        workspace
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .projects
                    .iter()
                    .find(|project| project.id == project_id)
            })
            .map(|project| project.path.clone())
            .ok_or_else(|| format!("project not found: {project_id}"))
    }

    /// Resolves an existing worktree's path from the mirrored snapshot.
    fn mirrored_worktree_path(
        &self,
        project_id: &str,
        worktree_id: &str,
    ) -> Result<String, String> {
        let workspace = self
            .workspace
            .lock()
            .map_err(|_| "workspace lock poisoned".to_string())?;
        let snapshot = workspace
            .as_ref()
            .ok_or_else(|| "desktop has not published a workspace snapshot".to_string())?;
        snapshot
            .worktrees
            .iter()
            .find(|worktree| worktree.id == worktree_id && worktree.project_id == project_id)
            .map(|worktree| worktree.path.clone())
            .ok_or_else(|| "worktree is not present in mirrored workspace".to_string())
    }

    /// Creates a fresh git worktree for a headless launch, mirroring the
    /// desktop's layout (`<project>/.pragma/worktrees/<uuid>`, new branch
    /// forked from the parent worktree) through the same `pragma-core` git
    /// operations, then merges it into the mirrored snapshot. Returns the new
    /// `(worktreeId, path)`.
    fn create_worktree_headless(
        &self,
        project_id: &str,
        spec: &NewWorktreeSpec,
    ) -> Result<(String, String), String> {
        let branch = spec.branch.trim();
        if branch.is_empty() {
            return Err("branch is required".to_string());
        }
        let (project_path, parent) = {
            let workspace = self
                .workspace
                .lock()
                .map_err(|_| "workspace lock poisoned".to_string())?;
            let snapshot = workspace
                .as_ref()
                .ok_or_else(|| "desktop has not published a workspace snapshot".to_string())?;
            let project_path = snapshot
                .projects
                .iter()
                .find(|project| project.id == project_id)
                .map(|project| project.path.clone())
                .ok_or_else(|| "project is not present in mirrored workspace".to_string())?;
            let parent = snapshot
                .worktrees
                .iter()
                .find(|worktree| {
                    worktree.id == spec.parent_worktree_id && worktree.project_id == project_id
                })
                .cloned()
                .ok_or_else(|| {
                    "parent worktree is not present in mirrored workspace".to_string()
                })?;
            (project_path, parent)
        };
        let worktree_id = Uuid::new_v4().to_string();
        let path = Path::new(&project_path)
            .join(".pragma/worktrees")
            .join(&worktree_id)
            .to_string_lossy()
            .into_owned();
        run_core_git(&GitRequest::EnsurePragmaExcluded {
            project_root: project_path.clone(),
        })?;
        run_core_git(&GitRequest::CreateWorktree {
            parent_root: parent.path,
            branch: branch.to_string(),
            path: path.clone(),
            source_branch: None,
        })?;
        let worktree = Worktree {
            id: worktree_id.clone(),
            project_id: project_id.to_string(),
            parent_id: Some(parent.id),
            branch: branch.to_string(),
            title: spec
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_string),
            path: path.clone(),
            is_main: false,
            hidden: false,
            created_at: now_timestamp(),
        };
        self.mutate_workspace(|snapshot| {
            snapshot.worktrees.push(worktree);
            Ok(())
        })?;
        // Same setup the desktop runs on the worktrees it creates: an agent
        // launched into a checkout without its dependencies fails for a
        // reason that has nothing to do with its prompt.
        worktree_scripts::run_setup(self.scripts_home(), &project_path, &path, &worktree_id)?;
        Ok((worktree_id, path))
    }

    /// Merges the headless launch's terminal tab into the mirrored snapshot so
    /// remote subscribers can render it. Best-effort: the desktop's next
    /// publish replaces the snapshot with its own durable rows.
    fn append_mirrored_tab(
        &self,
        project_id: &str,
        worktree_id: &str,
        tab_id: &str,
        agent_id: &str,
        agent_title: &str,
        fanout: Option<&FanoutMembership>,
    ) {
        let tab = Tab {
            id: tab_id.to_string(),
            project_id: project_id.to_string(),
            worktree_id: worktree_id.to_string(),
            kind: TabKind::Terminal,
            title: Some(agent_title.to_string()),
            url: None,
            file_path: None,
            whiteboard_id: None,
            diff_side: None,
            diff_commit: None,
            pr_number: None,
            plugin_id: None,
            plugin_view_id: None,
            plugin_payload: None,
            plugin_dedupe_key: None,
            agent_id: Some(agent_id.to_string()),
            fanout_id: fanout.map(|fanout| fanout.fanout_id.clone()),
            fanout_member_id: fanout.map(|fanout| fanout.member_id.clone()),
            user_renamed: false,
            shell: None,
            order_index: 0,
            created_at: now_timestamp(),
        };
        if let Err(error) = self.mutate_workspace(|snapshot| {
            let next_index = snapshot
                .tabs
                .iter()
                .filter(|existing| existing.worktree_id == worktree_id)
                .map(|existing| existing.order_index)
                .max()
                .map_or(0, |max| max + 1);
            snapshot.tabs.push(Tab {
                fanout_id: None,
                fanout_member_id: None,
                order_index: next_index,
                ..tab
            });
            Ok(())
        }) {
            eprintln!("headless launch: failed to mirror tab {tab_id}: {error}");
        }
    }

    /// Resolves an agent's launch spec + shell command from the plugin catalog
    /// for the selected model/reasoning combination. A `model_cmd` snippet
    /// (for example `--model moonshot/kimi-k3`) overrides the catalog
    /// selection: the base launch command (no model/reasoning args) is used
    /// and the snippet is appended verbatim. The mode and permission-mode args
    /// from `options` follow the model/reasoning args.
    fn resolve_agent_launch(
        &self,
        agent_id: &str,
        model_id: Option<&str>,
        reasoning_id: Option<&str>,
        model_cmd: Option<&str>,
        options: &AgentLaunchOptions,
    ) -> Result<ResolvedAgentLaunch, String> {
        let catalog = self
            .plugins
            .handle_rpc(&json!({ "action": "catalog" }))
            .map_err(|error| error.to_string())?;
        let agent = catalog["agents"]
            .as_array()
            .and_then(|agents| agents.iter().find(|agent| agent["id"] == agent_id))
            .ok_or_else(|| format!("agent not found: {agent_id}"))?;
        // A raw model command bypasses catalog model/reasoning matching and
        // launches from the base command instead.
        let (model_id, reasoning_id) = match model_cmd {
            Some(_) => (None, None),
            None => (model_id, reasoning_id),
        };
        let command = agent["launch"]["commands"]
            .as_array()
            .and_then(|commands| {
                commands.iter().find(|command| {
                    optional_str(&command["modelId"]) == model_id
                        && optional_str(&command["reasoningId"]) == reasoning_id
                })
            })
            .and_then(|launch| launch["command"].as_array())
            .ok_or_else(|| "agent launch command does not match selected model".to_string())?
            .iter()
            .map(|part| {
                part.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "agent launch command contains non-string".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut parts = command;
        parts.extend(agent_options::option_args(agent, options)?);
        let agent_name = agent["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .unwrap_or(agent_id)
            .to_string();
        Ok(ResolvedAgentLaunch {
            spec: agent["launch"].clone(),
            parts,
            model_cmd: model_cmd.map(str::to_string),
            agent_name,
            agent: agent.clone(),
            supports_resume: agent["supportsResume"] == Value::Bool(true),
        })
    }

    /// Subscribes to the workspace snapshot-then-delta stream. The snapshot is
    /// the cached mirror, or an empty payload when the desktop has not yet
    /// published. Mirrors `subscribe_agents`.
    pub fn subscribe_workspace(
        &self,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        let (tx, rx) = mpsc::channel();
        // Lock the workspace snapshot first, then the subscriber list. This
        // matches the order used by `publish_workspace` (workspace ->
        // subscribers) and prevents a deadlock when a publish races with a new
        // subscription. The subscriber is added while the workspace guard is
        // still held so a concurrent publish cannot update the snapshot and
        // broadcast before this subscriber is registered.
        let snapshot = {
            let workspace = self
                .workspace
                .lock()
                .map_err(|_| RegistryError::LockPoisoned)?;
            let snapshot = workspace.as_ref().map_or_else(
                || serde_json::json!({ "projects": [], "worktrees": [], "tabs": [] }),
                |snapshot| serde_json::to_value(snapshot).unwrap_or(serde_json::Value::Null),
            );
            let mut subscribers = self
                .workspace_subscribers
                .lock()
                .map_err(|_| RegistryError::LockPoisoned)?;
            subscribers.push(tx);
            snapshot
        };
        Ok((
            vec![EventFrame::Snapshot {
                subscription: ProtocolEventKind::Workspace,
                payload: snapshot,
            }],
            rx,
        ))
    }

    /// Fans a delta event out to workspace subscribers, pruning any whose channel
    /// has gone away. Mirrors `broadcast_agent`.
    fn broadcast_workspace(&self, event: &EventFrame) {
        if let Ok(mut subscribers) = self.workspace_subscribers.lock() {
            subscribers.retain(|tx| tx.send(event.clone()).is_ok());
        }
    }

    /// Spawns a session with no extra environment.
    pub fn spawn(
        &self,
        session_id: String,
        worktree_id: String,
        cwd: String,
        cols: u16,
        rows: u16,
        shell: Option<ShellProfile>,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        self.spawn_with_env(session_id, worktree_id, cwd, cols, rows, shell, &[])
    }

    /// Spawns a session with extra environment variables exported into it.
    // Session setup already carries identity, geometry, and the shell; the
    // environment is one more independent axis.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_with_env(
        &self,
        session_id: String,
        worktree_id: String,
        cwd: String,
        cols: u16,
        rows: u16,
        shell: Option<ShellProfile>,
        extra_env: &[(String, String)],
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        // Reject duplicates before the expensive PTY open, but spawn the shell
        // outside the registry lock so concurrent writes/resizes/attaches to other
        // sessions are not serialized behind a blocking openpty + fork.
        if self
            .sessions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .contains_key(&session_id)
        {
            return Err(RegistryError::AlreadyExists(session_id));
        }
        let socket_path = self.socket_path.to_string_lossy();
        let weak_sessions = Arc::downgrade(&self.sessions);
        let weak_statuses = Arc::downgrade(&self.agent_statuses);
        let weak_messages = Arc::downgrade(&self.recent_agent_messages);
        let exited_session_id = session_id.clone();
        let session = Session::spawn_with_exit_handler(
            session_id.clone(),
            worktree_id,
            cwd,
            cols,
            rows,
            &socket_path,
            shell,
            extra_env,
            move |exited_session| {
                let mut removed = false;
                if let Some(sessions) = weak_sessions.upgrade() {
                    if let Ok(mut sessions) = sessions.lock() {
                        if sessions
                            .get(&exited_session_id)
                            .is_some_and(|current| Arc::ptr_eq(current, exited_session))
                        {
                            sessions.remove(&exited_session_id);
                            removed = true;
                        }
                    }
                }
                if !removed {
                    return;
                }
                if let Some(statuses) = weak_statuses.upgrade() {
                    if let Ok(mut statuses) = statuses.lock() {
                        statuses.retain(|(_, tab_id, _), _| tab_id != &exited_session_id);
                    }
                }
                if let Some(messages) = weak_messages.upgrade() {
                    if let Ok(mut messages) = messages.lock() {
                        messages.retain(|(_, tab_id, _), _| tab_id != &exited_session_id);
                    }
                }
            },
        )?;
        let attach = session.attach(None)?;
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        if sessions.contains_key(&session_id) {
            // Lost a race with a concurrent spawn of the same id; drop ours.
            session.kill()?;
            return Err(RegistryError::AlreadyExists(session_id));
        }
        sessions.insert(session_id.clone(), Arc::clone(&session));
        if session.has_exited()
            && sessions
                .get(&session_id)
                .is_some_and(|current| Arc::ptr_eq(current, &session))
        {
            sessions.remove(&session_id);
        }
        Ok(attach)
    }

    /// Attaches to a session's event stream. A `Some` size resizes the PTY to
    /// the attacher's viewport (an interactive client taking over the display);
    /// `None` attaches as a passive observer — e.g. a plugin watcher — without
    /// disturbing the size the interactive client already set.
    pub fn attach(
        &self,
        session_id: &str,
        size: Option<(u16, u16)>,
        cursor: Option<u64>,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let session = sessions
            .get(session_id)
            .ok_or_else(|| RegistryError::NotFound(session_id.to_string()))?;
        if let Some((cols, rows)) = size {
            session.resize(cols, rows)?;
        }
        Ok(session.attach(cursor)?)
    }

    pub fn write(&self, session_id: &str, data: &str) -> Result<(), RegistryError> {
        self.session(session_id)?.write(data)?;
        Ok(())
    }

    pub fn write_bytes(&self, session_id: &str, data: &[u8]) -> Result<(), RegistryError> {
        self.session(session_id)?.write_bytes(data)?;
        Ok(())
    }

    pub fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), RegistryError> {
        self.session(session_id)?.resize(cols, rows)?;
        Ok(())
    }

    /// Resizes on behalf of a viewport-lease holder. Without a matching lease
    /// the size is only remembered, so a background layout observer on one
    /// device cannot fight the device the user is actually typing on.
    pub fn resize_with_lease(
        &self,
        session_id: &str,
        cols: u16,
        rows: u16,
        lease_id: Option<&str>,
    ) -> Result<bool, RegistryError> {
        Ok(self
            .session(session_id)?
            .resize_with_lease(cols, rows, lease_id)?)
    }

    /// Reports a session's grid, liveness, and whether its viewport is leased.
    pub fn session_info(&self, session_id: &str) -> Result<SessionInfo, RegistryError> {
        let session = self.session(session_id)?;
        let viewport = session.viewport_info();
        Ok(SessionInfo {
            session_id: session_id.to_string(),
            cols: i64::from(viewport.cols),
            rows: i64::from(viewport.rows),
            alive: !session.has_exited(),
            leased: viewport.leased,
            generation: i64::try_from(viewport.generation).unwrap_or(i64::MAX),
        })
    }

    /// Grants temporary exclusive ownership of a session's grid.
    pub fn acquire_viewport(
        &self,
        session_id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<ViewportLease, RegistryError> {
        let ttl = lease_ttl();
        let grant = self
            .session(session_id)?
            .acquire_viewport(cols, rows, ttl)?;
        Ok(ViewportLease {
            lease_id: grant.lease_id,
            session_id: session_id.to_string(),
            cols: i64::from(grant.cols),
            rows: i64::from(grant.rows),
            previous_cols: Some(i64::from(grant.previous_cols)),
            previous_rows: Some(i64::from(grant.previous_rows)),
            generation: i64::try_from(grant.generation).unwrap_or(i64::MAX),
            expires_in_ms: i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX),
        })
    }

    /// Extends a held viewport lease.
    pub fn renew_viewport(&self, session_id: &str, lease_id: &str) -> Result<(), RegistryError> {
        self.session(session_id)?
            .renew_viewport(lease_id, lease_ttl())?;
        Ok(())
    }

    /// Hands a viewport back and restores the size its owner last wanted.
    pub fn release_viewport(&self, session_id: &str, lease_id: &str) -> Result<(), RegistryError> {
        self.session(session_id)?.release_viewport(lease_id)?;
        Ok(())
    }

    /// Expires leases whose holder stopped renewing.
    ///
    /// This runs on a timer rather than lazily, because the client that would
    /// have triggered a lazy check is precisely the one that disappeared: a
    /// backgrounded phone would otherwise leave the desktop's terminal stuck at
    /// a phone-sized grid indefinitely.
    pub fn sweep_viewport_leases(&self) -> usize {
        let Ok(sessions) = self.sessions.lock() else {
            return 0;
        };
        let sessions: Vec<Arc<Session>> = sessions.values().cloned().collect();
        sessions
            .iter()
            .filter(|session| session.expire_viewport_if_due())
            .count()
    }

    pub fn kill(&self, session_id: &str) -> Result<(), RegistryError> {
        // Serialize with a restore's final spawn: whichever wins, the tab ends
        // up with either a killed session or no session, never an orphan.
        let gate = self.tab_gate(session_id);
        let _guard = gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let session = self
            .sessions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .remove(session_id)
            .ok_or_else(|| RegistryError::NotFound(session_id.to_string()))?;
        session.kill()?;
        // The tab's session is intentionally over: no record may bring it back.
        self.end_invocations_for_tab(session_id);
        self.clear_agents_for_tab(session_id);
        Ok(())
    }

    /// Kills every session whose initial cwd matches `path` exactly OR lives
    /// underneath it. Returns the number of sessions terminated; missing
    /// sessions are skipped so this is idempotent.
    pub fn kill_for_cwd(&self, path: &str) -> Result<usize, RegistryError> {
        // The sessions lock is never held while taking a tab gate: a restore
        // takes the gate and then the sessions lock, and the reverse order
        // would deadlock.
        let target_ids: Vec<String> = {
            let sessions = self
                .sessions
                .lock()
                .map_err(|_| RegistryError::LockPoisoned)?;
            sessions
                .iter()
                .filter_map(|(id, session)| {
                    let cwd = session.cwd();
                    if cwd == path || cwd.starts_with(format!("{path}/").as_str()) {
                        Some(id.clone())
                    } else {
                        None
                    }
                })
                .collect()
        };
        let mut killed = 0;
        for id in &target_ids {
            let gate = self.tab_gate(id);
            let _guard = gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let removed = {
                let mut sessions = self
                    .sessions
                    .lock()
                    .map_err(|_| RegistryError::LockPoisoned)?;
                let Some(session) = sessions.get(id).cloned() else {
                    continue;
                };
                // Only stop tracking a session once it is actually dead. Removing
                // it first and ignoring a kill failure would orphan a still-running
                // shell in a deleted worktree with no way to reach it again.
                if session.kill().is_ok() {
                    sessions.remove(id);
                    true
                } else {
                    false
                }
            };
            if removed {
                self.end_invocations_for_tab(id);
                self.clear_agents_for_tab(id);
                killed += 1;
            }
        }
        self.remove_file_watchers_for_cwd(path);
        Ok(killed)
    }

    /// Drops a session from the registry once its process has exited on its
    /// own (a `Kill` request never happened). Called from the server's event
    /// forwarder when it observes the session's `Exit` frame, so the
    /// `Session` — and the PTY master fd + scrollback memory it holds —
    /// doesn't outlive the shell process it wrapped. Unlike [`Self::kill`],
    /// the process is already reaped by the session's own reader thread, so
    /// this only needs to drop our reference.
    pub fn remove_exited(&self, session_id: &str) {
        let gate = self.tab_gate(session_id);
        let _guard = gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(session_id);
        }
        // The shell exited on its own: the tab is finished with, not
        // interrupted, so nothing may restore it.
        self.end_invocations_for_tab(session_id);
        self.clear_agents_for_tab(session_id);
    }

    pub fn report_agent(&self, payload: AgentReportPayload) -> Result<(), RegistryError> {
        let key = (
            payload.worktree_id.clone(),
            payload.tab_id.clone(),
            payload.agent.clone(),
        );
        // A status-less report is a metadata update (session name, harness ids):
        // it must not be treated as a fresh status for fanout progress or
        // notifications. An ids-only report (`session-id` from a running run)
        // changes nothing a subscriber can observe, so it is persisted and
        // nothing is broadcast.
        let explicit_status = payload.status.is_some();
        let ids_only = !explicit_status
            && payload.session_name.is_none()
            && payload.attention_kind.is_none()
            && payload.command.is_none()
            && payload.question.is_none()
            && payload.options.is_empty()
            && payload.questions.is_empty()
            && payload.request_id.is_none();
        let mut statuses = self
            .agent_statuses
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let existed = statuses.contains_key(&key);
        // Merge with the stored entry: a status-less report (`session-name`)
        // must not disturb the last status, and a status report without a
        // session name must not drop the last reported name or harness ids.
        let mut payload = payload;
        if let Some(prev) = statuses.get(&key) {
            if payload.status.is_none() {
                payload.status = prev.status;
            }
            if payload.session_name.is_none() {
                payload.session_name.clone_from(&prev.session_name);
            }
            // Identity carries forward only within one execution: a report
            // that names a *different* run is a new execution in this tab, and
            // it must begin with no known conversation rather than inherit the
            // previous one. A report without a run id (an older reporter, or
            // an agent started outside Pragma) is assumed to be the same run.
            let same_run = match payload.agent_run_id.as_deref() {
                None => true,
                Some(run_id) => prev.agent_run_id.as_deref() == Some(run_id),
            };
            if same_run {
                if payload.harness_session_id.is_none() {
                    payload
                        .harness_session_id
                        .clone_from(&prev.harness_session_id);
                }
                if payload.agent_run_id.is_none() {
                    payload.agent_run_id.clone_from(&prev.agent_run_id);
                }
            }
            // A status-less report (a rename or a session-id update) must also
            // leave a pending attention payload intact: dropping the question
            // while keeping `attention` would leave a client with nothing to
            // answer.
            if !explicit_status {
                if payload.attention_kind.is_none() {
                    payload.attention_kind = prev.attention_kind;
                }
                if payload.command.is_none() {
                    payload.command.clone_from(&prev.command);
                }
                if payload.question.is_none() {
                    payload.question.clone_from(&prev.question);
                }
                if payload.options.is_empty() {
                    payload.options.clone_from(&prev.options);
                }
                if payload.questions.is_empty() {
                    payload.questions.clone_from(&prev.questions);
                }
                if payload.request_id.is_none() {
                    payload.request_id.clone_from(&prev.request_id);
                }
            }
        }
        // The durable invocation store is the authority on which harness
        // conversation a later resume continues.
        let clear = payload.clear_harness_session_id.unwrap_or(false);
        self.apply_session_identity(&mut payload, clear);
        let identity_only = ids_only && !clear;
        if identity_only && !existed {
            // Nothing to show: the next real status report creates the entry.
            return Ok(());
        }
        let event = agent_event(&payload);
        // `cleared` is stored like every other status: it marks an idle-but-live
        // agent session (a fresh TUI before its first turn, or a finished one),
        // so a late subscriber — e.g. a paired phone's worktree list — still
        // sees that the session exists. Live subscribers keep treating the
        // broadcast `cleared` event as "remove the indicator". Entries are
        // removed when the hosting tab's session exits
        // ([`Self::clear_agents_for_tab`]).
        let finished = if explicit_status {
            payload.status
        } else {
            None
        };
        let member_status = finished.and_then(fanout_member_status);
        let tab_id = payload.tab_id.clone();
        // The clear flag is a command, not stored state: relaying it in the
        // live event is useful, but keeping it in the snapshot would make
        // every later subscriber replay a stale instruction.
        payload.clear_harness_session_id = None;
        statuses.insert(key, payload);
        drop(statuses);
        if !existed {
            // A manually started agent has no catalog id on its mirrored tab.
            // Start its watcher before publishing status so a phone cannot see
            // a reply target whose input consumer has not even been spawned.
            self.reconcile_watchers();
        }
        // A fanout attempt's member status follows its agent, but is a separate
        // vocabulary: the attempt can be `done` while the fanout is still only
        // `partial` because a sibling failed. Only a report that actually
        // carried a status moves the fanout.
        if let Some(status) = member_status {
            self.fanouts.apply_agent_status(&tab_id, status);
        }
        // An agent that finished its turn is done with the apps it drove; its
        // next turn opens a fresh session, so the indicator never lingers.
        if matches!(finished, Some(AgentStatus::Done | AgentStatus::Cleared)) {
            self.computer.end_tab(&tab_id);
        }
        if identity_only {
            // Stored (the ids may be new), but there is nothing observable for
            // subscribers beyond what they already have.
            return Ok(());
        }
        self.broadcast_agent(&event);
        self.broadcast_agent_status()?;
        Ok(())
    }

    /// Applies a report's harness-identity instruction to the durable store.
    ///
    /// A clear is applied after the carry-forward merge and wins over any id
    /// in the same report: the harness started a new conversation, so neither
    /// the previous id nor a concurrently supplied one may survive to be
    /// auto-resumed. A setter carrying a run id must match that run — a
    /// superseded or unknown run is stale and the id is dropped from the
    /// report. A report without a run id (an older plugin, or an agent started
    /// outside Pragma) applies to the tab's newest record. Store failures
    /// never drop the report; they only log.
    fn apply_session_identity(&self, payload: &mut AgentReportPayload, clear: bool) {
        if clear {
            let cleared = match payload.agent_run_id.as_deref() {
                Some(run_id) => self.invocations.clear_harness_session_id(run_id),
                None => self
                    .invocations
                    .clear_harness_session_id_for_tab(&payload.worktree_id, &payload.tab_id),
            };
            if let Err(error) = cleared {
                eprintln!("agent invocations: session id clear failed: {error}");
            }
            payload.harness_session_id = None;
            return;
        }
        let Some(harness_session_id) = payload.harness_session_id.clone() else {
            return;
        };
        if !self.record_harness_session_id(payload, &harness_session_id) {
            // A stale run cannot move the tab's session pointer; drop the id
            // from the report rather than advertise a lie.
            payload.harness_session_id = None;
        }
    }

    /// Writes a reported harness session id onto the invocation that owns it.
    ///
    /// A report carrying a run id must match that run — a superseded or
    /// unknown run is stale and returns `false`. A report without one (an
    /// older plugin, or an agent started outside Pragma) applies to the tab's
    /// newest record. Store failures never drop the report; they only log.
    fn record_harness_session_id(
        &self,
        payload: &AgentReportPayload,
        harness_session_id: &str,
    ) -> bool {
        let Some(run_id) = payload.agent_run_id.as_deref() else {
            if let Err(error) = self.invocations.set_harness_session_id_for_tab(
                &payload.worktree_id,
                &payload.tab_id,
                harness_session_id,
            ) {
                eprintln!("agent invocations: session id write failed: {error}");
            }
            return true;
        };
        match self
            .invocations
            .set_harness_session_id(run_id, harness_session_id)
        {
            Ok(accepted) => accepted,
            Err(error) => {
                eprintln!("agent invocations: session id write failed: {error}");
                true
            }
        }
    }

    /// Subscribes to a snapshot-then-replacement stream of all live agent statuses.
    pub fn subscribe_agent_status(
        &self,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        let (tx, rx) = mpsc::channel();
        let statuses = self
            .agent_statuses
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let snapshot = serde_json::to_value(statuses.values().collect::<Vec<_>>())
            .unwrap_or(serde_json::Value::Null);
        self.agent_status_subscribers
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .push(tx);
        Ok((
            vec![EventFrame::Snapshot {
                subscription: ProtocolEventKind::AgentStatus,
                payload: snapshot,
            }],
            rx,
        ))
    }

    /// Fans the complete live-status replacement so cleared reports remove stale inbox items.
    fn broadcast_agent_status(&self) -> Result<(), RegistryError> {
        let statuses = self
            .agent_statuses
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let event = EventFrame::Delta {
            subscription: ProtocolEventKind::AgentStatus,
            payload: serde_json::to_value(statuses.values().collect::<Vec<_>>())
                .unwrap_or(serde_json::Value::Null),
        };
        drop(statuses);
        if let Ok(mut subscribers) = self.agent_status_subscribers.lock() {
            subscribers.retain(|tx| tx.send(event.clone()).is_ok());
        }
        Ok(())
    }

    /// Fans a chat message out to agent subscribers and appends it to the
    /// session's bounded replay buffer so late subscribers get the transcript.
    pub fn report_agent_message(&self, message: AgentMessage) {
        self.remember_agent_message(&message);
        self.broadcast_agent(&EventFrame::AgentMessage { message });
    }

    fn remember_agent_message(&self, message: &AgentMessage) {
        let Ok(mut messages) = self.recent_agent_messages.lock() else {
            return;
        };
        let key = (
            message.worktree_id.clone(),
            message.tab_id.clone(),
            message.agent.clone(),
        );
        let buffer = messages.entry(key).or_default();
        buffer.push(message.clone());
        let excess = buffer.len().saturating_sub(AGENT_MESSAGE_REPLAY_LIMIT);
        if excess > 0 {
            buffer.drain(..excess);
        }
    }

    /// Fans a free-form interjection out to agent subscribers. Desktop and
    /// headless launches both run watchers that own TUI-specific delivery.
    pub fn report_agent_input(&self, input: AgentInput) {
        self.broadcast_agent(&EventFrame::AgentInput { input });
    }

    /// Fans a transient interrupt out to agent subscribers. No replay buffer:
    /// interrupts are best-effort to live watchers, which are long-lived
    /// subscribers by the time a user interrupts a running agent.
    pub fn report_agent_interrupt(&self, interrupt: AgentInterrupt) {
        self.broadcast_agent(&EventFrame::AgentInterrupt { interrupt });
    }

    /// Fans a command-approval verdict out to agent subscribers. A short replay
    /// window covers watcher startup/subscription races after a toast click.
    pub fn report_agent_decision(&self, decision: AgentDecision) {
        self.remember_agent_decision(&decision);
        self.broadcast_agent(&EventFrame::AgentDecision { decision });
    }

    fn remember_agent_decision(&self, decision: &AgentDecision) {
        let Ok(mut decisions) = self.recent_agent_decisions.lock() else {
            return;
        };
        prune_agent_decisions(&mut decisions);
        decisions.push(RecentAgentDecision {
            decision: decision.clone(),
            recorded_at: Instant::now(),
        });
        let excess = decisions.len().saturating_sub(AGENT_DECISION_REPLAY_LIMIT);
        if excess > 0 {
            decisions.drain(..excess);
        }
    }

    /// Fans a question reply out to agent subscribers. A short replay window
    /// covers watcher startup/subscription races after a toast answer.
    pub fn report_agent_answer(&self, answer: AgentAnswer) {
        self.remember_agent_answer(&answer);
        self.broadcast_agent(&EventFrame::AgentAnswer { answer });
    }

    fn remember_agent_answer(&self, answer: &AgentAnswer) {
        let Ok(mut answers) = self.recent_agent_answers.lock() else {
            return;
        };
        prune_agent_answers(&mut answers);
        answers.push(RecentAgentAnswer {
            answer: answer.clone(),
            recorded_at: Instant::now(),
        });
        let excess = answers.len().saturating_sub(AGENT_DECISION_REPLAY_LIMIT);
        if excess > 0 {
            answers.drain(..excess);
        }
    }

    pub fn subscribe_agents(
        &self,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        let statuses = self
            .agent_statuses
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        let mut decisions = self
            .recent_agent_decisions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        prune_agent_decisions(&mut decisions);
        let mut answers = self
            .recent_agent_answers
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        prune_agent_answers(&mut answers);
        let (tx, rx) = mpsc::channel();
        self.agent_subscribers
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .push(tx);
        let mut snapshot: Vec<EventFrame> = statuses.values().map(agent_event).collect();
        snapshot.extend(decisions.iter().map(|entry| EventFrame::AgentDecision {
            decision: entry.decision.clone(),
        }));
        snapshot.extend(answers.iter().map(|entry| EventFrame::AgentAnswer {
            answer: entry.answer.clone(),
        }));
        if let Ok(messages) = self.recent_agent_messages.lock() {
            snapshot.extend(
                messages
                    .values()
                    .flatten()
                    .map(|message| EventFrame::AgentMessage {
                        message: message.clone(),
                    }),
            );
        }
        Ok((snapshot, rx))
    }

    /// Subscribes to filesystem changes under a worktree, lazily starting (and
    /// reusing) one recursive watcher per `worktree_id`. `root` is the trusted
    /// absolute worktree path supplied by the host client. Returns an empty
    /// snapshot (file changes are deltas only) and the delta receiver.
    pub fn subscribe_files(
        &self,
        worktree_id: String,
        root: &str,
    ) -> Result<(Vec<EventFrame>, Receiver<EventFrame>), RegistryError> {
        let (tx, rx) = mpsc::sync_channel(FILE_EVENT_CHANNEL_CAPACITY);
        let mut watchers = self
            .file_watchers
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        if let Some(watch) = watchers.get(&worktree_id) {
            watch
                .subscribers
                .lock()
                .map_err(|_| RegistryError::LockPoisoned)?
                .push(tx);
        } else {
            let subscribers: Arc<Mutex<Vec<SyncSender<EventFrame>>>> =
                Arc::new(Mutex::new(vec![tx]));
            let watcher = Self::start_file_watcher(
                &worktree_id,
                root,
                Arc::clone(&subscribers),
                Arc::clone(&self.file_watchers),
            )?;
            watchers.insert(
                worktree_id,
                WorktreeFileWatch {
                    subscribers,
                    root: root.to_string(),
                    _watcher: watcher,
                },
            );
        }
        Ok((
            vec![EventFrame::Snapshot {
                subscription: ProtocolEventKind::FileChanged,
                payload: serde_json::Value::Array(Vec::new()),
            }],
            rx,
        ))
    }

    /// Builds a watcher whose callback broadcasts each batch of changes to the
    /// worktree's subscribers, pruning any that have disconnected. When a
    /// batch prunes the subscriber list to empty, the watcher also removes
    /// its own entry from `file_watchers` — otherwise a worktree that is
    /// never explicitly torn down via [`Self::kill_for_cwd`] (its tab closed
    /// without the worktree itself being deleted) would keep its recursive
    /// OS-level watch (an inotify watch group on Linux, a limited per-user
    /// kernel resource) running for the rest of the server's life.
    fn start_file_watcher(
        worktree_id: &str,
        root: &str,
        subscribers: Arc<Mutex<Vec<SyncSender<EventFrame>>>>,
        file_watchers: Arc<Mutex<HashMap<String, WorktreeFileWatch>>>,
    ) -> Result<WorktreeWatcher, RegistryError> {
        let worktree_id = worktree_id.to_string();
        WorktreeWatcher::new(Path::new(root), move |changes| {
            let Ok(mut subscribers) = subscribers.lock() else {
                return;
            };
            let mut dropped_invalidations = 0;
            for change in changes {
                let Ok(payload) = serde_json::to_value(&change) else {
                    continue;
                };
                let event = EventFrame::Delta {
                    subscription: ProtocolEventKind::FileChanged,
                    payload: serde_json::json!({
                        "worktreeId": worktree_id,
                        "change": payload,
                    }),
                };
                subscribers.retain(|tx| match tx.try_send(event.clone()) {
                    Ok(()) => true,
                    Err(TrySendError::Full(_)) => {
                        dropped_invalidations += 1;
                        true
                    }
                    Err(TrySendError::Disconnected(_)) => false,
                });
            }
            if dropped_invalidations > 0 {
                eprintln!(
                    "worktree {worktree_id} dropped {dropped_invalidations} redundant file invalidation(s) for slow subscribers"
                );
            }
            if subscribers.is_empty() {
                let file_watchers = Arc::clone(&file_watchers);
                let worktree_id = worktree_id.clone();
                // Tear the watcher down from a fresh thread rather than here:
                // this closure runs on the debouncer's own background thread,
                // and dropping the `WorktreeWatcher` (which owns that
                // debouncer) from inside its own callback risks the drop
                // trying to join a thread that is, transitively, itself.
                thread::spawn(move || {
                    if let Ok(mut watchers) = file_watchers.lock() {
                        // Re-check under the lock: a concurrent
                        // `subscribe_files` call may have added a new
                        // subscriber between when the callback saw the list
                        // empty and now, so only remove if it is still empty.
                        let still_empty = watchers
                            .get(&worktree_id)
                            .and_then(|w| w.subscribers.lock().ok())
                            .is_none_or(|subs| subs.is_empty());
                        if still_empty {
                            watchers.remove(&worktree_id);
                        }
                    }
                });
            }
        })
        .map_err(|err| RegistryError::Watcher(err.to_string()))
    }

    /// Removes any filesystem watcher rooted at `path` or a descendant of it.
    /// Called alongside session teardown in [`Self::kill_for_cwd`] so a
    /// deleted worktree's watch doesn't outlive the directory it watches even
    /// when no further filesystem events ever arrive to trigger the reactive
    /// cleanup in [`Self::start_file_watcher`].
    fn remove_file_watchers_for_cwd(&self, path: &str) {
        if let Ok(mut watchers) = self.file_watchers.lock() {
            watchers.retain(|_, watch| {
                watch.root != path && !watch.root.starts_with(format!("{path}/").as_str())
            });
        }
    }

    /// The agent most recently reporting from `tab_id`, if any.
    pub fn agent_for_tab(&self, tab_id: &str) -> Option<String> {
        self.agent_statuses
            .lock()
            .ok()?
            .keys()
            .find_map(|(_, tab, agent)| (tab == tab_id).then(|| agent.clone()))
    }

    /// Drops every agent status and chat message recorded for `tab_id`, and
    /// broadcasts a `cleared` event for each dropped status so live subscribers
    /// (paired phones, `pragma-cli agent verify`) stop showing a stale
    /// `running`/`done`/`attention` once the session is gone. Called when the
    /// hosting session is killed ([`Self::kill`], [`Self::kill_for_cwd`]) or
    /// exits on its own ([`Self::remove_exited`]): a killed agent's own hooks
    /// cannot run (SIGKILL), so without the broadcast the status sticks
    /// forever; a graceful exit that already reported `cleared`/`done` just
    /// gets a harmless duplicate.
    pub fn clear_agents_for_tab(&self, tab_id: &str) {
        let mut removed: Vec<(String, String, String)> = Vec::new();
        if let Ok(mut statuses) = self.agent_statuses.lock() {
            statuses.retain(|(worktree_id, status_tab_id, agent), _| {
                if status_tab_id == tab_id {
                    removed.push((worktree_id.clone(), status_tab_id.clone(), agent.clone()));
                    false
                } else {
                    true
                }
            });
        }
        if let Ok(mut messages) = self.recent_agent_messages.lock() {
            messages.retain(|(_, message_tab_id, _), _| message_tab_id != tab_id);
        }
        for (worktree_id, removed_tab_id, agent) in removed {
            self.broadcast_agent(&agent_event(&AgentReportPayload {
                agent,
                worktree_id,
                tab_id: removed_tab_id,
                status: Some(AgentStatus::Cleared),
                session_name: None,
                attention_kind: None,
                command: None,
                question: None,
                options: vec![],
                questions: vec![],
                request_id: None,
                harness_session_id: None,
                agent_run_id: None,
                clear_harness_session_id: None,
            }));
        }
    }

    /// Downgrades a tab's resolved (`done`) agent statuses to `cleared` once the
    /// user has viewed the tab, so the server stops replaying the green dot on
    /// the next subscriber reconnect while the session itself stays listed as
    /// idle. `running`/`attention` are kept — they persist until the agent
    /// itself moves on. Unlike a `cleared` report this does **not** broadcast: the
    /// viewing client has already dropped the green dot locally, so the sole
    /// purpose here is to keep a *seen* `done` out of future snapshots.
    pub fn mark_agents_seen_for_tab(&self, tab_id: &str) {
        if let Ok(mut statuses) = self.agent_statuses.lock() {
            for ((_, status_tab_id, _), payload) in statuses.iter_mut() {
                if status_tab_id == tab_id && matches!(payload.status, Some(AgentStatus::Done)) {
                    payload.status = Some(AgentStatus::Cleared);
                }
            }
        }
    }

    pub(crate) fn session(&self, session_id: &str) -> Result<Arc<Session>, RegistryError> {
        self.sessions
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .get(session_id)
            .cloned()
            .ok_or_else(|| RegistryError::NotFound(session_id.to_string()))
    }

    /// Makes this desktop connection the active controller, retaining earlier
    /// connections as standbys. Requests waiting on the previous active
    /// controller fail rather than being replayed on another app instance.
    pub fn register_controller(&self, writer: ControllerWriter) -> Result<(), RegistryError> {
        let mut controllers = self
            .controllers
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?;
        if !controllers.is_empty() {
            self.fail_pending();
        }
        controllers.push(writer);
        Ok(())
    }

    /// Returns a clone of the controller writer, or `None` when no app is
    /// registered. The CLI fails fast with a "Pragma is not running" error in
    /// that case.
    pub fn controller_writer(&self) -> Result<Option<ControllerWriter>, RegistryError> {
        Ok(self
            .controllers
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .last()
            .map(Arc::clone))
    }

    /// Inserts a pending control waiter keyed by `request_id`. A
    /// [`Registry::route_control_result`] call with the same id will deliver the
    /// reply to the returned receiver.
    pub fn pending_control(
        &self,
        request_id: String,
    ) -> Result<Receiver<ControlResult>, RegistryError> {
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| RegistryError::LockPoisoned)?
            .insert(request_id, tx);
        Ok(rx)
    }

    /// Routes a controller reply to the waiting CLI waiter by `request_id`.
    /// No-op when the waiter has already dropped (timed out / disconnected).
    pub fn route_control_result(&self, request_id: &str, result: ControlResult) {
        if let Ok(mut pending) = self.pending.lock() {
            if let Some(sender) = pending.remove(request_id) {
                let _ = sender.send(result);
            }
        }
    }

    /// Fails every in-flight pending request with an error message — used when
    /// the controller drops or the server shuts down so the CLI never hangs.
    fn fail_pending(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            let waiters = std::mem::take(&mut *pending);
            for (_id, sender) in waiters {
                let _ = sender.send(ControlResult {
                    ok: false,
                    payload: None,
                    error: Some("controller disconnected; request aborted".to_string()),
                });
            }
        }
    }

    /// Removes only the disconnected connection. If it was active, fail its
    /// pending requests and resume the newest desktop connection still alive.
    pub fn clear_controller(&self, writer: &ControllerWriter) {
        if let Ok(mut controllers) = self.controllers.lock() {
            let was_active = controllers
                .last()
                .is_some_and(|active| Arc::ptr_eq(active, writer));
            controllers.retain(|connected| !Arc::ptr_eq(connected, writer));
            if was_active {
                self.fail_pending();
            }
        }
    }

    /// Cancels a pending request when its CLI connection drops before the
    /// reply arrives, so the server does not hold a dangling waiter.
    pub fn cancel_pending(&self, request_id: &str) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(request_id);
        }
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.sessions
            .lock()
            .is_ok_and(|sessions| sessions.is_empty())
    }

    #[cfg(test)]
    fn file_watcher_count(&self) -> usize {
        self.file_watchers
            .lock()
            .map_or(0, |watchers| watchers.len())
    }

    fn broadcast_agent(&self, event: &EventFrame) {
        if let Ok(mut subscribers) = self.agent_subscribers.lock() {
            subscribers.retain(|tx| tx.send(event.clone()).is_ok());
        }
    }
}

/// Keeps agent identity and default titles authoritative on the host when the
/// desktop republishes its legacy local tab rows.
fn preserve_daemon_tab_metadata(current: &WorkspaceSnapshot, incoming: &mut WorkspaceSnapshot) {
    for tab in &mut incoming.tabs {
        let Some(existing) = current.tabs.iter().find(|existing| existing.id == tab.id) else {
            continue;
        };
        if existing.agent_id.is_some() {
            tab.agent_id = existing.agent_id.clone();
            if !tab.user_renamed {
                tab.title = existing.title.clone();
            }
        }
    }
}

/// Maps an agent's runtime status onto the fanout member status it implies.
/// `cleared` means idle-but-live, which says nothing about the attempt's
/// progress, so it moves nothing.
fn fanout_member_status(status: AgentStatus) -> Option<pragma_constants::FanoutMemberStatus> {
    use pragma_constants::FanoutMemberStatus;
    match status {
        AgentStatus::Running => Some(FanoutMemberStatus::Running),
        AgentStatus::Attention => Some(FanoutMemberStatus::Attention),
        AgentStatus::Done => Some(FanoutMemberStatus::Done),
        AgentStatus::Cleared => None,
    }
}

fn agent_event(payload: &AgentReportPayload) -> EventFrame {
    EventFrame::Agent {
        worktree_id: payload.worktree_id.clone(),
        tab_id: payload.tab_id.clone(),
        agent: payload.agent.clone(),
        status: payload.status,
        session_name: payload.session_name.clone(),
        harness_session_id: payload.harness_session_id.clone(),
        agent_run_id: payload.agent_run_id.clone(),
        clear_harness_session_id: payload.clear_harness_session_id,
        attention_kind: payload.attention_kind,
        command: payload.command.clone(),
        question: payload.question.clone(),
        // typify models optional schema arrays as `Vec` (default empty); the
        // wire event keeps `Option` so absent options stay omitted on the wire.
        options: if payload.options.is_empty() {
            None
        } else {
            Some(payload.options.clone())
        },
        questions: if payload.questions.is_empty() {
            None
        } else {
            Some(payload.questions.clone())
        },
        request_id: payload.request_id.clone(),
    }
}

#[cfg(test)]
impl Default for Registry {
    fn default() -> Self {
        let root = std::env::temp_dir().join(format!("pragma-server-test-{}", std::process::id()));
        Self::new(
            pragma_platform::ipc::socket_path_in(&root),
            root,
            PathBuf::new(),
        )
    }
}

/// How long a viewport lease lives without renewal.
fn lease_ttl() -> Duration {
    Duration::from_millis(u64::try_from(CONSTANTS.terminal_viewport.lease_ms).unwrap_or(0))
}

/// The next order index for a worktree's tabs in a snapshot.
fn next_order_index(snapshot: &WorkspaceSnapshot, worktree_id: &str) -> i64 {
    snapshot
        .tabs
        .iter()
        .filter(|tab| tab.worktree_id == worktree_id)
        .map(|tab| tab.order_index)
        .max()
        .map_or(0, |max| max + 1)
}

/// The title of one of a script run's terminals.
fn script_tab_title(name: &str, index: usize, total: usize) -> String {
    if total <= 1 {
        return name.to_string();
    }
    format!("{name} {}/{total}", index + 1)
}

/// Reads a required string field from an RPC payload.
fn required_field(payload: &serde_json::Value, key: &str) -> Result<String, AiError> {
    payload
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| AiError::InvalidRequest(format!("{key} is required")))
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc::RecvTimeoutError;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use pragma_constants::{NewWorktreeSpec, Project, Tab, TabKind, Worktree};
    use pragma_protocol::{
        AgentAnswer, AgentDecision, AgentInput, AgentInterrupt, AgentMessage, AgentReportPayload,
        AgentStatus, ControlResult, EventFrame, WorkspaceSnapshot,
    };
    use tempfile::tempdir;

    use super::{RecentAgentAnswer, RecentAgentDecision, Registry, AGENT_DECISION_REPLAY_WINDOW};

    /// A registry rooted in its own private directory, so persistence tests do
    /// not bleed state through the process-wide `Default` directory.
    fn registry_in(dir: &std::path::Path) -> Registry {
        Registry::new(
            dir.join("daemon.sock"),
            dir.to_path_buf(),
            std::path::PathBuf::new(),
        )
    }

    fn snapshot_with_project(project_path: &str) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            projects: vec![Project {
                id: "project-1".to_string(),
                name: "sandbox".to_string(),
                path: project_path.to_string(),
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
                path: project_path.to_string(),
                is_main: true,
                hidden: false,
                created_at: "2026-01-01 00:00:00".to_string(),
            }],
            tabs: vec![],
        }
    }

    fn snapshot_with_agent_tab(project_path: &str) -> WorkspaceSnapshot {
        let mut snapshot = snapshot_with_project(project_path);
        snapshot.tabs.push(Tab {
            fanout_id: None,
            fanout_member_id: None,
            id: "tab-1".to_string(),
            project_id: "project-1".to_string(),
            worktree_id: "worktree-main".to_string(),
            kind: TabKind::Terminal,
            title: Some("Shell".to_string()),
            url: None,
            file_path: None,
            whiteboard_id: None,
            diff_side: None,
            diff_commit: None,
            pr_number: None,
            plugin_id: None,
            plugin_view_id: None,
            plugin_payload: None,
            plugin_dedupe_key: None,
            agent_id: None,
            user_renamed: false,
            order_index: 0,
            shell: None,
            created_at: "2026-01-01 00:00:00".to_string(),
        });
        snapshot
    }

    #[test]
    fn published_workspace_snapshot_survives_a_server_restart() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        registry.publish_workspace(snapshot_with_project("/tmp/sandbox"));
        drop(registry);

        let reloaded = registry_in(dir.path());
        let (snapshot, _rx) = reloaded.subscribe_workspace().expect("subscribe");
        let payload = match snapshot.first() {
            Some(EventFrame::Snapshot { payload, .. }) => payload.clone(),
            other => panic!("expected snapshot frame, got {other:?}"),
        };
        assert_eq!(payload["projects"][0]["id"], "project-1");
        assert_eq!(payload["worktrees"][0]["id"], "worktree-main");
    }

    #[test]
    fn tab_agent_metadata_survives_desktop_republish_and_server_restart() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        let snapshot = snapshot_with_agent_tab("/tmp/sandbox");
        let tab = snapshot.tabs[0].clone();
        registry.publish_workspace(snapshot);
        registry
            .set_tab_agent(tab, "pragma.codex", "Codex")
            .expect("agent metadata should persist");

        // The desktop's legacy SQLite row still has no agent id. Its next full
        // publish must not clobber daemon-owned metadata.
        registry.publish_workspace(snapshot_with_agent_tab("/tmp/sandbox"));
        let metadata = registry
            .tab_agent_metadata(&["tab-1".to_string()])
            .expect("metadata should load");
        assert_eq!(metadata[0].agent_id, "pragma.codex");
        assert_eq!(metadata[0].title.as_deref(), Some("Codex"));

        drop(registry);
        let reloaded = registry_in(dir.path());
        let metadata = reloaded
            .tab_agent_metadata(&["tab-1".to_string()])
            .expect("metadata should survive restart");
        assert_eq!(metadata[0].agent_id, "pragma.codex");
    }

    /// A watcher is wanted for a tab that names an agent *and* still has a live
    /// PTY. The snapshot alone is not enough: it outlives sessions (a closed app
    /// republishes stale tabs), and a watcher for a dead session would type into
    /// nothing.
    #[test]
    fn desired_watchers_pair_live_sessions_with_agent_tabs() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        let snapshot = snapshot_with_agent_tab("/tmp/sandbox");
        let tab = snapshot.tabs[0].clone();
        registry.publish_workspace(snapshot);

        // An agent tab whose session never started (or already exited).
        registry
            .set_tab_agent(tab, "pragma.codex", "Codex")
            .expect("agent metadata should persist");
        assert_eq!(
            registry.desired_watchers(),
            [] as [crate::watchers::DesiredWatcher; 0]
        );

        registry
            .spawn(
                "tab-1".to_string(),
                "worktree-main".to_string(),
                dir.path().to_string_lossy().to_string(),
                80,
                24,
                None,
            )
            .expect("session should spawn");
        let desired = registry.desired_watchers();
        assert_eq!(desired.len(), 1);
        assert_eq!(desired[0].tab_id, "tab-1");
        assert_eq!(desired[0].worktree_id, "worktree-main");
        assert_eq!(desired[0].agent_id, "pragma.codex");

        // A plain terminal in the same worktree is not an agent session.
        registry
            .spawn(
                "tab-2".to_string(),
                "worktree-main".to_string(),
                dir.path().to_string_lossy().to_string(),
                80,
                24,
                None,
            )
            .expect("session should spawn");
        assert_eq!(registry.desired_watchers().len(), 1);
    }

    #[test]
    fn desired_watchers_use_unique_runtime_reports_for_plain_terminal_tabs() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        registry.publish_workspace(snapshot_with_agent_tab("/tmp/sandbox"));
        registry
            .spawn(
                "tab-1".to_string(),
                "worktree-main".to_string(),
                dir.path().to_string_lossy().to_string(),
                80,
                24,
                None,
            )
            .expect("session should spawn");
        let mut payload = agent_payload(AgentStatus::Cleared);
        payload.agent = "claude-code".to_string();
        payload.worktree_id = "worktree-main".to_string();
        registry.report_agent(payload).expect("report should store");

        let desired = registry.desired_watchers();

        assert_eq!(desired.len(), 1);
        assert_eq!(desired[0].agent_id, "claude-code");
    }

    #[test]
    fn tab_agent_metadata_upserts_before_the_first_workspace_publish() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        let mut snapshot = snapshot_with_agent_tab("/tmp/sandbox");
        let tab = snapshot.tabs.remove(0);

        registry
            .set_tab_agent(tab, "pragma.codex", "Codex")
            .expect("agent metadata should create an initial snapshot");

        let metadata = registry
            .tab_agent_metadata(&["tab-1".to_string()])
            .expect("metadata should load");
        assert_eq!(metadata[0].agent_id, "pragma.codex");
        assert_eq!(metadata[0].title.as_deref(), Some("Codex"));
    }

    #[test]
    fn headless_new_worktree_creates_a_git_checkout_and_mirrors_it() {
        let repo = tempdir().expect("repo dir");
        let run = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(repo.path())
                .args(args)
                .output()
                .expect("git runs");
            assert!(
                output.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        std::fs::write(repo.path().join("README.md"), "hello").expect("write file");
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);

        let server_dir = tempdir().expect("server dir");
        let registry = registry_in(server_dir.path());
        let project_path = repo.path().to_string_lossy().into_owned();
        registry.publish_workspace(snapshot_with_project(&project_path));

        let (worktree_id, path) = registry
            .create_worktree_headless(
                "project-1",
                &NewWorktreeSpec {
                    parent_worktree_id: "worktree-main".to_string(),
                    branch: "from-mobile".to_string(),
                    title: Some("From mobile".to_string()),
                },
            )
            .expect("headless worktree creation");

        assert!(
            std::path::Path::new(&path).join(".git").exists(),
            "git checkout should exist at {path}"
        );
        assert!(path.ends_with(&worktree_id), "path is named by worktree id");

        // The mirrored snapshot gained the worktree and persisted it for the
        // next server process.
        let reloaded = registry_in(server_dir.path());
        let (snapshot, _rx) = reloaded.subscribe_workspace().expect("subscribe");
        let payload = match snapshot.first() {
            Some(EventFrame::Snapshot { payload, .. }) => payload.clone(),
            other => panic!("expected snapshot frame, got {other:?}"),
        };
        let worktrees = payload["worktrees"].as_array().expect("worktrees array");
        let adopted = worktrees
            .iter()
            .find(|worktree| worktree["id"] == worktree_id.as_str())
            .expect("new worktree mirrored");
        assert_eq!(adopted["branch"], "from-mobile");
        assert_eq!(adopted["title"], "From mobile");
        assert_eq!(adopted["parentId"], "worktree-main");
    }

    #[test]
    fn headless_new_worktree_requires_a_known_parent() {
        let server_dir = tempdir().expect("server dir");
        let registry = registry_in(server_dir.path());
        registry.publish_workspace(snapshot_with_project("/tmp/sandbox"));
        let error = registry
            .create_worktree_headless(
                "project-1",
                &NewWorktreeSpec {
                    parent_worktree_id: "missing".to_string(),
                    branch: "branch".to_string(),
                    title: None,
                },
            )
            .expect_err("unknown parent must fail");
        assert!(error.contains("parent worktree"), "got: {error}");
    }

    fn agent_payload(status: AgentStatus) -> AgentReportPayload {
        AgentReportPayload {
            agent: "opencode".to_string(),
            worktree_id: "worktree-1".to_string(),
            tab_id: "tab-1".to_string(),
            status: Some(status),
            session_name: None,
            attention_kind: None,
            command: None,
            question: None,
            options: vec![],
            questions: vec![],
            request_id: None,
            harness_session_id: None,
            agent_run_id: None,
            clear_harness_session_id: None,
        }
    }

    #[test]
    fn agent_messages_replay_to_late_subscribers_and_drop_with_the_tab() {
        let registry = Registry::default();
        let message: AgentMessage = serde_json::from_value(serde_json::json!({
            "agent": "claude-code",
            "worktreeId": "worktree-1",
            "tabId": "tab-1",
            "id": "msg-1",
            "role": "assistant",
            "text": "All done.",
            "subAgentsActive": 0,
            "ts": 1,
        }))
        .expect("valid message");
        registry.report_agent_message(message);

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");
        assert!(
            snapshot.iter().any(|event| matches!(
                event,
                EventFrame::AgentMessage { message } if message.text.as_deref() == Some("All done.")
            )),
            "late subscribers should see the buffered chat message"
        );

        registry.clear_agents_for_tab("tab-1");
        let (after, _rx) = registry.subscribe_agents().expect("subscribe");
        assert!(
            !after
                .iter()
                .any(|event| matches!(event, EventFrame::AgentMessage { .. })),
            "closing the tab drops its chat history"
        );
    }

    fn agent_decision(request_id: &str) -> AgentDecision {
        AgentDecision {
            agent: "opencode".to_string(),
            worktree_id: "worktree-1".to_string(),
            tab_id: "tab-1".to_string(),
            request_id: request_id.to_string(),
            approved: true,
        }
    }

    #[test]
    fn cleared_report_stores_an_idle_status() {
        let registry = Registry::default();
        registry
            .report_agent(agent_payload(AgentStatus::Running))
            .expect("running report should store");
        let (before, _rx) = registry.subscribe_agents().expect("subscribe");
        assert_eq!(before.len(), 1, "running status should be in the snapshot");

        registry
            .report_agent(agent_payload(AgentStatus::Cleared))
            .expect("cleared report should store");
        let (after, _rx) = registry.subscribe_agents().expect("subscribe");
        assert!(
            matches!(
                after.as_slice(),
                [EventFrame::Agent {
                    status: Some(AgentStatus::Cleared),
                    ..
                }]
            ),
            "cleared keeps the session listed as idle so late subscribers see it exists"
        );
    }

    #[test]
    fn session_name_report_preserves_status_and_carries_forward() {
        let registry = Registry::default();
        registry
            .report_agent(agent_payload(AgentStatus::Running))
            .expect("running report should store");

        // A status-less session-name rename must not disturb the stored status.
        let mut rename = agent_payload(AgentStatus::Running);
        rename.status = None;
        rename.session_name = Some("Fix flaky tests".to_string());
        registry.report_agent(rename).expect("rename should store");
        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");
        assert!(
            matches!(
                snapshot.as_slice(),
                [EventFrame::Agent {
                    status: Some(AgentStatus::Running),
                    session_name: Some(name),
                    ..
                }] if name == "Fix flaky tests"
            ),
            "rename keeps the running status and stores the name"
        );

        // A later status report without a name keeps the last reported name.
        registry
            .report_agent(agent_payload(AgentStatus::Done))
            .expect("done report should store");
        let (after, _rx) = registry.subscribe_agents().expect("subscribe");
        assert!(
            matches!(
                after.as_slice(),
                [EventFrame::Agent {
                    status: Some(AgentStatus::Done),
                    session_name: Some(name),
                    ..
                }] if name == "Fix flaky tests"
            ),
            "status change carries the session name forward"
        );
    }

    #[test]
    fn agent_status_subscription_replays_and_updates_full_statuses() {
        let registry = Registry::default();
        registry
            .report_agent(agent_payload(AgentStatus::Running))
            .expect("running report should store");

        let (snapshot, rx) = registry
            .subscribe_agent_status()
            .expect("agent status subscription should start");
        assert!(matches!(
            snapshot.as_slice(),
            [EventFrame::Snapshot { payload, .. }] if payload.as_array().is_some_and(|items| items.len() == 1)
        ));

        registry
            .report_agent(agent_payload(AgentStatus::Cleared))
            .expect("cleared report should publish");
        let update = rx.recv().expect("status update should reach subscriber");
        assert!(matches!(
            update,
            EventFrame::Delta { payload, .. }
                if payload.as_array().is_some_and(|items| {
                    items.len() == 1 && items[0]["status"] == "cleared"
                })
        ));
    }

    #[test]
    fn clearing_a_tab_broadcasts_cleared_so_live_subscribers_settle() {
        let registry = Registry::default();
        let (_snapshot, rx) = registry.subscribe_agents().expect("subscribe");
        registry
            .report_agent(AgentReportPayload {
                agent: "claude-code".to_string(),
                worktree_id: "worktree-1".to_string(),
                tab_id: "tab-1".to_string(),
                status: Some(AgentStatus::Running),
                session_name: None,
                attention_kind: None,
                command: None,
                question: None,
                options: vec![],
                questions: vec![],
                request_id: None,
                harness_session_id: None,
                agent_run_id: None,
                clear_harness_session_id: None,
            })
            .expect("report agent");

        registry.clear_agents_for_tab("tab-1");

        let mut saw_cleared = false;
        while let Ok(event) = rx.recv_timeout(Duration::from_secs(1)) {
            if let EventFrame::Agent {
                worktree_id,
                tab_id,
                agent,
                status: Some(AgentStatus::Cleared),
                ..
            } = event
            {
                assert_eq!(worktree_id, "worktree-1");
                assert_eq!(tab_id, "tab-1");
                assert_eq!(agent, "claude-code");
                saw_cleared = true;
                break;
            }
        }
        assert!(
            saw_cleared,
            "expected a cleared broadcast for the removed tab"
        );
        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");
        assert!(
            snapshot.is_empty(),
            "cleared status should not linger in the snapshot"
        );
    }

    #[test]
    fn report_agent_decision_fans_out_to_subscribers() {
        let registry = Registry::default();
        let (_snapshot, rx) = registry.subscribe_agents().expect("subscribe");
        registry.report_agent_decision(agent_decision("req-1"));
        match rx.recv().expect("decision event") {
            EventFrame::AgentDecision { decision } => {
                assert_eq!(decision.request_id, "req-1");
                assert!(decision.approved);
            }
            other => panic!("expected decision event, got {other:?}"),
        }
    }

    #[test]
    fn report_agent_decision_replays_to_late_subscribers() {
        let registry = Registry::default();
        registry.report_agent_decision(agent_decision("req-1"));

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");

        assert!(snapshot.iter().any(|event| matches!(
            event,
            EventFrame::AgentDecision { decision } if decision.request_id == "req-1"
        )));
    }

    #[test]
    fn subscribe_agents_prunes_expired_agent_decisions() {
        let registry = Registry::default();
        registry
            .recent_agent_decisions
            .lock()
            .expect("recent decisions")
            .push(RecentAgentDecision {
                decision: agent_decision("old-req"),
                recorded_at: Instant::now()
                    .checked_sub(AGENT_DECISION_REPLAY_WINDOW * 2)
                    .expect("test clock underflow"),
            });

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");

        assert!(snapshot.iter().all(|event| !matches!(
            event,
            EventFrame::AgentDecision { decision } if decision.request_id == "old-req"
        )));
    }

    fn agent_answer(request_id: &str) -> AgentAnswer {
        AgentAnswer {
            agent: "opencode".to_string(),
            worktree_id: "worktree-1".to_string(),
            tab_id: "tab-1".to_string(),
            request_id: request_id.to_string(),
            answer: Some("option B".to_string()),
            dismissed: false,
        }
    }

    #[test]
    fn report_agent_answer_fans_out_to_subscribers() {
        let registry = Registry::default();
        let (_snapshot, rx) = registry.subscribe_agents().expect("subscribe");
        registry.report_agent_answer(agent_answer("req-1"));
        match rx.recv().expect("answer event") {
            EventFrame::AgentAnswer { answer } => {
                assert_eq!(answer.request_id, "req-1");
                assert_eq!(answer.answer.as_deref(), Some("option B"));
            }
            other => panic!("expected answer event, got {other:?}"),
        }
    }

    #[test]
    fn report_agent_input_fans_out_to_subscribers() {
        let registry = Registry::default();
        let (_snapshot, rx) = registry.subscribe_agents().expect("subscribe");
        registry.report_agent_input(AgentInput {
            agent: "opencode".to_string(),
            worktree_id: "wt-1".to_string(),
            tab_id: "tab-1".to_string(),
            text: "focus on the tests".to_string(),
            request_id: None,
        });
        match rx.recv().expect("input event") {
            EventFrame::AgentInput { input } => {
                assert_eq!(input.agent, "opencode");
                assert_eq!(input.text, "focus on the tests");
            }
            other => panic!("expected input event, got {other:?}"),
        }
    }

    #[test]
    fn report_agent_input_fans_out_without_a_controller() {
        let (registry, session_id, _dir) = spawn_session();
        let (_snapshot, agent_rx) = registry.subscribe_agents().expect("subscribe");

        registry.report_agent_input(AgentInput {
            agent: "opencode".to_string(),
            worktree_id: "worktree-1".to_string(),
            tab_id: session_id.clone(),
            text: "printf __HEADLESS_REPLY__".to_string(),
            request_id: None,
        });

        match agent_rx.recv().expect("input event") {
            EventFrame::AgentInput { input } => {
                assert_eq!(input.tab_id, session_id);
                assert_eq!(input.text, "printf __HEADLESS_REPLY__");
            }
            other => panic!("expected input event, got {other:?}"),
        }
    }

    #[test]
    fn report_agent_interrupt_fans_out_to_subscribers() {
        let registry = Registry::default();
        let (_snapshot, rx) = registry.subscribe_agents().expect("subscribe");
        registry.report_agent_interrupt(AgentInterrupt {
            agent: "opencode".to_string(),
            worktree_id: "wt-1".to_string(),
            tab_id: "tab-1".to_string(),
            request_id: None,
        });
        match rx.recv().expect("interrupt event") {
            EventFrame::AgentInterrupt { interrupt } => {
                assert_eq!(interrupt.agent, "opencode");
                assert_eq!(interrupt.tab_id, "tab-1");
            }
            other => panic!("expected interrupt event, got {other:?}"),
        }
    }

    #[test]
    fn report_agent_interrupt_is_not_replayed_to_late_subscribers() {
        let registry = Registry::default();
        registry.report_agent_interrupt(AgentInterrupt {
            agent: "opencode".to_string(),
            worktree_id: "wt-1".to_string(),
            tab_id: "tab-1".to_string(),
            request_id: None,
        });

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");

        assert!(!snapshot
            .iter()
            .any(|event| matches!(event, EventFrame::AgentInterrupt { .. })));
    }

    #[test]
    fn report_agent_input_is_not_replayed_to_late_subscribers() {
        let registry = Registry::default();
        registry.report_agent_input(AgentInput {
            agent: "opencode".to_string(),
            worktree_id: "wt-1".to_string(),
            tab_id: "tab-1".to_string(),
            text: "too late".to_string(),
            request_id: None,
        });

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");

        assert!(!snapshot
            .iter()
            .any(|event| matches!(event, EventFrame::AgentInput { .. })));
    }

    #[test]
    fn report_agent_answer_replays_to_late_subscribers() {
        let registry = Registry::default();
        registry.report_agent_answer(agent_answer("req-1"));

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");

        assert!(snapshot.iter().any(|event| matches!(
            event,
            EventFrame::AgentAnswer { answer } if answer.request_id == "req-1"
        )));
    }

    #[test]
    fn subscribe_agents_prunes_expired_agent_answers() {
        let registry = Registry::default();
        registry
            .recent_agent_answers
            .lock()
            .expect("recent answers")
            .push(RecentAgentAnswer {
                answer: agent_answer("old-req"),
                recorded_at: Instant::now()
                    .checked_sub(AGENT_DECISION_REPLAY_WINDOW * 2)
                    .expect("test clock underflow"),
            });

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");

        assert!(snapshot.iter().all(|event| !matches!(
            event,
            EventFrame::AgentAnswer { answer } if answer.request_id == "old-req"
        )));
    }

    #[test]
    fn mark_seen_downgrades_only_done_statuses_for_the_tab() {
        let registry = Registry::default();
        let payload = |tab: &str, agent: &str, status| AgentReportPayload {
            agent: agent.to_string(),
            worktree_id: "worktree-1".to_string(),
            tab_id: tab.to_string(),
            status: Some(status),
            session_name: None,
            attention_kind: None,
            command: None,
            question: None,
            options: vec![],
            questions: vec![],
            request_id: None,
            harness_session_id: None,
            agent_run_id: None,
            clear_harness_session_id: None,
        };
        registry
            .report_agent(payload("tab-1", "opencode", AgentStatus::Done))
            .expect("done report should store");
        registry
            .report_agent(payload("tab-1", "codex", AgentStatus::Running))
            .expect("running report should store");
        registry
            .report_agent(payload("tab-2", "opencode", AgentStatus::Done))
            .expect("other tab done should store");

        registry.mark_agents_seen_for_tab("tab-1");

        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");
        let mut remaining: Vec<(String, AgentStatus)> = snapshot
            .into_iter()
            .filter_map(|event| match event {
                pragma_protocol::EventFrame::Agent { tab_id, status, .. } => {
                    status.map(|status| (tab_id, status))
                }
                _ => None,
            })
            .collect();
        remaining.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(format!("{:?}", a.1).cmp(&format!("{:?}", b.1)))
        });
        assert_eq!(
            remaining,
            vec![
                ("tab-1".to_string(), AgentStatus::Cleared),
                ("tab-1".to_string(), AgentStatus::Running),
                ("tab-2".to_string(), AgentStatus::Done),
            ],
            "only tab-1's done downgrades to idle; its running and other tabs survive"
        );
    }

    /// Spawns a fresh PTY session in a real temp directory and returns the
    /// registry, the session id, and the tempdir (so its cwd stays alive for
    /// the duration of the test).
    fn spawn_session() -> (Registry, String, tempfile::TempDir) {
        let dir = tempdir().expect("tempdir");
        // Some shells refuse to start outside a real directory; tempdir gives
        // us one but it has to be a directory the kernel accepts.
        let _ = Command::new("true").output();
        let registry = Registry::default();
        let id = "session-1".to_string();
        let cwd = dir.path().to_string_lossy().into_owned();
        let (_scrollback, _rx) = registry
            .spawn(id.clone(), "worktree-1".to_string(), cwd, 80, 24, None)
            .expect("session should spawn");
        (registry, id, dir)
    }

    /// Regression test: a size-less attach (a plugin watcher tailing output)
    /// must not resize the PTY out from under the interactive client — the
    /// old behavior shrank a fitted terminal back to a hardcoded 80x24.
    #[test]
    fn attach_without_size_leaves_the_pty_grid_alone() {
        let (registry, id, _dir) = spawn_session();
        registry
            .resize(&id, 120, 40)
            .expect("interactive client resize");

        let (_scrollback, rx) = registry.attach(&id, None, None).expect("observer attach");
        // `stty` is POSIX-only; the platform default shell on Windows is
        // PowerShell, which has no such command but prints an unassigned
        // expression's result the same way a shell echoes a command's output.
        #[cfg(unix)]
        let query = "stty size\r";
        #[cfg(windows)]
        let query = "\"$($Host.UI.RawUI.WindowSize.Height) $($Host.UI.RawUI.WindowSize.Width)\"\r";
        let mut output = String::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut next_query = Instant::now();
        while Instant::now() < deadline {
            if Instant::now() >= next_query {
                registry.write(&id, query).expect("write");
                // ConPTY may consume input while PowerShell is still painting
                // its initial prompt after the resize. Keep probing rather
                // than making shell startup timing part of this assertion.
                next_query = Instant::now() + Duration::from_millis(500);
            }
            // Drain every frame that is already queued before waiting again.
            // The subscriber channel is bounded and a full one is dropped as
            // stalled, so taking one frame per 200ms wait loses the stream
            // outright when the shell repaints in a burst (PowerShell does,
            // right after the resize above).
            let frame = match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(frame) => Some(frame),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("output subscriber was dropped; output so far was: {output:?}")
                }
            };
            for frame in frame
                .into_iter()
                .chain(std::iter::from_fn(|| rx.try_recv().ok()))
            {
                if let EventFrame::Output { data, .. } = frame {
                    output.push_str(&String::from_utf8_lossy(&data));
                }
            }
            if output.contains("40 120") {
                return;
            }
        }
        panic!("expected shell to report 40 120 (rows cols); output was: {output:?}");
    }

    #[test]
    fn kill_for_cwd_terminates_matching_sessions_and_leaves_others() {
        let (registry, id, dir) = spawn_session();
        let cwd = dir.path().to_string_lossy().into_owned();
        let killed = registry.kill_for_cwd(&cwd).expect("kill should succeed");
        assert_eq!(killed, 1);
        // Subsequent attempts are idempotent — the session is gone.
        let killed_again = registry.kill_for_cwd(&cwd).expect("kill should succeed");
        assert_eq!(killed_again, 0);
        assert!(registry.is_empty(), "registry should be empty after kill");
        let _ = id;
    }

    #[test]
    fn kill_for_cwd_does_not_match_unrelated_paths() {
        let (registry, _id, _dir) = spawn_session();
        let killed = registry
            .kill_for_cwd("/some/other/place")
            .expect("kill should succeed");
        assert_eq!(killed, 0);
        assert!(!registry.is_empty());
    }

    /// Regression test for a filesystem-watcher leak: watchers were only ever
    /// inserted into `file_watchers`, never removed, so a worktree's watch
    /// outlived the worktree itself once it was deleted.
    #[test]
    fn kill_for_cwd_removes_the_matching_file_watcher() {
        let dir = tempdir().expect("tempdir");
        let registry = Registry::default();
        let root = dir.path().to_string_lossy().into_owned();
        let _stream = registry
            .subscribe_files("worktree-1".to_string(), &root)
            .expect("subscribe_files should succeed");
        assert_eq!(registry.file_watcher_count(), 1);

        registry
            .kill_for_cwd(&root)
            .expect("kill_for_cwd should succeed");

        assert_eq!(
            registry.file_watcher_count(),
            0,
            "watcher should be torn down along with its worktree"
        );
    }

    /// Regression test for the same leak in the more common case: a worktree
    /// tab is closed (its subscriber disconnects) without the worktree itself
    /// ever being deleted, so `kill_for_cwd` never runs. The watcher must
    /// still tear itself down reactively once its last subscriber is gone.
    #[test]
    fn watcher_is_torn_down_once_its_last_subscriber_disconnects() {
        let dir = tempdir().expect("tempdir");
        let registry = Registry::default();
        let root = dir.path().to_string_lossy().into_owned();
        let (_scrollback, rx) = registry
            .subscribe_files("worktree-1".to_string(), &root)
            .expect("subscribe_files should succeed");
        drop(rx);

        std::fs::write(dir.path().join("hello.txt"), "hi").expect("write file");

        let mut torn_down = false;
        for _ in 0..100 {
            if registry.file_watcher_count() == 0 {
                torn_down = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(
            torn_down,
            "watcher should be removed once its last subscriber disconnects"
        );
    }

    /// Registers a socketpair writer; tests route replies through the registry.
    fn register_fake_controller(registry: &Registry) -> super::ControllerWriter {
        let (a, _b) =
            pragma_platform::ipc::LocalStream::pair().expect("socketpair for fake controller");
        let writer = Arc::new(Mutex::new(a));
        registry
            .register_controller(Arc::clone(&writer))
            .expect("register controller");
        writer
    }

    #[test]
    fn control_result_routes_back_by_request_id() {
        let registry = Registry::default();
        register_fake_controller(&registry);
        let rx = registry
            .pending_control("req-1".to_string())
            .expect("pending waiter");
        registry.route_control_result(
            "req-1",
            ControlResult {
                ok: true,
                payload: Some(serde_json::json!({ "ok": true })),
                error: None,
            },
        );
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("result routed");
        assert!(result.ok);
        assert_eq!(result.payload, Some(serde_json::json!({ "ok": true })));
    }

    #[test]
    fn control_result_for_unknown_id_is_dropped() {
        let registry = Registry::default();
        register_fake_controller(&registry);
        let _rx = registry
            .pending_control("req-2".to_string())
            .expect("pending waiter");
        // A late/wrong reply is a no-op.
        registry.route_control_result(
            "not-known",
            ControlResult {
                ok: true,
                payload: None,
                error: None,
            },
        );
        // No deadlock / no panic; the pending entry is still there until cancelled.
        registry.cancel_pending("req-2");
    }

    /// Regression test for a session leak: a session whose process exited on
    /// its own (no `Kill` request) used to stay in the registry forever,
    /// leaking its PTY master fd and scrollback. `remove_exited` is what the
    /// server's event forwarder calls on an `Exit` frame to close that gap.
    #[test]
    fn remove_exited_drops_the_session_and_its_agent_status() {
        let (registry, id, _dir) = spawn_session();
        registry
            .report_agent(AgentReportPayload {
                agent: "opencode".to_string(),
                worktree_id: "worktree-1".to_string(),
                tab_id: id.clone(),
                status: Some(AgentStatus::Running),
                session_name: None,
                attention_kind: None,
                command: None,
                question: None,
                options: vec![],
                questions: vec![],
                request_id: None,
                harness_session_id: None,
                agent_run_id: None,
                clear_harness_session_id: None,
            })
            .expect("report agent");

        registry.remove_exited(&id);

        assert!(
            registry.is_empty(),
            "session should be removed once its process exits on its own"
        );
        let (snapshot, _rx) = registry.subscribe_agents().expect("subscribe");
        assert!(
            snapshot.is_empty(),
            "agent status for the exited tab should be cleared too"
        );
    }

    #[test]
    fn detached_session_removes_itself_after_shell_exit() {
        let (registry, id, _dir) = spawn_session();

        registry.write(&id, "exit\r").expect("request shell exit");

        // 20s, not 10s: matches the real-PTY tests in session.rs. A loaded
        // Windows CI runner spawning pwsh.exe under parallel test execution
        // can take several seconds just to start and tear down the shell.
        let deadline = Instant::now() + Duration::from_secs(20);
        while !registry.is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            registry.is_empty(),
            "session should remove itself without an attached event forwarder"
        );
    }

    #[test]
    fn no_controller_is_reported_when_app_offline() {
        let registry = Registry::default();
        let writer = registry.controller_writer().expect("controller_writer");
        assert!(writer.is_none(), "no controller should be registered");
    }

    #[test]
    fn controller_reconnect_replaces_writer() {
        let registry = Registry::default();
        register_fake_controller(&registry);
        // Old waiter from the replaced controller must be failed.
        let rx = registry
            .pending_control("req-old".to_string())
            .expect("pending waiter");
        register_fake_controller(&registry);
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("old waiter failed on replace");
        assert!(!result.ok);
        assert!(result.error.is_some());
        // The new controller is now live.
        assert!(registry
            .controller_writer()
            .expect("controller_writer")
            .is_some());
    }

    #[test]
    fn disconnecting_an_older_controller_keeps_the_active_desktop_connected() {
        let registry = Registry::default();
        let old = register_fake_controller(&registry);
        let active = register_fake_controller(&registry);
        let pending = registry.pending_control("active".into()).unwrap();

        registry.clear_controller(&old);
        // Repeated cleanup of a stale connection must be harmless too.
        registry.clear_controller(&old);

        assert!(Arc::ptr_eq(
            &registry.controller_writer().unwrap().unwrap(),
            &active
        ));
        assert!(crate::computer::ComputerHost::desktop_connected(&registry));
        assert!(matches!(
            pending.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        registry.route_control_result(
            "active",
            ControlResult {
                ok: true,
                payload: None,
                error: None,
            },
        );
        assert!(pending.recv_timeout(Duration::from_secs(1)).unwrap().ok);
    }

    #[test]
    fn disconnecting_the_active_controller_resumes_the_previous_desktop() {
        let registry = Registry::default();
        let original = register_fake_controller(&registry);
        let temporary = register_fake_controller(&registry);
        let pending = registry.pending_control("temporary".into()).unwrap();

        registry.clear_controller(&temporary);

        assert!(Arc::ptr_eq(
            &registry.controller_writer().unwrap().unwrap(),
            &original
        ));
        assert!(crate::computer::ComputerHost::desktop_connected(&registry));
        assert!(!pending.recv_timeout(Duration::from_secs(1)).unwrap().ok);
        registry.clear_controller(&original);
        assert!(!crate::computer::ComputerHost::desktop_connected(&registry));
    }

    /// Opens a real shell in a real directory, the way a phone tap would.
    fn open_terminal(registry: &Registry, dir: &std::path::Path, request_id: &str) -> Tab {
        registry.publish_workspace(snapshot_with_project(&dir.to_string_lossy()));
        registry
            .open_terminal_tab("worktree-main", request_id, None)
            .expect("a worktree with a path opens a terminal")
    }

    #[test]
    fn opening_a_terminal_twice_with_one_request_id_opens_one_shell() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        let first = open_terminal(&registry, dir.path(), "request-1");

        // The retry a flaky tunnel produces, or a double tap.
        let second = registry
            .open_terminal_tab("worktree-main", "request-1", None)
            .expect("a repeated request returns the tab it already made");

        assert_eq!(first.id, second.id);
        assert_eq!(
            registry
                .managed_tabs_for(&["worktree-main".to_string()])
                .expect("managed tabs")
                .len(),
            1
        );
        registry.close_tab(&first.id).expect("close");
    }

    #[test]
    fn a_host_opened_tab_survives_a_desktop_republish() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        let tab = open_terminal(&registry, dir.path(), "request-1");

        // The desktop publishes its own rows, which know nothing about it.
        registry.publish_workspace(snapshot_with_project(&dir.path().to_string_lossy()));

        let (snapshot, _rx) = registry.subscribe_workspace().expect("subscribe");
        let payload = match snapshot.first() {
            Some(EventFrame::Snapshot { payload, .. }) => payload.clone(),
            other => panic!("expected snapshot frame, got {other:?}"),
        };
        assert_eq!(payload["tabs"][0]["id"], tab.id.as_str());
        registry.close_tab(&tab.id).expect("close");
    }

    #[test]
    fn a_closed_tab_is_not_resurrected_by_a_stale_publish() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        let tab = open_terminal(&registry, dir.path(), "request-1");
        registry.close_tab(&tab.id).expect("close");

        // A snapshot the desktop composed before the close still carries it.
        let mut stale = snapshot_with_project(&dir.path().to_string_lossy());
        stale.tabs.push(Tab { ..tab.clone() });
        registry.publish_workspace(stale);

        let (snapshot, _rx) = registry.subscribe_workspace().expect("subscribe");
        let payload = match snapshot.first() {
            Some(EventFrame::Snapshot { payload, .. }) => payload.clone(),
            other => panic!("expected snapshot frame, got {other:?}"),
        };
        assert_eq!(
            payload["tabs"].as_array().map(Vec::len),
            Some(0),
            "a tab closed on one device stays closed"
        );
        assert!(registry
            .closed_tab_ids()
            .expect("tombstones")
            .contains(&tab.id));
    }

    #[test]
    fn closing_a_tab_twice_is_not_an_error() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        let tab = open_terminal(&registry, dir.path(), "request-1");

        registry.close_tab(&tab.id).expect("first close");
        registry
            .close_tab(&tab.id)
            .expect("a retried close is idempotent, not a failure");

        assert_eq!(
            registry
                .closed_tab_ids()
                .expect("tombstones")
                .iter()
                .filter(|id| *id == &tab.id)
                .count(),
            1
        );
    }

    #[test]
    fn host_opened_tabs_survive_a_server_restart() {
        let dir = tempdir().expect("tempdir");
        let tab = {
            let registry = registry_in(dir.path());
            let tab = open_terminal(&registry, dir.path(), "request-1");
            tab
        };

        let reloaded = registry_in(dir.path());

        let managed = reloaded
            .managed_tabs_for(&["worktree-main".to_string()])
            .expect("managed tabs");
        assert_eq!(managed.len(), 1);
        assert_eq!(managed[0].id, tab.id);
    }

    #[test]
    fn opening_a_terminal_in_an_unknown_worktree_fails_instead_of_guessing() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        registry.publish_workspace(snapshot_with_project(&dir.path().to_string_lossy()));

        let result = registry.open_terminal_tab("worktree-missing", "request-1", None);

        assert!(matches!(result, Err(super::RegistryError::NotFound(_))));
        // The gateway maps this wording to HTTP 404; keep the two in step.
        let message = result.expect_err("unknown worktree").to_string();
        assert!(message.starts_with(pragma_protocol::NOT_FOUND_MESSAGE_PREFIX));
    }

    /// Writes a `.pragma/scripts.json` into a project root the registry knows.
    fn with_scripts(dir: &std::path::Path, body: &str) -> Registry {
        let registry = registry_in(dir);
        std::fs::create_dir_all(dir.join(".pragma")).expect("create config dir");
        std::fs::write(dir.join(".pragma/scripts.json"), body).expect("write config");
        registry.publish_workspace(snapshot_with_project(&dir.to_string_lossy()));
        registry
    }

    #[test]
    fn lists_a_projects_named_scripts_with_their_command_counts() {
        let dir = tempdir().expect("tempdir");
        let registry = with_scripts(
            dir.path(),
            r#"{"runScripts":{"dev":{"command":[{"left":"a","right":"b"}]},"test":{"command":["c"]}}}"#,
        );

        let listing = registry.list_scripts("worktree-main").expect("list");

        assert_eq!(
            listing
                .scripts
                .iter()
                .map(|script| (script.name.as_str(), script.command_count))
                .collect::<Vec<_>>(),
            [("dev", 2), ("test", 1)]
        );
        assert!(listing.scripts.iter().all(|script| script.run.is_none()));
        assert!(listing.error.is_none());
    }

    #[test]
    fn lists_global_run_scripts_beside_the_projects() {
        let dir = tempdir().expect("tempdir");
        let home = tempdir().expect("home");
        std::fs::create_dir_all(home.path().join(".pragma")).expect("home config dir");
        std::fs::write(
            home.path().join(".pragma/config.json"),
            r#"{"scripts":{"worktree":{"runScripts":{"git":{"command":["lazygit"]},"dev":{"command":["global"]}}}}}"#,
        )
        .expect("write global config");
        let registry = with_scripts(
            dir.path(),
            r#"{"runScripts":{"dev":{"command":["a","b"]}}}"#,
        )
        .with_scripts_home(home.path());

        let listing = registry.list_scripts("worktree-main").expect("list");

        // The project's `dev` wins over the global one of the same name.
        assert_eq!(
            listing
                .scripts
                .iter()
                .map(|script| (script.name.as_str(), script.command_count))
                .collect::<Vec<_>>(),
            [("dev", 2), ("git", 1)]
        );
    }

    #[test]
    fn a_malformed_config_is_an_error_not_an_empty_list() {
        let dir = tempdir().expect("tempdir");
        let registry = with_scripts(dir.path(), "{ not json");

        let listing = registry.list_scripts("worktree-main").expect("list");

        // "No scripts" and "your config has a typo" are different answers, and
        // showing the first for the second hides the mistake.
        assert!(listing.scripts.is_empty());
        assert!(listing.error.is_some());
    }

    #[test]
    fn a_project_with_no_config_simply_has_no_scripts() {
        let dir = tempdir().expect("tempdir");
        let registry = registry_in(dir.path());
        registry.publish_workspace(snapshot_with_project(&dir.path().to_string_lossy()));

        let listing = registry.list_scripts("worktree-main").expect("list");

        assert!(listing.scripts.is_empty());
        assert!(listing.error.is_none());
    }

    #[test]
    fn a_multi_command_script_opens_one_terminal_per_command() {
        let dir = tempdir().expect("tempdir");
        let registry = with_scripts(
            dir.path(),
            r#"{"runScripts":{"dev":{"command":[{"left":"echo a","right":"echo b"}]}}}"#,
        );

        let run = registry
            .run_script("worktree-main", "dev", "request-1")
            .expect("run");

        assert_eq!(run.tab_ids.len(), 2);
        let titles: Vec<String> = registry
            .managed_tabs_for(&["worktree-main".to_string()])
            .expect("managed tabs")
            .into_iter()
            .filter_map(|tab| tab.title)
            .collect();
        assert_eq!(titles, ["dev 1/2", "dev 2/2"]);
        registry.stop_script(&run.run_id).expect("stop");
    }

    #[test]
    fn running_a_script_that_is_already_going_shows_the_same_run() {
        let dir = tempdir().expect("tempdir");
        let registry = with_scripts(
            dir.path(),
            r#"{"runScripts":{"dev":{"command":["echo a"]}}}"#,
        );
        let first = registry
            .run_script("worktree-main", "dev", "request-1")
            .expect("first run");

        // A different request id: a deliberate second tap, not a retry. One dev
        // server is still the right answer.
        let second = registry
            .run_script("worktree-main", "dev", "request-2")
            .expect("second run");

        assert_eq!(first, second);
        assert_eq!(
            registry
                .list_scripts("worktree-main")
                .expect("list")
                .scripts[0]
                .run
                .as_ref()
                .map(|run| run.run_id.clone()),
            Some(first.run_id.clone())
        );
        registry.stop_script(&first.run_id).expect("stop");
    }

    #[test]
    fn stopping_a_run_closes_its_terminals_and_frees_the_name() {
        let dir = tempdir().expect("tempdir");
        let registry = with_scripts(
            dir.path(),
            r#"{"runScripts":{"dev":{"command":["echo a"]}}}"#,
        );
        let run = registry
            .run_script("worktree-main", "dev", "request-1")
            .expect("run");

        registry.stop_script(&run.run_id).expect("stop");
        registry
            .stop_script(&run.run_id)
            .expect("a repeated stop is idempotent");

        assert!(registry
            .list_scripts("worktree-main")
            .expect("list")
            .scripts[0]
            .run
            .is_none());
        let restarted = registry
            .run_script("worktree-main", "dev", "request-3")
            .expect("the name is free again");
        assert_ne!(restarted.run_id, run.run_id);
        registry.stop_script(&restarted.run_id).expect("stop");
    }

    #[test]
    fn running_an_unknown_script_fails_instead_of_opening_a_bare_shell() {
        let dir = tempdir().expect("tempdir");
        let registry = with_scripts(
            dir.path(),
            r#"{"runScripts":{"dev":{"command":["echo a"]}}}"#,
        );

        let result = registry.run_script("worktree-main", "missing", "request-1");

        assert!(matches!(result, Err(super::RegistryError::NotFound(_))));
        assert_eq!(
            registry
                .managed_tabs_for(&["worktree-main".to_string()])
                .expect("managed tabs"),
            [] as [pragma_constants::Tab; 0]
        );
    }

    /// The command line typed into a session is quoted for the program that
    /// session actually runs — POSIX and PowerShell quoting are not
    /// interchangeable, and re-resolving the shell at write time can disagree
    /// with the spawn.
    #[test]
    fn command_quoting_follows_the_actual_shell_program() {
        let parts = vec!["claude".to_string(), "a b".to_string(), "it's".to_string()];
        assert_eq!(
            super::agent_command_line(&parts, "bash"),
            "claude 'a b' 'it'\\''s'"
        );
        assert_eq!(
            super::agent_command_line(&parts, "pwsh"),
            "claude 'a b' 'it''s'"
        );
    }

    /// A project `terminal.shell` override is what the session actually runs,
    /// so a command typed into it must be quoted for that program.
    #[test]
    fn a_session_reports_the_shell_program_it_actually_runs() {
        let dir = tempdir().expect("tempdir");
        let shell = pragma_platform::shell::default_shell();
        let config = serde_json::json!({ "terminal": { "shell": shell } });
        std::fs::create_dir_all(dir.path().join(".pragma")).expect("pragma dir");
        std::fs::write(
            dir.path().join(".pragma/config.json"),
            serde_json::to_vec(&config).expect("config json"),
        )
        .expect("config");
        let registry = Registry::default();
        let session_id = "session-shell-program".to_string();
        registry
            .spawn(
                session_id.clone(),
                "worktree-1".to_string(),
                dir.path().to_string_lossy().into_owned(),
                80,
                24,
                None,
            )
            .expect("session spawns");
        let session = registry.session(&session_id).expect("session");
        assert_eq!(session.shell_program(), shell);
        registry.kill(&session_id).expect("cleanup kill");
    }
}

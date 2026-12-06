//! Supervision of the per-agent-session `pragma-watch` sidecars.
//!
//! A watcher subscribes to gateway agent events and delivers chat
//! interjections, question answers, approval verdicts, and interrupts into an
//! agent's TUI. Without one, a paired phone's replies reach this server and
//! stop there — the desktop never notices, because typing into the terminal
//! bypasses the whole path.
//!
//! Watchers are owned **here**, not by the desktop, because that is where the
//! sessions live. The desktop used to spawn them from its plugin registry,
//! which tied a watcher's lifetime to a frontend that restarts, switches
//! projects, and reloads plugins far more often than a session ends: every one
//! of those events silently orphaned every running agent. This module instead
//! reconciles the live set on a timer — one watcher per live agent session —
//! so a watcher that was never started, exited, or is pointed at a stale
//! gateway is replaced within [`RECONCILE_INTERVAL`].
//!
//! Watcher resolution is catalog-driven: the plugin catalog sidecar reports a
//! watcher spec (bundle path + config) for every plugin that declares one, so
//! any installed agent plugin — bundled with the app or user-configured — gets
//! its watcher with no per-plugin code here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pragma_constants::CONSTANTS;
use serde_json::Value;

use crate::plugins_host::{PluginsRegistry, WatcherSpec};
use crate::sidecar::supervise::{lock, Backoff, LogGate};
use crate::sidecar::{executable_name, sidecar_executable, workspace_root};

/// How often the live watcher set is reconciled against live agent sessions.
pub const RECONCILE_INTERVAL: Duration = Duration::from_secs(5);

/// A watcher that exits sooner than this after spawning is treated as failing
/// (bad bundle, unreachable gateway) and backed off rather than hot-looped.
const HEALTHY_UPTIME: Duration = Duration::from_secs(30);
/// First backoff after a failed watcher, doubled per consecutive failure.
const BACKOFF_BASE: Duration = Duration::from_secs(5);
/// Ceiling for the spawn backoff, so a permanently-broken plugin costs one
/// spawn every few minutes instead of one every reconcile tick. Also how often
/// a missing bundle or `pragma-watch` binary is re-checked.
const BACKOFF_MAX: Duration = Duration::from_mins(5);
/// How often an unchanged failure is logged again while it persists.
const LOG_REPEAT_EVERY: Duration = Duration::from_hours(1);
/// Pids of the watchers this server started, beside the socket, so a server
/// that died without stopping them can reap them on its next boot.
const PID_FILE: &str = "watchers.pids";
/// Process name a reaped orphan must still carry (release builds only: a dev
/// watcher runs as `bun`, a name too common to kill by pid).
const WATCHER_PROCESS_NAME: &str = "pragma-watch";

/// How long after a launch is prepared its watcher is still handed the launch
/// selection. Short on purpose: a harness that takes its model through the TUI
/// (`OpenCode` 2) is driven on its start screen, and Pragma types the launch
/// prompt a few seconds later. A watcher that starts after this window gets no
/// selection, so it can never type a model picker into a running turn.
pub const LAUNCH_SELECTION_WINDOW_SECS: i64 = 3;

/// One agent session that must have a watcher attached.
// The shared `_id` suffix is the workspace vocabulary these fields are copied
// from (`Tab::id`, `Tab::worktree_id`, `Tab::agent_id`); dropping it here would
// make the mapping harder to read, not easier.
#[allow(clippy::struct_field_names)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesiredWatcher {
    /// Session/tab id — the two are the same for agent sessions.
    pub tab_id: String,
    pub worktree_id: String,
    /// Catalog agent id recorded on the tab (e.g. `pragma.claude-code`).
    pub agent_id: String,
}

/// Gateway credentials a watcher was started with. A gateway restart binds a
/// fresh ephemeral port, which pins every already-running watcher to a dead
/// address; comparing these against the current discovery file is what makes a
/// stale watcher get replaced instead of retrying forever in silence.
#[derive(Clone, Debug, PartialEq, Eq)]
struct GatewayCredentials {
    url: String,
    token: String,
}

struct WatcherChild {
    agent_id: String,
    gateway: GatewayCredentials,
    started: Instant,
    child: Child,
}

/// Owns every watcher process this server started, keyed by session/tab id.
pub struct WatcherSupervisor {
    server_dir: PathBuf,
    children: Mutex<HashMap<String, WatcherChild>>,
    /// Per-session spawn backoff; a missing bundle or binary opens its circuit.
    backoff: Mutex<HashMap<String, Backoff>>,
    /// De-duplicates per-agent and per-session failure lines.
    log: LogGate,
}

/// Why a watcher could not be started this tick.
enum SpawnFailure {
    /// The plugin declares no watcher for this agent: nothing to supervise.
    NoWatcher,
    /// Will not fix itself until a file appears (bundle or binary missing).
    Permanent,
    /// Worth retrying with backoff.
    Transient,
}

impl WatcherSupervisor {
    pub fn new(server_dir: PathBuf) -> Self {
        reap_orphans(&server_dir);
        Self {
            server_dir,
            children: Mutex::new(HashMap::new()),
            backoff: Mutex::new(HashMap::new()),
            log: LogGate::new(LOG_REPEAT_EVERY),
        }
    }

    /// True when a watcher process is currently attached to this session.
    ///
    /// A follow-up is typed into the agent's TUI by that watcher, so "is there
    /// one" is the closest the host can get to "was this delivered" without a
    /// harness-level acknowledgement.
    pub fn is_watching(&self, tab_id: &str) -> bool {
        lock(&self.children).contains_key(tab_id)
    }

    /// Stops the watcher attached to this session, so the next reconcile
    /// starts a new one. A launch prepared in a tab whose watcher is already
    /// running calls this: only a watcher started with the launch receives its
    /// selection.
    pub fn restart(&self, tab_id: &str) {
        let removed = lock(&self.children).remove(tab_id);
        if let Some(mut entry) = removed {
            stop_child(&mut entry.child);
        }
        // A deliberate restart is not a failure to back off from.
        lock(&self.backoff).remove(tab_id);
        self.record_pids();
    }

    /// Brings the running watcher set in line with `desired`: reaps exited
    /// children, stops watchers whose session ended or whose agent changed,
    /// replaces watchers holding stale gateway credentials, and starts the
    /// missing ones. Best-effort throughout — a watcher that cannot start logs
    /// once and is retried with backoff; the agent session itself keeps running.
    ///
    /// `launch_selection` is asked only for a watcher about to start, and
    /// returns the JSON launch selection it should be handed, if any.
    pub fn reconcile(
        &self,
        plugins: &PluginsRegistry,
        desired: &[DesiredWatcher],
        launch_selection: &dyn Fn(&DesiredWatcher) -> Option<String>,
    ) {
        let gateway = gateway_credentials(&self.server_dir);
        let mut children = lock(&self.children);
        let before = running_pids(&children);
        self.reap_exited(&mut children);
        retain_desired(&mut children, desired, gateway.as_ref());
        self.forget_gone_sessions(desired);
        if let Some(gateway) = gateway {
            self.log.recovered(
                "gateway",
                "watchers: gateway discovery is available again; starting watchers",
            );
            self.start_missing(&mut children, plugins, desired, &gateway, launch_selection);
        } else if !desired.is_empty() && !children.is_empty() {
            // Only noteworthy while watchers are already running: at
            // startup the gateway routinely appears a moment later.
            self.log.failure(
                "gateway",
                "watchers: gateway discovery is unavailable; not starting watchers",
            );
        }
        let after = running_pids(&children);
        drop(children);
        if before != after {
            self.record_pids();
        }
    }

    fn start_missing(
        &self,
        children: &mut HashMap<String, WatcherChild>,
        plugins: &PluginsRegistry,
        desired: &[DesiredWatcher],
        gateway: &GatewayCredentials,
        launch_selection: &dyn Fn(&DesiredWatcher) -> Option<String>,
    ) {
        let now = Instant::now();
        for entry in desired {
            if children.contains_key(&entry.tab_id) {
                continue;
            }
            if !lock(&self.backoff)
                .get(&entry.tab_id)
                .is_none_or(|backoff| backoff.ready(now))
            {
                continue;
            }
            let selection = launch_selection(entry);
            match self.spawn(plugins, entry, gateway, selection.as_deref()) {
                Ok(child) => {
                    children.insert(entry.tab_id.clone(), child);
                }
                Err(SpawnFailure::NoWatcher) => {}
                Err(SpawnFailure::Permanent) => {
                    lock(&self.backoff)
                        .entry(entry.tab_id.clone())
                        .or_insert_with(new_backoff)
                        .tripped(now);
                }
                Err(SpawnFailure::Transient) => {
                    lock(&self.backoff)
                        .entry(entry.tab_id.clone())
                        .or_insert_with(new_backoff)
                        .failed(now);
                }
            }
        }
    }

    /// Drops backoff and log state for sessions that no longer want a watcher,
    /// so neither grows with every session the server has ever seen.
    fn forget_gone_sessions(&self, desired: &[DesiredWatcher]) {
        let wanted = |tab_id: &str| desired.iter().any(|entry| entry.tab_id == tab_id);
        lock(&self.backoff).retain(|tab_id, _| wanted(tab_id));
        self.log
            .retain(|key| key.strip_prefix("exit:").is_none_or(&wanted));
    }

    /// Drops children that already exited, recording whether they died fast
    /// enough to count as a failure for backoff purposes.
    fn reap_exited(&self, children: &mut HashMap<String, WatcherChild>) {
        let exited: Vec<String> = children
            .iter_mut()
            .filter_map(|(tab_id, entry)| {
                matches!(entry.child.try_wait(), Ok(Some(_)) | Err(_)).then(|| tab_id.clone())
            })
            .collect();
        let now = Instant::now();
        for tab_id in exited {
            let Some(mut entry) = children.remove(&tab_id) else {
                continue;
            };
            // Reaps it; and kills it if `try_wait` errored on a live process.
            stop_child(&mut entry.child);
            let key = format!("exit:{tab_id}");
            if entry.started.elapsed() < HEALTHY_UPTIME {
                // No uptime in the message: it differs every time and would
                // defeat the de-duplication.
                self.log.failure(
                    &key,
                    &format!(
                        "watchers: watcher for {} ({}) keeps exiting soon after starting; agent \
                         replies from a phone will not reach it until it stays up (retrying with \
                         backoff)",
                        tab_id, entry.agent_id
                    ),
                );
                lock(&self.backoff)
                    .entry(tab_id)
                    .or_insert_with(new_backoff)
                    .failed(now);
            } else {
                self.log.clear(&key);
                lock(&self.backoff).remove(&tab_id);
            }
        }
    }

    /// Starts one watcher.
    fn spawn(
        &self,
        plugins: &PluginsRegistry,
        entry: &DesiredWatcher,
        gateway: &GatewayCredentials,
        selection: Option<&str>,
    ) -> Result<WatcherChild, SpawnFailure> {
        let watcher = watcher_spec(plugins, &entry.agent_id).ok_or(SpawnFailure::NoWatcher)?;
        let bundle_key = format!("bundle:{}", entry.agent_id);
        if !Path::new(&watcher.main_path).is_file() {
            self.log.failure(
                &bundle_key,
                &format!(
                    "watchers: bundle missing at {} for agent {}; phone replies cannot reach it \
                     (re-checked every {}s)",
                    watcher.main_path,
                    entry.agent_id,
                    BACKOFF_MAX.as_secs()
                ),
            );
            return Err(SpawnFailure::Permanent);
        }
        self.log.recovered(
            &bundle_key,
            &format!(
                "watchers: bundle for agent {} is back at {}",
                entry.agent_id, watcher.main_path
            ),
        );
        let mut command = watcher_command();
        command
            .args(["--pluginId", &watcher.plugin_id])
            .args(["--pluginMain", &watcher.main_path])
            .args(["--agentId", &watcher.watcher_agent])
            .args(["--watcherAgent", &watcher.watcher_agent])
            .args(["--config", &watcher.config.to_string()])
            .args(["--sessionId", &entry.tab_id])
            .args(["--tabId", &entry.tab_id])
            .args(["--worktreeId", &entry.worktree_id])
            .args(["--gatewayUrl", &gateway.url])
            .args(["--gatewayToken", &gateway.token]);
        if let Some(selection) = selection {
            command.args(["--selection", selection]);
        }
        // No pipes: stdout is discarded and stderr goes straight to the
        // server log, so nothing here can fill up and stall the watcher.
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        match command.spawn() {
            Ok(child) => {
                self.log
                    .recovered("spawn", "watchers: pragma-watch can be started again");
                Ok(WatcherChild {
                    agent_id: entry.agent_id.clone(),
                    gateway: gateway.clone(),
                    started: Instant::now(),
                    child,
                })
            }
            Err(error) => {
                let permanent = matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                );
                self.log.failure(
                    "spawn",
                    &format!("watchers: failed to spawn pragma-watch: {error}"),
                );
                Err(if permanent {
                    SpawnFailure::Permanent
                } else {
                    SpawnFailure::Transient
                })
            }
        }
    }

    /// Records the running watchers' pids for [`reap_orphans`]. Best-effort.
    fn record_pids(&self) {
        let pids: Vec<String> = lock(&self.children)
            .values()
            .map(|entry| entry.child.id().to_string())
            .collect();
        let _ = std::fs::write(self.server_dir.join(PID_FILE), pids.join("\n"));
    }
}

/// The running watchers' pids, sorted so two snapshots compare by content.
fn running_pids(children: &HashMap<String, WatcherChild>) -> Vec<u32> {
    let mut pids: Vec<u32> = children.values().map(|entry| entry.child.id()).collect();
    pids.sort_unstable();
    pids
}

fn new_backoff() -> Backoff {
    Backoff::new(BACKOFF_BASE, BACKOFF_MAX)
}

/// Kills watchers a previous server on this channel started and never
/// stopped (it crashed, was killed, or exited without stopping them). Left running, each would keep typing
/// phone replies into the restored session alongside its replacement.
///
/// Release builds only, and only a pid that still runs `pragma-watch`: a dev
/// watcher is a `bun` process, and a recycled pid must never take down an
/// unrelated program.
fn reap_orphans(server_dir: &Path) {
    let path = server_dir.join(PID_FILE);
    let Ok(contents) = std::fs::read_to_string(&path) else {
        return;
    };
    let _ = std::fs::remove_file(&path);
    if cfg!(debug_assertions) {
        return;
    }
    for pid in contents
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
    {
        if pid != std::process::id()
            && pragma_platform::process::is_running(pid, WATCHER_PROCESS_NAME)
        {
            let _ = pragma_platform::process::kill_tree(pid);
        }
    }
}

/// Stops watchers whose session is gone, whose tab now hosts a different
/// agent, or that hold gateway credentials the current discovery file has
/// superseded.
fn retain_desired(
    children: &mut HashMap<String, WatcherChild>,
    desired: &[DesiredWatcher],
    gateway: Option<&GatewayCredentials>,
) {
    let stale: Vec<String> = children
        .iter()
        .filter(|(tab_id, entry)| {
            !is_current(tab_id, &entry.agent_id, &entry.gateway, desired, gateway)
        })
        .map(|(tab_id, _)| tab_id.clone())
        .collect();
    for tab_id in stale {
        if let Some(mut entry) = children.remove(&tab_id) {
            stop_child(&mut entry.child);
        }
    }
}

/// Whether a running watcher still matches reality: its session is still a
/// desired agent session, that session still hosts the same agent, and its
/// gateway credentials are the ones the discovery file currently advertises.
/// An unreadable discovery file (`None`) leaves watchers alone — a transient
/// read failure must not tear down working watchers.
fn is_current(
    tab_id: &str,
    agent_id: &str,
    watcher_gateway: &GatewayCredentials,
    desired: &[DesiredWatcher],
    gateway: Option<&GatewayCredentials>,
) -> bool {
    let wanted = desired
        .iter()
        .find(|candidate| candidate.tab_id == tab_id)
        .is_some_and(|candidate| candidate.agent_id == agent_id);
    wanted && gateway.is_none_or(|gateway| gateway == watcher_gateway)
}

/// Kills a watcher with anything it started, then reaps it.
fn stop_child(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let _ = pragma_platform::process::kill_tree(child.id());
        let _ = child.kill();
    }
    let _ = child.wait();
}

/// Resolves the plugin-declared watcher for one catalog agent id.
fn watcher_spec(plugins: &PluginsRegistry, agent_id: &str) -> Option<WatcherSpec> {
    let payload = serde_json::json!({ "action": "watcher", "agentId": agent_id });
    plugins
        .handle_internal_rpc(&payload)
        .ok()
        .and_then(|value| serde_json::from_value(value).ok())
}

/// Reads the gateway `(url, token)` from the discovery file beside the socket.
/// Mirrors the plugins host's credential read.
fn gateway_credentials(server_dir: &Path) -> Option<GatewayCredentials> {
    let path = server_dir.join(CONSTANTS.gateway.discovery_file.as_str());
    let contents = std::fs::read_to_string(path).ok()?;
    let value = serde_json::from_str::<Value>(&contents).ok()?;
    let port = value.get("port").and_then(Value::as_u64)?;
    let token = value.get("token").and_then(Value::as_str)?;
    if port == 0 || token.is_empty() {
        return None;
    }
    Some(GatewayCredentials {
        url: format!("http://127.0.0.1:{port}"),
        token: token.to_string(),
    })
}

/// The `pragma-watch` invocation: dev runs the workspace CLI through bun,
/// release runs the bundled sidecar beside this server binary.
fn watcher_command() -> Command {
    if cfg!(debug_assertions) {
        let mut command = pragma_platform::process::command("bun");
        command
            .arg(workspace_root().join("packages/watcher/src/cli.ts"))
            .current_dir(workspace_root());
        command
    } else {
        pragma_platform::process::command(sidecar_executable(&executable_name("pragma-watch")))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        gateway_credentials, is_current, new_backoff, reap_orphans, DesiredWatcher,
        GatewayCredentials, WatcherSupervisor, PID_FILE,
    };

    fn credentials(port: u16) -> GatewayCredentials {
        GatewayCredentials {
            url: format!("http://127.0.0.1:{port}"),
            token: "token".to_string(),
        }
    }

    fn desired(tab_id: &str, agent_id: &str) -> DesiredWatcher {
        DesiredWatcher {
            tab_id: tab_id.to_string(),
            worktree_id: "worktree".to_string(),
            agent_id: agent_id.to_string(),
        }
    }

    #[test]
    fn gateway_credentials_require_a_live_discovery_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(gateway_credentials(dir.path()).is_none());
        std::fs::write(
            dir.path()
                .join(pragma_constants::CONSTANTS.gateway.discovery_file.as_str()),
            r#"{"port":4242,"token":"abc"}"#,
        )
        .expect("write discovery");
        let resolved = gateway_credentials(dir.path()).expect("credentials");
        assert_eq!(resolved.url, "http://127.0.0.1:4242");
        assert_eq!(resolved.token, "abc");
    }

    #[test]
    fn keeps_a_watcher_whose_session_and_gateway_are_unchanged() {
        let gateway = credentials(1234);
        assert!(is_current(
            "tab",
            "pragma.x",
            &gateway,
            &[desired("tab", "pragma.x")],
            Some(&gateway),
        ));
    }

    #[test]
    fn replaces_a_watcher_whose_session_ended() {
        let gateway = credentials(1234);
        assert!(!is_current(
            "tab",
            "pragma.x",
            &gateway,
            &[],
            Some(&gateway)
        ));
    }

    /// The regression this module exists for: a gateway restart rebinds an
    /// ephemeral port, so a watcher started against the old one can never be
    /// reached again and must be replaced rather than left running against a
    /// dead address.
    #[test]
    fn replaces_a_watcher_pinned_to_a_superseded_gateway_port() {
        assert!(!is_current(
            "tab",
            "pragma.x",
            &credentials(1234),
            &[desired("tab", "pragma.x")],
            Some(&credentials(5678)),
        ));
    }

    #[test]
    fn replaces_a_watcher_whose_tab_switched_agents() {
        let gateway = credentials(1234);
        assert!(!is_current(
            "tab",
            "pragma.x",
            &gateway,
            &[desired("tab", "pragma.y")],
            Some(&gateway),
        ));
    }

    /// An unreadable discovery file must not be read as "every watcher is stale".
    #[test]
    fn keeps_watchers_when_gateway_discovery_is_unreadable() {
        assert!(is_current(
            "tab",
            "pragma.x",
            &credentials(1234),
            &[desired("tab", "pragma.x")],
            None,
        ));
    }

    #[test]
    fn backoff_delays_a_retry_after_a_failure() {
        let now = Instant::now();
        let mut backoff = new_backoff();
        assert!(backoff.ready(now));
        backoff.failed(now);
        assert!(!backoff.ready(now));
        assert!(backoff.ready(now + Duration::from_mins(1)));
    }

    /// A missing bundle is re-checked at the cap rate, not every reconcile.
    #[test]
    fn a_missing_bundle_waits_out_the_full_cap() {
        let now = Instant::now();
        let mut backoff = new_backoff();
        backoff.tripped(now);
        assert!(!backoff.ready(now + Duration::from_mins(4)));
        assert!(backoff.ready(now + Duration::from_mins(5)));
    }

    #[test]
    fn backoff_state_is_dropped_with_its_session() {
        let dir = tempfile::tempdir().expect("tempdir");
        let supervisor = WatcherSupervisor::new(dir.path().to_path_buf());
        super::lock(&supervisor.backoff).insert("gone".to_string(), new_backoff());
        super::lock(&supervisor.backoff).insert("kept".to_string(), new_backoff());
        supervisor.forget_gone_sessions(&[desired("kept", "pragma.x")]);
        let backoff = super::lock(&supervisor.backoff);
        assert!(backoff.contains_key("kept"));
        assert!(!backoff.contains_key("gone"));
    }

    /// The pid record is consumed on boot, so a stale one is never reused; a
    /// pid that is not a `pragma-watch` process is left alone.
    #[test]
    fn orphan_reaping_consumes_the_pid_record_and_spares_other_processes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(PID_FILE);
        std::fs::write(&path, format!("{}\nnot-a-pid\n", std::process::id())).expect("write");
        reap_orphans(dir.path());
        assert!(!path.exists());
        // Still here: this test process was listed and must not be killed.
    }
}

//! The supervised `pragma-plugins` child: spawning, writing commands, and
//! noticing its death.
//!
//! Every stdout line is forwarded tagged with the child's generation, and EOF
//! is forwarded as [`Incoming::Exited`], so the registry learns of a dead child
//! the moment it dies — failing its pending requests and its in-flight load at
//! once rather than at their timeouts. A child that keeps dying young is
//! respawned with exponential backoff instead of in a tight loop.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{PluginsError, SidecarEvent};
use crate::sidecar::supervise::{lock, Backoff};

const SIDECAR_NAME: &str = "pragma-plugins";
const DEV_ENTRY: &str = "packages/plugins-host/src/cli.ts";

/// A child that lived at least this long was healthy; its death does not
/// count towards the crash backoff.
const STABLE_UPTIME: Duration = Duration::from_mins(1);
/// First respawn delay for a child that died young; doubles per crash.
const RESPAWN_BASE: Duration = Duration::from_millis(500);
/// Longest respawn delay.
const RESPAWN_MAX: Duration = Duration::from_secs(30);

/// What the child's reader threads forward to the registry.
#[derive(Debug)]
pub(super) enum Incoming {
    /// One parsed stdout event from the child of `generation`.
    Event {
        generation: u64,
        event: SidecarEvent,
    },
    /// The child of `generation` closed its stdout: it is dead or dying.
    Exited { generation: u64 },
}

/// The registry's handle on the child, a seam so the load coordination is
/// testable without spawning Bun.
pub(super) trait SidecarLink: Send + Sync {
    /// Ensures a live child, (re)spawning it unless a crash backoff is still
    /// running, and returns its generation.
    fn ensure_running(&self) -> Result<u64, PluginsError>;
    /// Writes one command line, returning the generation of the child that
    /// received it.
    fn send(&self, command: &Value) -> Result<u64, PluginsError>;
    /// Kills and reaps the child of `generation` if it is still the live one.
    fn reset(&self, generation: u64);
}

struct LiveChild {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    generation: u64,
    spawned_at: Instant,
}

struct SidecarState {
    live: Option<LiveChild>,
    generation: u64,
    /// Young deaths in a row, and when the next spawn may run.
    respawn: Backoff,
}

/// The production [`SidecarLink`]: a lazily (re)spawned `pragma-plugins`.
pub(super) struct PluginsSidecar {
    tx: Sender<Incoming>,
    state: Mutex<SidecarState>,
}

impl PluginsSidecar {
    pub fn new(tx: Sender<Incoming>) -> Self {
        Self {
            tx,
            state: Mutex::new(SidecarState {
                live: None,
                generation: 0,
                respawn: Backoff::new(RESPAWN_BASE, RESPAWN_MAX),
            }),
        }
    }

    /// Reaps a child found dead, then spawns one unless still backing off.
    fn ensure_running_locked(&self, state: &mut SidecarState) -> Result<u64, PluginsError> {
        if let Some(live) = state.live.as_mut() {
            match live.child.try_wait() {
                Ok(None) => return Ok(live.generation),
                Ok(Some(status)) => {
                    eprintln!("plugins sidecar exited: {status}");
                    retire(state, Instant::now());
                }
                Err(error) => {
                    return Err(PluginsError::Operation(format!(
                        "poll plugins sidecar: {error}"
                    )));
                }
            }
        }
        let now = Instant::now();
        if !state.respawn.ready(now) {
            return Err(PluginsError::SidecarDisconnected(format!(
                "plugins sidecar is restarting after a crash; next attempt in {}ms",
                state.respawn.remaining(now).as_millis()
            )));
        }
        self.spawn(state, now)
    }

    fn spawn(&self, state: &mut SidecarState, now: Instant) -> Result<u64, PluginsError> {
        let mut command = crate::sidecar::sidecar_command(SIDECAR_NAME, DEV_ENTRY);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| {
            // A missing binary fails every attempt the same way; back off.
            state.respawn.failed(now);
            PluginsError::Operation(format!("spawn plugins sidecar: {error}"))
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| PluginsError::Operation("plugins sidecar stdin missing".to_string()))?;
        state.generation += 1;
        let generation = state.generation;
        if let Some(stdout) = child.stdout.take() {
            let tx = self.tx.clone();
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    match serde_json::from_str::<SidecarEvent>(&line) {
                        Ok(event) => {
                            let _ = tx.send(Incoming::Event { generation, event });
                        }
                        Err(error) => {
                            eprintln!("plugins sidecar emitted invalid JSON: {error}: {line}");
                        }
                    }
                }
                let _ = tx.send(Incoming::Exited { generation });
            });
        }
        if let Some(stderr) = child.stderr.take() {
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    eprintln!("plugins sidecar: {line}");
                }
            });
        }
        state.live = Some(LiveChild {
            child,
            stdin: Arc::new(Mutex::new(stdin)),
            generation,
            spawned_at: now,
        });
        Ok(generation)
    }
}

impl SidecarLink for PluginsSidecar {
    fn ensure_running(&self) -> Result<u64, PluginsError> {
        self.ensure_running_locked(&mut lock(&self.state))
    }

    fn send(&self, command: &Value) -> Result<u64, PluginsError> {
        let (generation, stdin) = {
            let mut state = lock(&self.state);
            let generation = self.ensure_running_locked(&mut state)?;
            let stdin = state
                .live
                .as_ref()
                .map(|live| Arc::clone(&live.stdin))
                .ok_or_else(|| {
                    PluginsError::SidecarDisconnected(
                        "plugins sidecar stdin unavailable".to_string(),
                    )
                })?;
            (generation, stdin)
        };
        // Written outside the state lock: a child that stopped reading must
        // not block callers that only want to know whether it is alive.
        let result = {
            let mut stdin = lock(&stdin);
            writeln!(stdin, "{command}").and_then(|()| stdin.flush())
        };
        match result {
            Ok(()) => Ok(generation),
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {
                self.reset(generation);
                Err(PluginsError::SidecarDisconnected(error.to_string()))
            }
            Err(error) => Err(PluginsError::Operation(format!(
                "write sidecar command: {error}"
            ))),
        }
    }

    fn reset(&self, generation: u64) {
        let live = {
            let mut state = lock(&self.state);
            if state
                .live
                .as_ref()
                .is_none_or(|live| live.generation != generation)
            {
                return;
            }
            retire(&mut state, Instant::now())
        };
        if let Some(mut live) = live {
            let _ = live.child.kill();
            let _ = live.child.wait();
        }
    }
}

impl Drop for PluginsSidecar {
    fn drop(&mut self) {
        if let Some(mut live) = lock(&self.state).live.take() {
            let _ = live.child.kill();
            let _ = live.child.wait();
        }
    }
}

/// Takes the live child out of `state`, counting its death towards the crash
/// backoff when it died young.
fn retire(state: &mut SidecarState, now: Instant) -> Option<LiveChild> {
    let live = state.live.take()?;
    if now.saturating_duration_since(live.spawned_at) >= STABLE_UPTIME {
        state.respawn.succeeded();
    } else {
        state.respawn.failed(now);
    }
    Some(live)
}

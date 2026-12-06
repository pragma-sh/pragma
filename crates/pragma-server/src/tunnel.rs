//! Persistent remote-access tunnel supervisor.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

use pragma_constants::CONSTANTS;
use pragma_platform::power::SleepInhibitor;

use crate::sidecar::supervise::{lock, spawn_thread};

const PORT_PLACEHOLDER: &str = "{port}";
const FORWARD_START_TIMEOUT: Duration = Duration::from_secs(20);
const KEEP_AWAKE_REASON: &str = "Pragma remote access is on; sleep would interrupt pairing";

#[derive(Debug, Error)]
pub enum TunnelError {
    #[error("{0}")]
    Message(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state", content = "value")]
enum TunnelStatus {
    #[default]
    Idle,
    Starting,
    Active(String),
    Error(String),
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TunnelConfig {
    #[serde(default)]
    enabled: bool,
    command: Option<String>,
    url_pattern: Option<String>,
}

pub struct TunnelRegistry {
    server_dir: PathBuf,
    status: Arc<Mutex<TunnelStatus>>,
    child: Mutex<Option<Child>>,
    forwarded: Mutex<HashMap<String, Child>>,
    /// Held while remote access is on and `gateway.keepAwake` allows it.
    keep_awake: Arc<Mutex<Option<SleepInhibitor>>>,
    generation: Arc<AtomicU64>,
}

impl TunnelRegistry {
    pub fn new(server_dir: PathBuf) -> Arc<Self> {
        let registry = Arc::new(Self {
            server_dir,
            status: Arc::new(Mutex::new(TunnelStatus::Idle)),
            child: Mutex::new(None),
            forwarded: Mutex::new(HashMap::new()),
            keep_awake: Arc::new(Mutex::new(None)),
            generation: Arc::new(AtomicU64::new(0)),
        });
        if Self::read_config().is_ok_and(|config| config.enabled) {
            let weak = Arc::downgrade(&registry);
            let started = spawn_thread("tunnel-autostart", move || {
                if let Some(registry) = weak.upgrade() {
                    // Waits for the gateway's discovery file. A tunnel command
                    // that fails to start (`cloudflared` not installed) is not
                    // retried: it has already set the error status the user
                    // sees, and spawning it 100 more times changes nothing.
                    for _ in 0..100 {
                        match registry.start() {
                            Ok(()) => return,
                            Err(error) if registry.has_error_status() => {
                                eprintln!("tunnel: {error}");
                                return;
                            }
                            Err(_) => thread::sleep(Duration::from_millis(100)),
                        }
                    }
                }
            });
            if let Err(error) = started {
                eprintln!("tunnel: could not start remote access at launch: {error}");
            }
        }
        registry
    }

    pub fn handle_rpc(&self, payload: &Value) -> Result<Value, TunnelError> {
        match payload.get("action").and_then(Value::as_str) {
            Some("start") => {
                Self::set_enabled(true)?;
                self.start()?;
                self.status_json()
            }
            Some("stop") => {
                Self::set_enabled(false)?;
                self.stop();
                self.status_json()
            }
            Some("status") => self.status_json(),
            Some("forward") => {
                let id = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty() && id.len() <= 512)
                    .ok_or_else(|| TunnelError::Message("forward id is required".to_string()))?;
                let port = payload
                    .get("port")
                    .and_then(Value::as_u64)
                    .and_then(|port| u16::try_from(port).ok())
                    .filter(|port| *port > 0)
                    .ok_or_else(|| TunnelError::Message("forward port is invalid".to_string()))?;
                Ok(json!({ "url": self.start_forward(id, port)? }))
            }
            Some("syncKeepAwake") => {
                self.sync_keep_awake();
                self.status_json()
            }
            _ => Err(TunnelError::Message("unknown tunnel action".to_string())),
        }
    }

    fn status_json(&self) -> Result<Value, TunnelError> {
        self.reap_exited();
        Ok(serde_json::to_value(&*lock(&self.status))?)
    }

    fn has_error_status(&self) -> bool {
        matches!(*lock(&self.status), TunnelStatus::Error(_))
    }

    /// Reaps a tunnel or forward that exited on its own. Its scanner already
    /// reported the exit; this only collects the process so it is not left a
    /// zombie until the next start/stop.
    fn reap_exited(&self) {
        let mut child = lock(&self.child);
        if child
            .as_mut()
            .is_some_and(|running| !matches!(running.try_wait(), Ok(None)))
        {
            if let Some(mut running) = child.take() {
                let _ = running.wait();
            }
        }
        drop(child);
        lock(&self.forwarded).retain(|_, forward| {
            let exited = !matches!(forward.try_wait(), Ok(None));
            if exited {
                let _ = forward.wait();
            }
            !exited
        });
    }

    fn start(&self) -> Result<(), TunnelError> {
        self.stop();
        let port = self.gateway_port()?;
        self.set_status(TunnelStatus::Starting);
        let (mut child, pattern) = match Self::spawn(port) {
            Ok(spawned) => spawned,
            Err(error) => {
                let message = error.to_string();
                self.set_status(TunnelStatus::Error(message.clone()));
                return Err(error);
            }
        };
        let generation = self.generation.load(Ordering::SeqCst);
        let scanned = child
            .stdout
            .take()
            .map_or(Ok(()), |stdout| {
                self.spawn_scanner(stdout, pattern.clone(), generation)
            })
            .and_then(|()| {
                child.stderr.take().map_or(Ok(()), |stderr| {
                    self.spawn_scanner(stderr, pattern, generation)
                })
            });
        if let Err(error) = scanned {
            // Unread output would eventually stall the tunnel on a write.
            stop_child(&mut child);
            let message = format!("failed to start tunnel: {error}");
            self.set_status(TunnelStatus::Error(message.clone()));
            return Err(TunnelError::Message(message));
        }
        *lock(&self.child) = Some(child);
        self.sync_keep_awake();
        Ok(())
    }

    fn start_forward(&self, id: &str, port: u16) -> Result<String, TunnelError> {
        self.reap_exited();
        let (mut child, pattern) = Self::spawn(port)?;
        let (sender, receiver) = mpsc::channel();
        let scanned = child
            .stdout
            .take()
            .map_or(Ok(()), |stdout| {
                spawn_forward_scanner(stdout, pattern.clone(), sender.clone())
            })
            .and_then(|()| {
                child.stderr.take().map_or(Ok(()), |stderr| {
                    spawn_forward_scanner(stderr, pattern, sender.clone())
                })
            });
        drop(sender);
        if let Err(error) = scanned {
            stop_child(&mut child);
            return Err(TunnelError::Message(format!(
                "failed to start forwarding tunnel: {error}"
            )));
        }

        let previous = lock(&self.forwarded).insert(id.to_string(), child);
        if let Some(mut previous) = previous {
            stop_child(&mut previous);
        }

        match receiver.recv_timeout(FORWARD_START_TIMEOUT) {
            Ok(url) => Ok(url),
            Err(error) => {
                let removed = lock(&self.forwarded).remove(id);
                if let Some(mut child) = removed {
                    stop_child(&mut child);
                }
                Err(TunnelError::Message(format!(
                    "forwarding tunnel did not publish a URL: {error}"
                )))
            }
        }
    }

    fn spawn(port: u16) -> Result<(Child, Regex), TunnelError> {
        let config = Self::read_config()?;
        let pattern = Regex::new(
            config
                .url_pattern
                .as_deref()
                .unwrap_or(&CONSTANTS.tunnel.default_url_pattern),
        )
        .map_err(|error| TunnelError::Message(format!("invalid tunnel urlPattern: {error}")))?;
        let command = config
            .command
            .unwrap_or_else(|| CONSTANTS.tunnel.default_command.clone())
            .replace(PORT_PLACEHOLDER, &port.to_string());
        let mut parts = command.split_whitespace();
        let program = parts
            .next()
            .ok_or_else(|| TunnelError::Message("tunnel command is empty".to_string()))?;
        let child = pragma_core::process_env::command(program)
            .args(parts)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    TunnelError::Message(format!(
                        "failed to start tunnel: `{program}` not found on PATH"
                    ))
                } else {
                    TunnelError::Message(format!("failed to start tunnel: {error}"))
                }
            })?;
        Ok((child, pattern))
    }

    /// Takes or releases the sleep inhibitor to match the running tunnel and
    /// the current `gateway.keepAwake` setting.
    fn sync_keep_awake(&self) {
        let alive = matches!(
            *lock(&self.status),
            TunnelStatus::Starting | TunnelStatus::Active(_)
        );
        let running = alive && lock(&self.child).is_some();
        let wanted = running && read_keep_awake(&config_path());
        let mut held = lock(&self.keep_awake);
        if !wanted {
            *held = None;
        } else if held.is_none() {
            match SleepInhibitor::acquire(KEEP_AWAKE_REASON) {
                Ok(inhibitor) => *held = Some(inhibitor),
                Err(error) => eprintln!("keep awake unavailable: {error}"),
            }
        }
    }

    fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let running = lock(&self.child).take();
        if let Some(mut running) = running {
            stop_child(&mut running);
        }
        *lock(&self.keep_awake) = None;
        self.set_status(TunnelStatus::Idle);
    }

    fn spawn_scanner<R: Read + Send + 'static>(
        &self,
        reader: R,
        pattern: Regex,
        generation: u64,
    ) -> std::io::Result<()> {
        let status = Arc::clone(&self.status);
        let live_generation = Arc::clone(&self.generation);
        let keep_awake = Arc::clone(&self.keep_awake);
        spawn_thread("tunnel-output", move || {
            let mut last_line = String::new();
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                if let Some(url) = extract_url(&pattern, &line) {
                    if live_generation.load(Ordering::SeqCst) == generation {
                        *lock(&status) = TunnelStatus::Active(url);
                    }
                }
                if !line.trim().is_empty() {
                    last_line = line;
                }
            }
            if live_generation.load(Ordering::SeqCst) == generation {
                *lock(&status) = TunnelStatus::Error(format!(
                    "tunnel exited: {}",
                    if last_line.is_empty() {
                        "no output"
                    } else {
                        &last_line
                    }
                ));
                // A tunnel that died on its own no longer needs the host awake.
                *lock(&keep_awake) = None;
            }
        })
        .map(drop)
    }

    fn set_status(&self, next: TunnelStatus) {
        *lock(&self.status) = next;
    }

    fn gateway_port(&self) -> Result<u16, TunnelError> {
        let path = self
            .server_dir
            .join(CONSTANTS.gateway.discovery_file.as_str());
        let discovery: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
        discovery
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|port| u16::try_from(port).ok())
            .ok_or_else(|| TunnelError::Message("gateway discovery has no port".to_string()))
    }

    fn read_config() -> Result<TunnelConfig, TunnelError> {
        let value = read_config_value(&config_path())?;
        Ok(serde_json::from_value(
            value.get("tunnel").cloned().unwrap_or_else(|| json!({})),
        )?)
    }

    fn set_enabled(enabled: bool) -> Result<(), TunnelError> {
        let path = config_path();
        let mut value = read_config_value(&path)?;
        set_enabled_value(&mut value, enabled)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(&value)?)?;
        Ok(())
    }
}

/// Kills a tunnel process with anything it started (the command may be a
/// wrapper script), then reaps it.
fn stop_child(child: &mut Child) {
    if matches!(child.try_wait(), Ok(None)) {
        let _ = pragma_platform::process::kill_tree(child.id());
        let _ = child.kill();
    }
    let _ = child.wait();
}

fn spawn_forward_scanner<R: Read + Send + 'static>(
    reader: R,
    pattern: Regex,
    sender: mpsc::Sender<String>,
) -> std::io::Result<()> {
    spawn_thread("tunnel-forward-output", move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            if let Some(url) = extract_url(&pattern, &line) {
                let _ = sender.send(url);
            }
        }
    })
    .map(drop)
}

fn config_path() -> PathBuf {
    // `HOME` is unset on Windows; Settings writes under the user profile.
    pragma_platform::path::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".pragma/config.json")
}

fn read_config_value(path: &Path) -> Result<Value, TunnelError> {
    match std::fs::read_to_string(path) {
        Ok(contents) => Ok(serde_json::from_str(&contents)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(error) => Err(error.into()),
    }
}

/// Reads `gateway.keepAwake`, falling back to the shipped default when the
/// config or the field is missing.
fn read_keep_awake(path: &Path) -> bool {
    read_config_value(path)
        .ok()
        .and_then(|value| value.pointer("/gateway/keepAwake").and_then(Value::as_bool))
        .unwrap_or(CONSTANTS.gateway.keep_awake)
}

fn set_enabled_value(value: &mut Value, enabled: bool) -> Result<(), TunnelError> {
    let root = value.as_object_mut().ok_or_else(|| {
        TunnelError::Message("~/.pragma/config.json must be an object".to_string())
    })?;
    let tunnel = root.entry("tunnel").or_insert_with(|| json!({}));
    tunnel
        .as_object_mut()
        .ok_or_else(|| TunnelError::Message("tunnel config must be an object".to_string()))?
        .insert("enabled".to_string(), Value::Bool(enabled));
    Ok(())
}

fn extract_url(pattern: &Regex, line: &str) -> Option<String> {
    pattern
        .captures(line)
        .and_then(|captures| captures.get(1).or_else(|| captures.get(0)))
        .map(|matched| matched.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_ngrok_url() {
        let pattern = Regex::new(&CONSTANTS.tunnel.default_url_pattern).expect("pattern");
        assert_eq!(
            extract_url(&pattern, r#"{"url":"https://abc.ngrok-free.app"}"#).as_deref(),
            Some("https://abc.ngrok-free.app")
        );
    }

    #[test]
    fn keep_awake_defaults_on_and_honours_override() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        assert!(read_keep_awake(&path));
        std::fs::write(&path, r#"{"gateway":{"webEnabled":true}}"#).expect("write");
        assert!(read_keep_awake(&path));
        std::fs::write(&path, r#"{"gateway":{"keepAwake":false}}"#).expect("write");
        assert!(!read_keep_awake(&path));
    }

    #[test]
    fn enabling_tunnel_preserves_existing_config() {
        let mut value = json!({
            "plugins": [{ "source": "example" }],
            "tunnel": { "command": "cloudflared tunnel" }
        });
        set_enabled_value(&mut value, true).expect("enable");
        assert_eq!(value["tunnel"]["enabled"], true);
        assert_eq!(value["tunnel"]["command"], "cloudflared tunnel");
        assert_eq!(value["plugins"][0]["source"], "example");
    }
}

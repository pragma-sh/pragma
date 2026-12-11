//! The last good catalog, persisted beside the socket so a restarted server
//! answers catalog reads at once instead of making every caller wait for a
//! cold sidecar.
//!
//! The file also carries watcher configs, which may hold plugin secrets, so it
//! is written owner-only and atomically. It is only ever a *stale* catalog: a
//! server that loaded it still sends a fresh `load`, and the sidecar reads it
//! (by path) as the last-good fallback for providers that fail on a cold
//! start.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{AssetEntry, WatcherSpec};

/// File beside `daemon.sock` holding the last published catalog.
pub(super) const CATALOG_SNAPSHOT_FILE: &str = "plugin-catalog.json";
/// Bumped when the file's shape changes; a file of another format is ignored.
const SNAPSHOT_FORMAT: u32 = 1;

/// One persisted catalog publish.
#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Snapshot {
    format: u32,
    pub catalog: Value,
    #[serde(default)]
    pub assets: HashMap<String, AssetEntry>,
    #[serde(default)]
    pub watchers: Vec<WatcherSpec>,
}

impl Snapshot {
    pub fn new(
        catalog: Value,
        assets: HashMap<String, AssetEntry>,
        watchers: Vec<WatcherSpec>,
    ) -> Self {
        Self {
            format: SNAPSHOT_FORMAT,
            catalog,
            assets,
            watchers,
        }
    }
}

/// Where the snapshot lives in `server_dir`.
pub(super) fn snapshot_path(server_dir: &Path) -> PathBuf {
    server_dir.join(CATALOG_SNAPSHOT_FILE)
}

/// Reads the snapshot for the registered `roots`, or `None` when there is no
/// usable one. Project-contributed agents (and their watchers) whose project
/// is no longer registered are dropped: a project removed while the server
/// was down must not keep offering its plugins.
pub(super) fn load(server_dir: &Path, roots: &[String]) -> Option<Snapshot> {
    let contents = fs::read_to_string(snapshot_path(server_dir)).ok()?;
    let mut snapshot: Snapshot = serde_json::from_str(&contents).ok()?;
    if snapshot.format != SNAPSHOT_FORMAT || !snapshot.catalog["agents"].is_array() {
        return None;
    }
    let mut kept_agents = Vec::new();
    if let Some(agents) = snapshot.catalog["agents"].as_array_mut() {
        agents.retain(|agent| {
            let registered = agent["scope"] != "project"
                || agent["root"]
                    .as_str()
                    .is_some_and(|root| roots.iter().any(|known| known == root));
            if registered {
                if let Some(id) = agent["id"].as_str() {
                    kept_agents.push(id.to_string());
                }
            }
            registered
        });
    }
    snapshot
        .watchers
        .retain(|watcher| kept_agents.contains(&watcher.agent_id));
    Some(snapshot)
}

/// A digest of serialized snapshot bytes, so an unchanged publish (the common
/// case: every reload republishes the same catalog) skips the disk write.
pub(super) fn digest(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Writes serialized snapshot bytes owner-only and atomically: a temporary file
/// beside the target, flushed, permission-restricted, then renamed over it.
pub(super) fn write(server_dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let path = snapshot_path(server_dir);
    let temporary = path.with_extension("json.tmp");
    let result = (|| {
        let mut file = pragma_platform::perms::create_private_file(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)?;
        pragma_platform::perms::restrict_to_owner(&path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::{load, write, Snapshot};
    use crate::plugins_host::WatcherSpec;

    fn watcher(agent_id: &str) -> WatcherSpec {
        WatcherSpec {
            plugin_id: "p".to_string(),
            agent_id: agent_id.to_string(),
            watcher_agent: agent_id.to_string(),
            main_path: "/plugin.mjs".to_string(),
            config: json!({ "secret": "s" }),
        }
    }

    #[test]
    fn round_trips_and_drops_unregistered_project_agents() {
        let dir = tempfile::tempdir().expect("tempdir");
        let snapshot = Snapshot::new(
            json!({ "agents": [
                { "id": "global", "scope": "global", "root": "/home" },
                { "id": "kept", "scope": "project", "root": "/a" },
                { "id": "gone", "scope": "project", "root": "/b" },
            ]}),
            HashMap::new(),
            vec![watcher("kept"), watcher("gone")],
        );
        let bytes = serde_json::to_vec(&snapshot).expect("serialize");
        write(dir.path(), &bytes).expect("write snapshot");

        let loaded = load(dir.path(), &["/a".to_string()]).expect("snapshot loads");
        let ids: Vec<_> = loaded.catalog["agents"]
            .as_array()
            .expect("agents")
            .iter()
            .map(|agent| agent["id"].as_str().expect("id").to_string())
            .collect();
        assert_eq!(ids, ["global", "kept"]);
        assert_eq!(loaded.watchers, vec![watcher("kept")]);
    }

    #[cfg(unix)]
    #[test]
    fn is_owner_only_because_watcher_configs_may_hold_secrets() {
        use std::os::unix::fs::PermissionsExt;

        use super::snapshot_path;

        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), b"{}").expect("write snapshot");
        let mode = std::fs::metadata(snapshot_path(dir.path()))
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn ignores_a_missing_corrupt_or_foreign_format_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(load(dir.path(), &[]).is_none());
        write(dir.path(), b"not json").expect("write");
        assert!(load(dir.path(), &[]).is_none());
        write(dir.path(), br#"{"format":999,"catalog":{"agents":[]}}"#).expect("write");
        assert!(load(dir.path(), &[]).is_none());
    }
}

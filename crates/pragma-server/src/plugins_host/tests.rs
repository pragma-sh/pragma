use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::sidecar::{Incoming, SidecarLink};
use super::{
    is_lowercase_hex_sha256, lock, resolve_watcher, AssetEntry, PluginsError, PluginsRegistry,
    SidecarEvent, Timing, WatcherSpec, PLUGIN_ROOTS_FILE,
};

/// A sidecar that records what it is sent; tests play its events by hand.
#[derive(Default)]
struct FakeLink {
    generation: AtomicU64,
    sent: Mutex<Vec<Value>>,
    resets: Mutex<Vec<u64>>,
}

impl FakeLink {
    fn loads(&self) -> Vec<u64> {
        lock(&self.sent)
            .iter()
            .filter(|command| command["type"] == "load")
            .filter_map(|command| command["loadId"].as_u64())
            .collect()
    }

    fn requests(&self) -> Vec<Value> {
        lock(&self.sent)
            .iter()
            .filter(|command| command["type"] != "load")
            .cloned()
            .collect()
    }
}

impl SidecarLink for FakeLink {
    fn ensure_running(&self) -> Result<u64, PluginsError> {
        Ok(self.generation.load(Ordering::SeqCst))
    }

    fn send(&self, command: &Value) -> Result<u64, PluginsError> {
        lock(&self.sent).push(command.clone());
        Ok(self.generation.load(Ordering::SeqCst))
    }

    fn reset(&self, generation: u64) {
        lock(&self.resets).push(generation);
    }
}

fn timing(load_wait: Duration) -> Timing {
    Timing {
        load_wait,
        load_stall: Duration::from_mins(10),
    }
}

fn fake_registry(dir: &std::path::Path, timing: Timing) -> (Arc<PluginsRegistry>, Arc<FakeLink>) {
    let link = Arc::new(FakeLink {
        generation: AtomicU64::new(1),
        ..FakeLink::default()
    });
    let registry = Arc::new(PluginsRegistry::with_link(
        dir.to_path_buf(),
        Arc::clone(&link) as Arc<dyn SidecarLink>,
        timing,
    ));
    (registry, link)
}

fn catalog_event(load_id: u64, agent: &str) -> Incoming {
    Incoming::Event {
        generation: 1,
        event: SidecarEvent::Catalog {
            load_id: Some(load_id),
            catalog: json!({ "agents": [{ "id": agent, "scope": "global" }] }),
            assets: std::collections::HashMap::new(),
            watchers: Vec::new(),
            failures: 0,
        },
    }
}

fn catalog_rpc(registry: &PluginsRegistry) -> Result<Value, PluginsError> {
    registry.handle_rpc(&json!({ "action": "catalog" }))
}

fn until(check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(Instant::now() < deadline, "condition not met in time");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_timed_out_load_is_not_resent_and_its_late_publish_settles_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_millis(30)));

    let error = catalog_rpc(&registry).expect_err("nothing to serve yet");
    assert!(error
        .to_string()
        .contains("timed out waiting for plugin catalog"));
    catalog_rpc(&registry).expect_err("still nothing to serve");
    assert_eq!(
        link.loads(),
        [1],
        "a second caller shares the load in flight"
    );

    registry.handle_incoming(catalog_event(1, "late"));

    let catalog = catalog_rpc(&registry).expect("the late publish is served");
    assert_eq!(catalog["agents"][0]["id"], "late");
    assert_eq!(link.loads(), [1], "the late publish settled the load");
}

#[test]
fn concurrent_callers_share_one_load() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_secs(10)));
    let callers: Vec<_> = (0..8)
        .map(|_| {
            let registry = Arc::clone(&registry);
            thread::spawn(move || catalog_rpc(&registry))
        })
        .collect();
    until(|| !link.loads().is_empty());
    thread::sleep(Duration::from_millis(20));
    registry.handle_incoming(catalog_event(1, "shared"));
    for caller in callers {
        let catalog = caller.join().expect("caller").expect("catalog");
        assert_eq!(catalog["agents"][0]["id"], "shared");
    }
    assert_eq!(link.loads(), [1]);
}

#[test]
fn a_cached_catalog_is_served_at_once_while_a_new_load_runs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_secs(10)));
    let first = {
        let registry = Arc::clone(&registry);
        thread::spawn(move || catalog_rpc(&registry))
    };
    until(|| link.loads() == [1]);
    registry.handle_incoming(catalog_event(1, "cached"));
    first.join().expect("first caller").expect("catalog");

    // The gateway comes up: a reload is due, but readers keep the cache.
    std::fs::write(
        dir.path()
            .join(pragma_constants::CONSTANTS.gateway.discovery_file.as_str()),
        r#"{"port":4242,"token":"abc"}"#,
    )
    .expect("write discovery");
    let started = Instant::now();
    let catalog = catalog_rpc(&registry).expect("cached catalog");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "served without waiting"
    );
    assert_eq!(catalog["agents"][0]["id"], "cached");
    assert_eq!(link.loads(), [1, 2], "the reload runs in the background");
    catalog_rpc(&registry).expect("cached catalog");
    assert_eq!(link.loads(), [1, 2], "and is not sent twice");
}

#[test]
fn a_restarted_server_serves_the_persisted_catalog_before_its_sidecar_publishes() {
    let dir = tempfile::tempdir().expect("tempdir");
    {
        let (registry, link) = fake_registry(dir.path(), timing(Duration::from_secs(10)));
        let first = {
            let registry = Arc::clone(&registry);
            thread::spawn(move || catalog_rpc(&registry))
        };
        until(|| link.loads() == [1]);
        registry.handle_incoming(catalog_event(1, "persisted"));
        first.join().expect("caller").expect("catalog");
    }

    let (restarted, link) = fake_registry(dir.path(), timing(Duration::from_secs(10)));
    let started = Instant::now();
    let catalog = catalog_rpc(&restarted).expect("persisted catalog");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "served without waiting"
    );
    assert_eq!(catalog["agents"][0]["id"], "persisted");
    assert_eq!(link.loads(), [1], "a fresh load still runs behind it");
    assert_eq!(
        lock(&link.sent)[0]["catalogSnapshotPath"],
        json!(dir.path().join("plugin-catalog.json")),
        "the sidecar is told where the last good catalog lives"
    );
}

#[test]
fn a_sidecar_exit_fails_pending_requests_and_retries_the_load_on_the_new_child() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_secs(10)));
    let request = {
        let registry = Arc::clone(&registry);
        thread::spawn(move || {
            let started = Instant::now();
            let result = registry.accounts_request(json!({ "op": "providers" }));
            (result, started.elapsed())
        })
    };
    let waiter = {
        let registry = Arc::clone(&registry);
        thread::spawn(move || catalog_rpc(&registry))
    };
    until(|| link.loads() == [1] && !link.requests().is_empty());

    link.generation.store(2, Ordering::SeqCst);
    registry.handle_incoming(Incoming::Exited { generation: 1 });

    let (result, elapsed) = request.join().expect("request thread");
    let error = result.expect_err("the reply can never arrive");
    assert!(error.to_string().contains("plugins sidecar exited"));
    assert!(
        elapsed < Duration::from_secs(5),
        "failed fast, not at its 2 min timeout"
    );
    assert_eq!(*lock(&link.resets), [1], "the dead child is reaped");

    // The catalog waiter retries on the respawned child after the backoff.
    until(|| link.loads() == [1, 2]);
    registry.handle_incoming(Incoming::Event {
        generation: 2,
        event: SidecarEvent::Catalog {
            load_id: Some(2),
            catalog: json!({ "agents": [{ "id": "respawned" }] }),
            assets: std::collections::HashMap::new(),
            watchers: Vec::new(),
            failures: 0,
        },
    });
    let catalog = waiter.join().expect("waiter").expect("catalog");
    assert_eq!(catalog["agents"][0]["id"], "respawned");
}

#[test]
fn a_load_failure_reported_by_the_sidecar_wakes_waiters_without_a_timeout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_secs(3)));
    let waiter = {
        let registry = Arc::clone(&registry);
        thread::spawn(move || catalog_rpc(&registry))
    };
    until(|| link.loads() == [1]);
    registry.handle_incoming(Incoming::Event {
        generation: 1,
        event: SidecarEvent::LoadFailed {
            load_id: Some(1),
            error: Some("disk on fire".to_string()),
        },
    });
    // Retried once its 1s backoff passes, inside the caller's wait.
    until(|| link.loads() == [1, 2]);
    registry.handle_incoming(catalog_event(2, "recovered"));
    assert_eq!(
        waiter.join().expect("waiter").expect("catalog")["agents"][0]["id"],
        "recovered"
    );
}

#[test]
fn a_stalled_load_resets_the_child() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(
        dir.path(),
        Timing {
            load_wait: Duration::from_millis(200),
            load_stall: Duration::from_millis(20),
        },
    );
    let error = catalog_rpc(&registry).expect_err("nothing published");
    assert!(
        error.to_string().contains("published nothing"),
        "the timeout names the stall: {error}"
    );
    assert_eq!(*lock(&link.resets), [1]);
    assert_eq!(link.loads(), [1], "the retry waits for its backoff");
}

#[test]
fn a_poisoned_lock_does_not_brick_the_registry() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_secs(10)));
    let poisoner = Arc::clone(&registry);
    let _ = thread::spawn(move || {
        let _cache = poisoner.cache.lock().expect("cache");
        let _tracker = poisoner.tracker.lock().expect("tracker");
        panic!("poison both locks");
    })
    .join();
    assert!(registry.cache.is_poisoned());

    let waiter = {
        let registry = Arc::clone(&registry);
        thread::spawn(move || catalog_rpc(&registry))
    };
    until(|| link.loads() == [1]);
    registry.handle_incoming(catalog_event(1, "recovered"));
    assert_eq!(
        waiter.join().expect("waiter").expect("catalog")["agents"][0]["id"],
        "recovered"
    );
}

#[test]
fn ensuring_a_persisted_root_does_not_start_a_reload() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join(PLUGIN_ROOTS_FILE),
        serde_json::to_vec(&vec!["/project"]).expect("serialize roots"),
    )
    .expect("write roots");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_secs(10)));

    registry.ensure_root("/project").expect("existing root");

    assert!(
        link.loads().is_empty(),
        "idempotent registration must not reload the plugin sidecar"
    );
}

#[test]
fn a_new_root_waits_for_its_load_but_falls_back_to_the_cache_on_timeout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, link) = fake_registry(dir.path(), timing(Duration::from_millis(50)));
    let first = {
        let registry = Arc::clone(&registry);
        thread::spawn(move || catalog_rpc(&registry))
    };
    until(|| link.loads() == [1]);
    registry.handle_incoming(catalog_event(1, "global"));
    first.join().expect("caller").expect("catalog");

    registry
        .ensure_root("/slow-project")
        .expect("a slow load never fails the launch while a catalog is cached");
    assert_eq!(link.loads(), [1, 2]);
    assert_eq!(lock(&link.sent)[1]["roots"], json!(["/slow-project"]));
}

#[test]
fn resolves_unique_runtime_agent_watcher_for_existing_sessions() {
    let watchers = vec![watcher(
        "pragma.claude-code",
        "pragma.claude-code",
        "claude-code",
    )];

    let resolved = resolve_watcher(&watchers, "claude-code", None).expect("unique watcher");

    assert_eq!(resolved.agent_id, "pragma.claude-code");
}

#[test]
fn rejects_ambiguous_runtime_agent_watcher() {
    let watchers = vec![
        watcher("pragma.claude-code", "pragma.claude-code", "claude-code"),
        watcher("custom.claude-code", "custom.claude-code", "claude-code"),
    ];

    assert!(resolve_watcher(&watchers, "claude-code", None).is_none());
    assert_eq!(
        resolve_watcher(&watchers, "claude-code", Some("custom.claude-code"))
            .expect("plugin disambiguates")
            .agent_id,
        "custom.claude-code"
    );
}

fn watcher(plugin_id: &str, agent_id: &str, watcher_agent: &str) -> WatcherSpec {
    WatcherSpec {
        plugin_id: plugin_id.to_string(),
        agent_id: agent_id.to_string(),
        watcher_agent: watcher_agent.to_string(),
        main_path: "/plugin.mjs".to_string(),
        config: json!({}),
    }
}

#[test]
fn validates_lowercase_hex_sha256() {
    assert!(is_lowercase_hex_sha256(&"a".repeat(64)));
    assert!(is_lowercase_hex_sha256(&"0123456789abcdef".repeat(4)));
    assert!(
        !is_lowercase_hex_sha256(&"A".repeat(64)),
        "uppercase rejected"
    );
    assert!(!is_lowercase_hex_sha256("abc"), "wrong length rejected");
    assert!(
        !is_lowercase_hex_sha256(&"g".repeat(64)),
        "non-hex rejected"
    );
    assert!(!is_lowercase_hex_sha256("../etc/passwd"), "path rejected");
}

#[test]
fn parses_catalog_event() {
    let event: SidecarEvent = serde_json::from_str(
        r#"{"type":"catalog","loadId":3,"failures":1,"catalog":{"agents":[]},"assets":{"abc":{"path":"/x.svg","mime":"image/svg+xml"}}}"#,
    )
    .expect("catalog event must parse");
    assert!(matches!(
        event,
        SidecarEvent::Catalog {
            load_id: Some(3),
            failures: 1,
            ..
        }
    ));
    let legacy: SidecarEvent =
        serde_json::from_str(r#"{"type":"catalog","catalog":{"agents":[]}}"#)
            .expect("a catalog without a load id still parses");
    assert!(matches!(
        legacy,
        SidecarEvent::Catalog { load_id: None, .. }
    ));
    let failed: SidecarEvent =
        serde_json::from_str(r#"{"type":"loadFailed","loadId":2,"error":"boom"}"#)
            .expect("loadFailed must parse");
    assert!(matches!(
        failed,
        SidecarEvent::LoadFailed {
            load_id: Some(2),
            ..
        }
    ));
}

#[test]
fn serves_asset_bytes_without_reading_the_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, _) = fake_registry(dir.path(), timing(Duration::from_secs(1)));
    let hash = "a".repeat(64);
    lock(&registry.cache).assets.insert(
        hash.clone(),
        AssetEntry {
            // A path that never existed: an icon must still serve.
            path: "/gone/icon.svg".to_string(),
            mime: "image/svg+xml".to_string(),
            base64: Some("PHN2Zy8+".to_string()),
        },
    );
    let value = registry
        .read_asset(&json!({ "hash": hash }))
        .expect("asset must serve from carried bytes");
    assert_eq!(
        value.get("base64").and_then(|v| v.as_str()),
        Some("PHN2Zy8+")
    );
    assert_eq!(
        value.get("mime").and_then(|v| v.as_str()),
        Some("image/svg+xml")
    );
}

#[test]
fn parses_agent_resume_result() {
    let event: SidecarEvent = serde_json::from_str(
        r#"{"type":"agentResumeResult","requestId":"req-1","value":["claude","--resume","abc"]}"#,
    )
    .expect("resume result must parse");
    match event {
        SidecarEvent::AgentResumeResult {
            request_id, value, ..
        } => {
            assert_eq!(request_id, "req-1");
            assert_eq!(
                value.expect("argv"),
                ["claude", "--resume", "abc"],
                "the callback's full argv is carried verbatim"
            );
        }
        other => panic!("expected agentResumeResult, got {other:?}"),
    }

    let failed: SidecarEvent = serde_json::from_str(
        r#"{"type":"agentResumeResult","requestId":"req-2","error":"no launch.resume"}"#,
    )
    .expect("a resume error must parse");
    assert!(matches!(
        failed,
        SidecarEvent::AgentResumeResult { error: Some(_), .. }
    ));
}

#[test]
fn parses_usage_limits_event() {
    let event: SidecarEvent =
        serde_json::from_str(r#"{"type":"usageLimits","requestId":"req-1","providers":[]}"#)
            .expect("usage limits event must parse");
    assert!(matches!(event, SidecarEvent::UsageLimits { .. }));
}

#[test]
fn gateway_credentials_require_a_real_port_and_token() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, _) = fake_registry(dir.path(), timing(Duration::from_secs(1)));
    let discovery = dir
        .path()
        .join(pragma_constants::CONSTANTS.gateway.discovery_file.as_str());
    assert!(
        registry.gateway_credentials().is_none(),
        "missing discovery file yields no credentials"
    );
    std::fs::write(&discovery, r#"{"port":0,"token":""}"#).expect("write discovery");
    assert!(
        registry.gateway_credentials().is_none(),
        "zero port / empty token yields no credentials"
    );
    std::fs::write(&discovery, r#"{"port":4242,"token":"abc"}"#).expect("write discovery");
    assert_eq!(
        registry.gateway_credentials(),
        Some(("http://127.0.0.1:4242".to_string(), "abc".to_string()))
    );
}

#[test]
fn caches_empty_catalog_before_any_publish() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, _) = fake_registry(dir.path(), timing(Duration::from_secs(1)));
    assert_eq!(registry.cached_catalog(), json!({ "agents": [] }));
}

#[test]
fn read_asset_rejects_a_bad_hash() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (registry, _) = fake_registry(dir.path(), timing(Duration::from_secs(1)));
    let result = registry.handle_rpc(&json!({
        "action": "readAsset",
        "hash": "../../etc/passwd",
    }));
    assert!(result.is_err());
}

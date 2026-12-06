//! Self-exit for a gateway nobody can reach any more.
//!
//! A gateway outlives the desktop window on purpose, which also lets it
//! outlive its usefulness: one left behind by an older build kept running
//! against a newer server for a week, answering nothing but "protocol version
//! mismatch" and logging it twice every two seconds. The watchdog ends such a
//! process. It never touches any other process, and it never starts or stops
//! a server: the desktop that owns the socket starts a matching gateway.
//!
//! A gateway exits when, on consecutive checks:
//! - **it is superseded**: `gateway.json` is gone or names another pid, so no
//!   client can discover it; or
//! - **its server speaks another protocol**: the server was replaced by a
//!   different build, so every request this gateway forwards would fail.
//!
//! A server that is merely unreachable (restarting) is neither: the gateway
//! waits for it.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::auth::read_discovery;
use crate::client::GatewayClient;
use crate::error::GatewayError;

/// How often the watchdog checks.
const CHECK_INTERVAL: Duration = Duration::from_secs(10);
/// Consecutive "superseded" checks before exiting (a successor removes and
/// rewrites the file, so one missing read is not enough).
const SUPERSEDED_CHECKS: u32 = 2;
/// Consecutive protocol-mismatch checks before exiting.
const MISMATCH_CHECKS: u32 = 6;

/// Who `gateway.json` says is serving the socket.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Ownership {
    /// This process.
    Ours,
    /// Missing, unreadable, or naming another process.
    Lost,
}

/// What asking the server for its protocol version found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Protocol {
    Matches,
    Mismatch,
    /// The server could not be reached; says nothing either way.
    Unknown,
}

/// Consecutive-check counters.
#[derive(Debug, Default)]
struct Watch {
    lost: u32,
    mismatched: u32,
}

impl Watch {
    /// Folds in one check, returning the reason to exit once it is settled.
    fn observe(&mut self, ownership: Ownership, protocol: Protocol) -> Option<&'static str> {
        self.lost = match ownership {
            Ownership::Ours => 0,
            Ownership::Lost => self.lost + 1,
        };
        self.mismatched = match protocol {
            Protocol::Matches => 0,
            Protocol::Mismatch => self.mismatched + 1,
            Protocol::Unknown => self.mismatched,
        };
        if self.lost >= SUPERSEDED_CHECKS {
            Some("gateway.json no longer names this gateway")
        } else if self.mismatched >= MISMATCH_CHECKS {
            Some("pragma-server now speaks a different protocol version")
        } else {
            None
        }
    }
}

/// Starts the watchdog thread for the gateway with process id `pid`.
pub fn start(discovery_path: PathBuf, pid: u32, client: GatewayClient) {
    let spawned = thread::Builder::new()
        .name("gateway-watchdog".to_string())
        .spawn(move || {
            let mut watch = Watch::default();
            loop {
                thread::sleep(CHECK_INTERVAL);
                let ownership = ownership(&discovery_path, pid);
                let protocol = match client.ensure_protocol() {
                    Ok(()) => Protocol::Matches,
                    Err(GatewayError::ProtocolMismatch { .. }) => Protocol::Mismatch,
                    Err(_) => Protocol::Unknown,
                };
                if let Some(reason) = watch.observe(ownership, protocol) {
                    eprintln!("pragma-gateway exiting: {reason}");
                    std::process::exit(0);
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("could not start the gateway watchdog: {error}");
    }
}

fn ownership(discovery_path: &Path, pid: u32) -> Ownership {
    match read_discovery(discovery_path) {
        Ok(discovery) if discovery.pid == pid => Ownership::Ours,
        _ => Ownership::Lost,
    }
}

#[cfg(test)]
mod tests {
    use super::{ownership, Ownership, Protocol, Watch, MISMATCH_CHECKS};
    use crate::auth::{write_discovery, GatewayDiscovery};

    #[test]
    fn exits_once_superseded_on_consecutive_checks() {
        let mut watch = Watch::default();
        assert_eq!(watch.observe(Ownership::Lost, Protocol::Matches), None);
        assert_eq!(watch.observe(Ownership::Ours, Protocol::Matches), None);
        assert_eq!(watch.observe(Ownership::Lost, Protocol::Matches), None);
        assert!(watch.observe(Ownership::Lost, Protocol::Matches).is_some());
    }

    #[test]
    fn exits_on_a_persistent_protocol_mismatch_only() {
        let mut watch = Watch::default();
        for _ in 1..MISMATCH_CHECKS {
            assert_eq!(watch.observe(Ownership::Ours, Protocol::Mismatch), None);
            // An unreachable server neither confirms nor clears the mismatch.
            assert_eq!(watch.observe(Ownership::Ours, Protocol::Unknown), None);
        }
        assert!(watch.observe(Ownership::Ours, Protocol::Mismatch).is_some());
    }

    #[test]
    fn an_unreachable_server_never_ends_the_gateway() {
        let mut watch = Watch::default();
        for _ in 0..100 {
            assert_eq!(watch.observe(Ownership::Ours, Protocol::Unknown), None);
        }
    }

    #[test]
    fn ownership_follows_the_discovery_pid() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("gateway.json");
        assert_eq!(ownership(&path, 7), Ownership::Lost);
        write_discovery(
            &path,
            &GatewayDiscovery {
                port: 1,
                token: "token".to_string(),
                local_token: None,
                pid: 7,
                protocol_version: "1".to_string(),
                instance_id: None,
            },
        )
        .expect("write discovery");
        assert_eq!(ownership(&path, 7), Ownership::Ours);
        assert_eq!(ownership(&path, 8), Ownership::Lost);
    }
}

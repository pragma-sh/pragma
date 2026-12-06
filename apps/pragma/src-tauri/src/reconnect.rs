//! Supervised reconnect loops for the desktop's long-lived host subscriptions.
//!
//! Every bridge that holds a stream open to `pragma-server` (agent status,
//! fanouts, automations, the controller channel, computer activity) used to
//! retry on a fixed 500 ms timer and log a warning on every attempt. While the
//! server was being replaced that was six threads each calling
//! `connect_with_spawn` twice a second — each one free to start a server — and
//! a log line per attempt. This module owns the loop instead:
//!
//! - **Exponential backoff with jitter.** Retries start at
//!   [`SUBSCRIPTION_RECONNECT`]'s `initial` delay, double up to its `max`, and
//!   carry ±25% jitter so bridges a restart dropped together do not reconnect
//!   in the same instant.
//! - **Backoff only resets after a stable session.** A stream that connects and
//!   then drops at once keeps backing off, so a server that accepts and hangs up
//!   can never drive a hot loop.
//! - **Logs on state change.** The first failure of a streak is a warning, the
//!   recovery is one info line, and repeats in between are debug-level.

use std::thread;
use std::time::{Duration, Instant};

use rand::Rng;

/// Backoff bounds for one supervised connection.
#[derive(Clone, Copy, Debug)]
pub struct ReconnectPolicy {
    /// Delay before the first retry of a failure streak.
    pub initial: Duration,
    /// Ceiling for one retry delay.
    pub max: Duration,
    /// A session connected at least this long resets the backoff.
    pub stable_after: Duration,
}

/// The policy every desktop subscription bridge uses.
pub const SUBSCRIPTION_RECONNECT: ReconnectPolicy = ReconnectPolicy {
    initial: Duration::from_millis(500),
    max: Duration::from_secs(30),
    stable_after: Duration::from_secs(10),
};

/// What a connection attempt reports back to its supervisor.
pub struct Link {
    connected_at: Option<Instant>,
}

impl Link {
    /// Marks the subscription as established (its handshake was accepted).
    /// Call it once per attempt, right after the server acknowledged the
    /// request; the supervisor logs the recovery and times the session from
    /// here.
    pub fn connected(&mut self) {
        self.connected_at = Some(Instant::now());
    }
}

/// Runs `connect_once` on a named thread for as long as the app runs,
/// reconnecting with [`SUBSCRIPTION_RECONNECT`] whenever it returns.
///
/// `connect_once` should block for the lifetime of one connection and return
/// the reason it ended; it calls [`Link::connected`] once the subscription is
/// established.
pub fn spawn_supervised<F>(name: &'static str, connect_once: F)
where
    F: FnMut(&mut Link) -> Result<(), String> + Send + 'static,
{
    let spawned = thread::Builder::new()
        .name(format!("pragma-{name}"))
        .spawn(move || {
            supervise(name, SUBSCRIPTION_RECONNECT, connect_once, |delay| {
                thread::sleep(delay);
                true
            });
        });
    if let Err(error) = spawned {
        log::error!("{name}: could not start its reconnect thread: {error}");
    }
}

/// The reconnect loop. `sleep` waits out one backoff delay and returns whether
/// to keep going (always `true` in the app; tests stop the loop with it).
fn supervise<F, S>(name: &str, policy: ReconnectPolicy, mut connect_once: F, mut sleep: S)
where
    F: FnMut(&mut Link) -> Result<(), String>,
    S: FnMut(Duration) -> bool,
{
    let mut failures: u32 = 0;
    let mut last_error = String::new();
    loop {
        let mut link = Link { connected_at: None };
        let error = match connect_once(&mut link) {
            Ok(()) => "stream ended".to_string(),
            Err(error) => error,
        };
        if let Some(connected_at) = link.connected_at {
            if failures > 0 {
                log::info!("{name} reconnected after {failures} failed attempt(s)");
            }
            if connected_at.elapsed() >= policy.stable_after {
                failures = 0;
            }
        }
        failures = failures.saturating_add(1);
        let delay = retry_delay(policy, failures, rand::thread_rng().gen_range(0.0..1.0));
        if failures == 1 {
            log::warn!("{name} disconnected: {error}; reconnecting in {delay:?}");
        } else if error != last_error {
            log::warn!("{name} still disconnected: {error}; retrying in {delay:?}");
        } else {
            log::debug!("{name} still disconnected (attempt {failures}); retrying in {delay:?}");
        }
        last_error = error;
        if !sleep(delay) {
            return;
        }
    }
}

/// Delay before retry `failures` (1-based): exponential from `initial`, capped
/// at `max`, scaled by a jitter factor in `[0.75, 1.25)` from `unit` in `[0, 1)`.
#[must_use]
pub fn retry_delay(policy: ReconnectPolicy, failures: u32, unit: f64) -> Duration {
    let exponent = failures.saturating_sub(1).min(16);
    let base = policy
        .initial
        .saturating_mul(1_u32 << exponent)
        .min(policy.max);
    base.mul_f64(0.75 + unit.clamp(0.0, 1.0) * 0.5)
        .min(policy.max)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{retry_delay, supervise, ReconnectPolicy};

    const POLICY: ReconnectPolicy = ReconnectPolicy {
        initial: Duration::from_millis(100),
        max: Duration::from_secs(2),
        stable_after: Duration::ZERO,
    };

    #[test]
    fn delays_double_and_stop_at_the_cap() {
        assert_eq!(retry_delay(POLICY, 1, 0.5), Duration::from_millis(100));
        assert_eq!(retry_delay(POLICY, 2, 0.5), Duration::from_millis(200));
        assert_eq!(retry_delay(POLICY, 3, 0.5), Duration::from_millis(400));
        assert_eq!(retry_delay(POLICY, 40, 0.999), POLICY.max);
    }

    #[test]
    fn jitter_stays_within_a_quarter() {
        assert_eq!(retry_delay(POLICY, 1, 0.0), Duration::from_millis(75));
        assert!(retry_delay(POLICY, 1, 0.999) <= Duration::from_millis(125));
    }

    #[test]
    fn failing_connections_back_off_instead_of_hot_looping() {
        let mut delays = Vec::new();
        supervise(
            "test",
            POLICY,
            |_| Err("connection refused".to_string()),
            |delay| {
                delays.push(delay);
                delays.len() < 5
            },
        );
        assert_eq!(delays.len(), 5);
        // The fifth base is 1.6 s; even its lowest jitter is far above the
        // first retry, so the loop never collapses back to the minimum.
        assert!(delays[0] <= Duration::from_millis(125));
        assert!(delays[4] >= Duration::from_millis(1200));
    }

    #[test]
    fn a_stable_session_resets_the_backoff() {
        let mut attempts = 0;
        let mut delays = Vec::new();
        supervise(
            "test",
            POLICY,
            |link| {
                attempts += 1;
                if attempts == 4 {
                    // `stable_after` is zero, so any established session counts.
                    link.connected();
                }
                Err("dropped".to_string())
            },
            |delay| {
                delays.push(delay);
                delays.len() < 5
            },
        );
        // The fourth attempt connected, so the fifth wait starts over.
        assert!(delays[3] <= Duration::from_millis(125));
        assert!(delays[2] >= Duration::from_millis(300));
    }

    #[test]
    fn a_session_that_drops_at_once_keeps_backing_off() {
        let policy = ReconnectPolicy {
            stable_after: Duration::from_secs(60),
            ..POLICY
        };
        let mut delays = Vec::new();
        supervise(
            "test",
            policy,
            |link| {
                link.connected();
                Err("hung up".to_string())
            },
            |delay| {
                delays.push(delay);
                delays.len() < 4
            },
        );
        assert!(delays[3] >= Duration::from_millis(600));
    }
}

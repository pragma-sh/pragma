//! Reconnect pacing and state-change logging for the gateway's long-lived
//! upstream streams.
//!
//! The push threads hold the host's agent and workspace streams open forever.
//! While the server is down they used to retry every two seconds and print a
//! line per attempt — a stale gateway left running against a replaced server
//! wrote close to a gigabyte of the same two lines. Retries now back off
//! exponentially with jitter, and a streak of identical failures is logged
//! once when it starts and once when it ends.

use std::time::{Duration, Instant};

use rand::Rng;

/// Exponential backoff with ±25% jitter that resets after a stable session.
#[derive(Debug)]
pub struct Backoff {
    initial: Duration,
    max: Duration,
    stable_after: Duration,
    failures: u32,
}

impl Backoff {
    /// Backoff starting at `initial`, capped at `max`; a session that stayed
    /// up for `stable_after` resets it.
    #[must_use]
    pub const fn new(initial: Duration, max: Duration, stable_after: Duration) -> Self {
        Self {
            initial,
            max,
            stable_after,
            failures: 0,
        }
    }

    /// Records that a session ended after running since `started` and returns
    /// how long to wait before the next attempt.
    pub fn next_delay(&mut self, started: Instant) -> Duration {
        if started.elapsed() >= self.stable_after {
            self.failures = 0;
        }
        self.failures = self.failures.saturating_add(1);
        self.delay_for(self.failures, rand::thread_rng().gen_range(0.0..1.0))
    }

    /// Consecutive failed sessions in the current streak.
    #[cfg(test)]
    #[must_use]
    pub const fn failures(&self) -> u32 {
        self.failures
    }

    fn delay_for(&self, failures: u32, unit: f64) -> Duration {
        let exponent = failures.saturating_sub(1).min(16);
        let base = self.initial.saturating_mul(1_u32 << exponent).min(self.max);
        base.mul_f64(0.75 + unit.clamp(0.0, 1.0) * 0.5)
            .min(self.max)
    }
}

/// Logs a stream of outcomes only when they change: the first failure of a
/// streak, a different failure, and the recovery.
#[derive(Debug)]
pub struct TransitionLog {
    name: &'static str,
    last_error: Option<String>,
}

impl TransitionLog {
    /// A log for the stream called `name`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            last_error: None,
        }
    }

    /// Records a failure, returning the line to print when it is news.
    pub fn failed(&mut self, error: &str) -> Option<String> {
        if self.last_error.as_deref() == Some(error) {
            return None;
        }
        self.last_error = Some(error.to_string());
        Some(format!("{}: {error}", self.name))
    }

    /// Records a success, returning the recovery line after a failure streak.
    pub fn recovered(&mut self) -> Option<String> {
        self.last_error
            .take()
            .map(|_| format!("{}: reconnected", self.name))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Backoff, TransitionLog};

    fn backoff() -> Backoff {
        Backoff::new(
            Duration::from_secs(1),
            Duration::from_secs(60),
            Duration::from_secs(30),
        )
    }

    #[test]
    fn doubles_with_bounded_jitter_and_caps() {
        let backoff = backoff();
        assert_eq!(backoff.delay_for(1, 0.5), Duration::from_secs(1));
        assert_eq!(backoff.delay_for(3, 0.5), Duration::from_secs(4));
        assert_eq!(backoff.delay_for(1, 0.0), Duration::from_millis(750));
        assert_eq!(backoff.delay_for(30, 0.999), Duration::from_secs(60));
    }

    #[test]
    fn short_sessions_keep_backing_off() {
        let mut backoff = backoff();
        for _ in 0..5 {
            backoff.next_delay(Instant::now());
        }
        assert_eq!(backoff.failures(), 5);
    }

    #[test]
    fn a_stable_session_resets_the_streak() {
        let mut backoff = Backoff::new(
            Duration::from_secs(1),
            Duration::from_secs(60),
            Duration::ZERO,
        );
        backoff.next_delay(Instant::now());
        backoff.next_delay(Instant::now());
        assert_eq!(backoff.failures(), 1);
    }

    #[test]
    fn logs_only_state_changes() {
        let mut log = TransitionLog::new("push");
        assert_eq!(log.recovered(), None);
        assert_eq!(log.failed("refused").as_deref(), Some("push: refused"));
        assert_eq!(log.failed("refused"), None);
        assert_eq!(log.failed("reset").as_deref(), Some("push: reset"));
        assert_eq!(log.recovered().as_deref(), Some("push: reconnected"));
        assert_eq!(log.recovered(), None);
    }
}

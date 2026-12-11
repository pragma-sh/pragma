//! Shared rules for supervising sidecars and periodic jobs.
//!
//! Every supervisor in this server retries something that can fail — a
//! sidecar that will not start, a watcher bundle that is gone, a plugin call
//! that refuses — on a timer. Retried naively, a permanent failure costs a
//! spawn and a log line every tick for the life of the server, which is how the
//! server log grew to tens of megabytes of one repeated sentence. Three pieces
//! keep that bounded, and every supervisor uses the same ones:
//!
//! - [`Backoff`]: exponential retry delay with a cap, and a circuit-breaker
//!   state for failures that are known to be permanent until something outside
//!   the server changes (a missing binary or bundle), which re-checks only at
//!   the slow cap rate.
//! - [`LogGate`]: decides **whether** a line is worth emitting — once when a
//!   failure starts or changes, again at most every so often while it persists
//!   (with a count of what was suppressed), and once on recovery. It returns
//!   the line instead of printing it, so it composes with whatever logger the
//!   caller uses; [`LogGate::failure`] and [`LogGate::recovered`] are the
//!   `eprintln!` conveniences.
//! - [`lock`]: takes a mutex even if a panicking thread poisoned it. The state
//!   these supervisors guard (child maps, counters, caches) stays valid after a
//!   panic elsewhere, so refusing it forever would disable a subsystem for the
//!   rest of the server's life over one bad request.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Starts a named thread, returning an error instead of panicking when the
/// system cannot create one.
///
/// `std::thread::spawn` panics on failure, and a release build aborts on any
/// panic — so under thread or memory exhaustion one more supervisor thread
/// would take down every terminal. Callers decide what a missing thread costs.
pub fn spawn_thread<F>(name: &str, body: F) -> std::io::Result<std::thread::JoinHandle<()>>
where
    F: FnOnce() + Send + 'static,
{
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(body)
}

/// Locks `mutex`, recovering the guard if another thread panicked while
/// holding it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Exponential retry delay with a cap and a circuit-breaker state.
#[derive(Debug, Clone)]
pub struct Backoff {
    base: Duration,
    max: Duration,
    failures: u32,
    retry_at: Option<Instant>,
    open: bool,
}

impl Backoff {
    /// A backoff whose first retry waits `base`, doubling up to `max`.
    #[must_use]
    pub const fn new(base: Duration, max: Duration) -> Self {
        Self {
            base,
            max,
            failures: 0,
            retry_at: None,
            open: false,
        }
    }

    /// Whether an attempt may run now.
    #[must_use]
    pub fn ready(&self, now: Instant) -> bool {
        self.retry_at.is_none_or(|retry_at| now >= retry_at)
    }

    /// Records a transient failure and returns the delay before the next try.
    pub fn failed(&mut self, now: Instant) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let exponent = self.failures.saturating_sub(1).min(16);
        let delay = self
            .base
            .saturating_mul(1_u32 << exponent)
            .min(self.max)
            .max(self.base.min(self.max));
        self.retry_at = Some(now + delay);
        delay
    }

    /// Records a failure that will not fix itself (a missing binary): opens the
    /// circuit, so the next try waits the full cap. Returns whether the circuit
    /// was closed before, i.e. whether this is news worth logging.
    pub fn tripped(&mut self, now: Instant) -> bool {
        self.failures = self.failures.saturating_add(1);
        self.retry_at = Some(now + self.max);
        !std::mem::replace(&mut self.open, true)
    }

    /// Records a success. Returns whether anything had failed before, i.e.
    /// whether this is a recovery worth logging.
    pub fn succeeded(&mut self) -> bool {
        let was_failing = self.failures > 0 || self.open;
        self.failures = 0;
        self.retry_at = None;
        self.open = false;
        was_failing
    }

    /// Consecutive failures since the last success.
    #[must_use]
    pub const fn failures(&self) -> u32 {
        self.failures
    }

    /// Whether the circuit is open (a permanent failure is being waited out).
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Time left before the next attempt may run.
    #[must_use]
    pub fn remaining(&self, now: Instant) -> Duration {
        self.retry_at.map_or(Duration::ZERO, |retry_at| {
            retry_at.saturating_duration_since(now)
        })
    }
}

/// What a [`LogGate`] remembers about one failing key.
#[derive(Debug)]
struct GateEntry {
    message: String,
    logged_at: Instant,
    suppressed: u64,
}

/// De-duplicates repeated failure lines per key.
#[derive(Debug)]
pub struct LogGate {
    repeat_every: Duration,
    entries: Mutex<HashMap<String, GateEntry>>,
}

impl LogGate {
    /// A gate that re-emits an unchanged failure at most once per `repeat_every`.
    #[must_use]
    pub fn new(repeat_every: Duration) -> Self {
        Self {
            repeat_every,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// The line to emit for `message` under `key` at `now`, or `None` when it
    /// repeats a line emitted less than `repeat_every` ago. A re-emitted line
    /// says how many repeats it stood in for.
    ///
    /// Keep variable detail (elapsed times, counters) out of `message`, or
    /// every occurrence reads as a change.
    pub fn should_log(&self, key: &str, message: &str, now: Instant) -> Option<String> {
        let mut entries = lock(&self.entries);
        match entries.get_mut(key) {
            Some(entry) if entry.message == message => {
                if now.saturating_duration_since(entry.logged_at) < self.repeat_every {
                    entry.suppressed = entry.suppressed.saturating_add(1);
                    return None;
                }
                let suppressed = std::mem::take(&mut entry.suppressed);
                entry.logged_at = now;
                Some(if suppressed == 0 {
                    message.to_string()
                } else {
                    format!("{message} (repeated {suppressed} more times)")
                })
            }
            _ => {
                entries.insert(
                    key.to_string(),
                    GateEntry {
                        message: message.to_string(),
                        logged_at: now,
                        suppressed: 0,
                    },
                );
                Some(message.to_string())
            }
        }
    }

    /// Forgets `key`. Returns whether it had been failing, i.e. whether a
    /// recovery line is worth emitting.
    pub fn clear(&self, key: &str) -> bool {
        lock(&self.entries).remove(key).is_some()
    }

    /// Forgets every key `keep` rejects, so the gate does not grow with keys
    /// (sessions, logins) that no longer exist.
    pub fn retain(&self, mut keep: impl FnMut(&str) -> bool) {
        lock(&self.entries).retain(|key, _| keep(key));
    }

    /// Emits `message` to stderr if [`Self::should_log`] allows it now.
    pub fn failure(&self, key: &str, message: &str) {
        if let Some(line) = self.should_log(key, message, Instant::now()) {
            eprintln!("{line}");
        }
    }

    /// Emits `message` to stderr if `key` had been failing, and forgets it.
    pub fn recovered(&self, key: &str, message: &str) {
        if self.clear(key) {
            eprintln!("{message}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::{lock, Backoff, LogGate};

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn backoff_doubles_up_to_the_cap_and_resets_on_success() {
        let now = Instant::now();
        let mut backoff = Backoff::new(SECOND, SECOND * 10);
        assert!(backoff.ready(now));
        assert_eq!(backoff.failed(now), SECOND);
        assert!(!backoff.ready(now));
        assert!(backoff.ready(now + SECOND));
        assert_eq!(backoff.failed(now), SECOND * 2);
        assert_eq!(backoff.failed(now), SECOND * 4);
        assert_eq!(backoff.failed(now), SECOND * 8);
        assert_eq!(backoff.failed(now), SECOND * 10);
        for _ in 0..100 {
            assert_eq!(
                backoff.failed(now),
                SECOND * 10,
                "never overflows past the cap"
            );
        }
        assert!(
            backoff.succeeded(),
            "a success after failures is a recovery"
        );
        assert!(backoff.ready(now));
        assert!(!backoff.succeeded(), "a second success is not news");
    }

    #[test]
    fn a_tripped_circuit_waits_the_full_cap_and_reports_only_its_opening() {
        let now = Instant::now();
        let mut backoff = Backoff::new(SECOND, SECOND * 60);
        assert!(backoff.tripped(now), "opening the circuit is news");
        assert!(backoff.is_open());
        assert!(!backoff.ready(now + SECOND * 59));
        assert!(backoff.ready(now + SECOND * 60));
        assert!(!backoff.tripped(now), "staying open is not");
        assert_eq!(backoff.remaining(now), SECOND * 60);
        assert!(backoff.succeeded());
        assert!(!backoff.is_open());
    }

    #[test]
    fn log_gate_emits_once_then_rate_limits_with_a_count() {
        let gate = LogGate::new(SECOND * 60);
        let now = Instant::now();
        assert_eq!(
            gate.should_log("k", "broken", now).as_deref(),
            Some("broken")
        );
        assert_eq!(gate.should_log("k", "broken", now + SECOND), None);
        assert_eq!(gate.should_log("k", "broken", now + SECOND * 2), None);
        assert_eq!(
            gate.should_log("k", "broken", now + SECOND * 61).as_deref(),
            Some("broken (repeated 2 more times)")
        );
        // A changed message is news immediately.
        assert_eq!(
            gate.should_log("k", "broken differently", now + SECOND * 62)
                .as_deref(),
            Some("broken differently")
        );
        // Keys are independent.
        assert!(gate
            .should_log("other", "broken", now + SECOND * 62)
            .is_some());
    }

    #[test]
    fn log_gate_reports_recovery_only_after_a_failure() {
        let gate = LogGate::new(SECOND);
        assert!(!gate.clear("k"));
        let _ = gate.should_log("k", "down", Instant::now());
        assert!(gate.clear("k"));
        assert!(!gate.clear("k"));
    }

    #[test]
    fn log_gate_retain_prunes_gone_keys() {
        let gate = LogGate::new(SECOND);
        let now = Instant::now();
        let _ = gate.should_log("keep", "x", now);
        let _ = gate.should_log("drop", "x", now);
        gate.retain(|key| key == "keep");
        assert!(gate.clear("keep"));
        assert!(!gate.clear("drop"));
    }

    #[test]
    fn lock_recovers_a_poisoned_mutex() {
        let shared = Arc::new(Mutex::new(1));
        let poisoner = Arc::clone(&shared);
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.lock().expect("lock");
            panic!("poison it");
        })
        .join();
        assert!(shared.is_poisoned());
        *lock(&shared) += 1;
        assert_eq!(*lock(&shared), 2);
    }
}

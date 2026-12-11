//! The catalog load state machine: which `load` is in flight, which one last
//! settled, and when a failed or degraded one may be retried.
//!
//! Pure bookkeeping with the clock passed in, so every transition is unit
//! testable without a sidecar. The rules it enforces:
//!
//! - **One load per input.** A caller whose input matches the load already in
//!   flight shares it instead of sending another, so concurrent callers never
//!   stack reloads.
//! - **A late publish still counts.** A caller giving up on a slow load does not
//!   cancel or forget it: whenever its catalog arrives, it settles the state.
//! - **Failures back off.** A load that could not be sent, died with its child,
//!   stalled, or was reported failed is retried after an exponential delay, not
//!   by the next caller that happens along.
//! - **Degraded catalogs refresh.** A catalog published while some agents failed
//!   to resolve is served, and re-loaded a bounded number of times with backoff.

use std::time::{Duration, Instant};

use crate::sidecar::supervise::Backoff;

/// First retry delay after a failed load; doubles per consecutive failure.
const RETRY_BASE: Duration = Duration::from_secs(1);
/// Longest retry delay after failed loads.
const RETRY_MAX: Duration = Duration::from_mins(1);
/// First refresh delay after a degraded publish; doubles per degraded publish.
const DEGRADED_REFRESH_BASE: Duration = Duration::from_secs(30);
/// Longest refresh delay after a degraded publish.
const DEGRADED_REFRESH_MAX: Duration = Duration::from_mins(8);
/// Degraded publishes in a row that still schedule a refresh. A plugin that is
/// broken for good stops costing provider runs after this many.
const DEGRADED_REFRESH_LIMIT: u32 = 5;

/// Everything a `load` is sent with that decides what it resolves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LoadKey {
    /// The sidecar child the load went to; a respawned child has loaded nothing.
    pub generation: u64,
    pub roots: Vec<String>,
    /// Gateway `(url, token)` the sidecar's model providers call through.
    pub gateway: Option<(String, String)>,
}

impl LoadKey {
    /// Whether a load sent with `loaded` answers a caller wanting `self`. A
    /// load *with* gateway credentials still answers once the discovery file
    /// is momentarily gone (a gateway restart): downgrading to a credential-less
    /// load would only drop gateway-dependent agents.
    fn satisfied_by(&self, loaded: &LoadKey) -> bool {
        self.generation == loaded.generation
            && self.roots == loaded.roots
            && (self.gateway.is_none() || self.gateway == loaded.gateway)
    }
}

/// What a caller should do next for the input it wants.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// A load for this input has settled.
    Fresh,
    /// A load for this input is in flight: wait for it, do not send another.
    InFlight,
    /// Send `load` with this id now; it is recorded as in flight.
    Start(u64),
    /// The settled catalog stands, but send this background refresh (its
    /// result is not worth waiting for).
    Refresh(u64),
    /// A load is needed, but failures put the next attempt at this instant.
    Backoff(Instant),
}

#[derive(Debug)]
struct InFlight {
    id: u64,
    key: LoadKey,
    sent_at: Instant,
}

#[derive(Debug)]
struct Settled {
    id: u64,
    key: LoadKey,
}

/// The load bookkeeping. `epoch` changes on every transition a waiter could be
/// waiting for, so a condition variable keyed on it never misses one.
#[derive(Debug)]
pub(super) struct LoadTracker {
    next_id: u64,
    in_flight: Option<InFlight>,
    settled: Option<Settled>,
    /// Consecutive failed loads and when the next may be sent.
    retry: Backoff,
    /// Consecutive degraded publishes and when the next refresh is due.
    degraded: Backoff,
    last_error: Option<String>,
    epoch: u64,
}

impl LoadTracker {
    /// A tracker whose first load gets id 1.
    pub fn new() -> Self {
        Self {
            next_id: 1,
            in_flight: None,
            settled: None,
            retry: Backoff::new(RETRY_BASE, RETRY_MAX),
            degraded: Backoff::new(DEGRADED_REFRESH_BASE, DEGRADED_REFRESH_MAX),
            last_error: None,
            epoch: 0,
        }
    }

    /// The id the next load will get. A caller that needs a load sent *after*
    /// it arrived (an explicit reload) passes this as `min_id` to [`Self::next`].
    pub fn upcoming_id(&self) -> u64 {
        self.next_id
    }

    /// Changes whenever a load settles, fails, or publishes.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Why the most recent load failed, for a caller's timeout message.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Whether the child of `generation` has been sent any load at all: enough
    /// for a correlated request, which waits only for plugins to import.
    pub fn has_load_on(&self, generation: u64) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|load| load.key.generation == generation)
            || self
                .settled
                .as_ref()
                .is_some_and(|load| load.key.generation == generation)
    }

    /// Decides the next step for a caller wanting `desired`, recording a load
    /// as in flight when it says to send one. Only loads with an id of at least
    /// `min_id` count as satisfying the caller.
    pub fn next(&mut self, desired: &LoadKey, min_id: u64, now: Instant) -> Next {
        let settled = self
            .settled
            .as_ref()
            .is_some_and(|load| load.id >= min_id && desired.satisfied_by(&load.key));
        if settled {
            let refresh_due = (1..=DEGRADED_REFRESH_LIMIT).contains(&self.degraded.failures())
                && self.degraded.ready(now);
            if !refresh_due || self.in_flight.is_some() || !self.retry.ready(now) {
                return Next::Fresh;
            }
            return Next::Refresh(self.begin(desired, now));
        }
        if self
            .in_flight
            .as_ref()
            .is_some_and(|load| load.id >= min_id && desired.satisfied_by(&load.key))
        {
            return Next::InFlight;
        }
        if !self.retry.ready(now) {
            return Next::Backoff(now + self.retry.remaining(now));
        }
        Next::Start(self.begin(desired, now))
    }

    fn begin(&mut self, key: &LoadKey, now: Instant) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.in_flight = Some(InFlight {
            id,
            key: key.clone(),
            sent_at: now,
        });
        id
    }

    /// The load `id` actually reached the child of `generation` (the child it
    /// was meant for had died and was respawned on send).
    pub fn retarget(&mut self, id: u64, generation: u64) {
        if let Some(load) = self.in_flight.as_mut().filter(|load| load.id == id) {
            load.key.generation = generation;
        }
    }

    /// A catalog arrived from the child of `generation`. It settles the load
    /// it answers — named by `load_id`, or, from a sidecar that does not echo
    /// ids, whatever load is in flight on that child. `failures` counts agents
    /// that did not resolve; a non-zero count schedules a refresh. Returns
    /// whether a load settled.
    pub fn published(
        &mut self,
        load_id: Option<u64>,
        generation: u64,
        failures: u32,
        now: Instant,
    ) -> bool {
        self.epoch += 1;
        let answers_in_flight = self.in_flight.as_ref().is_some_and(|load| match load_id {
            Some(id) => load.id == id,
            None => load.key.generation == generation,
        });
        if answers_in_flight {
            if let Some(load) = self.in_flight.take() {
                self.settled = Some(Settled {
                    id: load.id,
                    key: load.key,
                });
            }
            self.retry.succeeded();
            self.last_error = None;
            self.note_degraded(failures, now);
            return true;
        }
        // A follow-up publish for the settled load (slow work finishing late)
        // updates how degraded it is.
        if load_id.is_some() && self.settled.as_ref().map(|load| load.id) == load_id {
            self.note_degraded(failures, now);
        }
        false
    }

    fn note_degraded(&mut self, failures: u32, now: Instant) {
        if failures == 0 {
            self.degraded.succeeded();
        } else {
            self.degraded.failed(now);
        }
    }

    /// The load `id` failed (could not be sent, or the sidecar reported it
    /// failed). Returns whether it was the load in flight.
    pub fn load_failed(&mut self, id: Option<u64>, error: String, now: Instant) -> bool {
        let matches = self
            .in_flight
            .as_ref()
            .is_some_and(|load| id.is_none_or(|id| load.id == id));
        if matches {
            self.in_flight = None;
            self.record_failure(error, now);
        }
        matches
    }

    /// The child of `generation` exited: a load in flight on it is lost.
    pub fn child_exited(&mut self, generation: u64, now: Instant) -> bool {
        if self
            .in_flight
            .as_ref()
            .is_some_and(|load| load.key.generation == generation)
        {
            self.in_flight = None;
            self.record_failure("plugins sidecar exited during load".to_string(), now);
            return true;
        }
        self.epoch += 1;
        false
    }

    /// A load in flight for longer than `stall` without publishing: the child
    /// is wedged. Records the failure and returns the child to reset.
    pub fn take_stalled(&mut self, stall: Duration, now: Instant) -> Option<u64> {
        let load = self
            .in_flight
            .as_ref()
            .filter(|load| now.saturating_duration_since(load.sent_at) >= stall)?;
        let generation = load.key.generation;
        self.in_flight = None;
        self.record_failure(
            format!(
                "plugin catalog load published nothing for {}s",
                stall.as_secs()
            ),
            now,
        );
        Some(generation)
    }

    fn record_failure(&mut self, error: String, now: Instant) {
        self.epoch += 1;
        self.retry.failed(now);
        self.last_error = Some(error);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{LoadKey, LoadTracker, Next, DEGRADED_REFRESH_LIMIT, RETRY_BASE};

    fn key(generation: u64, roots: &[&str]) -> LoadKey {
        LoadKey {
            generation,
            roots: roots.iter().map(ToString::to_string).collect(),
            gateway: None,
        }
    }

    #[test]
    fn concurrent_callers_share_one_load() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        assert_eq!(tracker.next(&key(1, &["/a"]), 0, now), Next::Start(1));
        for _ in 0..5 {
            assert_eq!(tracker.next(&key(1, &["/a"]), 0, now), Next::InFlight);
        }
        assert!(tracker.published(Some(1), 1, 0, now));
        assert_eq!(tracker.next(&key(1, &["/a"]), 0, now), Next::Fresh);
    }

    #[test]
    fn a_late_publish_settles_a_load_nobody_waits_for_any_more() {
        let mut tracker = LoadTracker::new();
        let start = Instant::now();
        assert_eq!(tracker.next(&key(1, &[]), 0, start), Next::Start(1));
        // Every caller has given up long ago; the load is still the one in flight.
        let later = start + Duration::from_mins(1);
        assert_eq!(tracker.next(&key(1, &[]), 0, later), Next::InFlight);
        assert!(tracker.published(Some(1), 1, 0, later));
        assert_eq!(tracker.next(&key(1, &[]), 0, later), Next::Fresh);
    }

    #[test]
    fn a_publish_for_a_superseded_load_does_not_settle_the_newer_one() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        assert_eq!(tracker.next(&key(1, &["/a"]), 0, now), Next::Start(1));
        assert_eq!(tracker.next(&key(1, &["/a", "/b"]), 0, now), Next::Start(2));
        assert!(!tracker.published(Some(1), 1, 0, now));
        assert_eq!(tracker.next(&key(1, &["/a", "/b"]), 0, now), Next::InFlight);
        assert!(tracker.published(Some(2), 1, 0, now));
        assert_eq!(tracker.next(&key(1, &["/a", "/b"]), 0, now), Next::Fresh);
    }

    #[test]
    fn an_explicit_reload_needs_a_load_sent_after_it() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        assert_eq!(tracker.next(&key(1, &[]), 0, now), Next::Start(1));
        assert!(tracker.published(Some(1), 1, 0, now));
        let min_id = tracker.upcoming_id();
        assert_eq!(tracker.next(&key(1, &[]), min_id, now), Next::Start(2));
        assert_eq!(tracker.next(&key(1, &[]), min_id, now), Next::InFlight);
    }

    #[test]
    fn a_respawned_child_needs_its_own_load() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        assert_eq!(tracker.next(&key(1, &[]), 0, now), Next::Start(1));
        assert!(tracker.published(Some(1), 1, 0, now));
        assert!(tracker.has_load_on(1));
        assert!(!tracker.has_load_on(2));
        assert_eq!(tracker.next(&key(2, &[]), 0, now), Next::Start(2));
    }

    #[test]
    fn gateway_credentials_appearing_or_changing_reload_but_vanishing_does_not() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        let without = key(1, &[]);
        let with = LoadKey {
            gateway: Some(("http://127.0.0.1:1".into(), "t".into())),
            ..without.clone()
        };
        let moved = LoadKey {
            gateway: Some(("http://127.0.0.1:2".into(), "t".into())),
            ..without.clone()
        };
        assert_eq!(tracker.next(&without, 0, now), Next::Start(1));
        assert!(tracker.published(Some(1), 1, 0, now));
        assert_eq!(tracker.next(&with, 0, now), Next::Start(2));
        assert!(tracker.published(Some(2), 1, 0, now));
        assert_eq!(tracker.next(&without, 0, now), Next::Fresh);
        assert_eq!(tracker.next(&moved, 0, now), Next::Start(3));
    }

    #[test]
    fn failures_back_off_instead_of_retrying_per_caller() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        assert_eq!(tracker.next(&key(1, &[]), 0, now), Next::Start(1));
        assert!(tracker.child_exited(1, now));
        assert_eq!(
            tracker.next(&key(2, &[]), 0, now),
            Next::Backoff(now + RETRY_BASE)
        );
        let after = now + RETRY_BASE;
        assert_eq!(tracker.next(&key(2, &[]), 0, after), Next::Start(2));
        assert!(tracker.load_failed(Some(2), "boom".into(), after));
        assert_eq!(tracker.last_error(), Some("boom"));
        assert_eq!(
            tracker.next(&key(2, &[]), 0, after),
            Next::Backoff(after + RETRY_BASE * 2),
            "the delay doubles per consecutive failure"
        );
    }

    #[test]
    fn a_stalled_load_is_reported_once_for_reset() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        let stall = Duration::from_secs(90);
        assert_eq!(tracker.next(&key(3, &[]), 0, now), Next::Start(1));
        assert_eq!(tracker.take_stalled(stall, now), None);
        assert_eq!(tracker.take_stalled(stall, now + stall), Some(3));
        assert_eq!(tracker.take_stalled(stall, now + stall), None);
    }

    #[test]
    fn a_degraded_catalog_is_served_then_refreshed_a_bounded_number_of_times() {
        let mut tracker = LoadTracker::new();
        let mut now = Instant::now();
        assert_eq!(tracker.next(&key(1, &[]), 0, now), Next::Start(1));
        assert!(tracker.published(Some(1), 1, 2, now));
        assert_eq!(tracker.next(&key(1, &[]), 0, now), Next::Fresh);
        let mut refreshes = 0_u32;
        for _ in 0..20 {
            now += Duration::from_hours(1);
            match tracker.next(&key(1, &[]), 0, now) {
                Next::Refresh(id) => {
                    refreshes += 1;
                    assert_eq!(
                        tracker.next(&key(1, &[]), 0, now),
                        Next::Fresh,
                        "callers keep the catalog while it refreshes"
                    );
                    assert!(tracker.published(Some(id), 1, 1, now));
                }
                other => assert_eq!(other, Next::Fresh),
            }
        }
        assert_eq!(refreshes, DEGRADED_REFRESH_LIMIT);
    }

    #[test]
    fn a_clean_follow_up_publish_cancels_the_refresh() {
        let mut tracker = LoadTracker::new();
        let now = Instant::now();
        assert_eq!(tracker.next(&key(1, &[]), 0, now), Next::Start(1));
        assert!(tracker.published(Some(1), 1, 1, now));
        assert!(!tracker.published(Some(1), 1, 0, now), "already settled");
        let later = now + Duration::from_hours(1);
        assert_eq!(tracker.next(&key(1, &[]), 0, later), Next::Fresh);
    }
}

//! Keeps one panicking thread from taking the whole server with it.
//!
//! Every background loop and client connection runs on a named thread under
//! [`catch_unwind`], so a panic is logged (by the panic hook, with a
//! backtrace) and the loop restarts after a backoff instead of ending. The
//! thread and backoff primitives are the shared ones in
//! [`crate::sidecar::supervise`]; this module only adds panic containment.
//!
//! **This only contains panics in builds that unwind.** The release profile is
//! `panic = "abort"` workspace-wide, and there a panic still ends the process
//! — after the panic hook has logged it. Dev and test builds unwind, and so
//! would a future server-only unwinding profile; see `crates/pragma-server/AGENTS.md`.
//!
//! Recovering from a panic is only as sound as the state it leaves behind. A
//! mutex the panicking thread held is poisoned; code that recovers it
//! ([`crate::sidecar::supervise::lock`]) or turns it into an error degrades
//! that one feature rather than the process, which is the trade made here.

use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::diagnostics::server_log;
use crate::sidecar::supervise::{spawn_thread, Backoff};

/// Wait after a supervised body first panics; doubles while it keeps panicking.
const PANIC_BACKOFF_BASE: Duration = Duration::from_secs(1);

/// Ceiling of the wait between restarts of a body that keeps panicking.
const PANIC_BACKOFF_MAX: Duration = Duration::from_mins(1);

/// The restart backoff used in production.
pub const fn default_backoff() -> Backoff {
    Backoff::new(PANIC_BACKOFF_BASE, PANIC_BACKOFF_MAX)
}

/// Runs `body`, logging and swallowing a panic. Returns `None` when it
/// panicked.
pub fn run_guarded<T>(what: &str, body: impl FnOnce() -> T) -> Option<T> {
    let outcome = catch_unwind(AssertUnwindSafe(body)).ok();
    if outcome.is_none() {
        // The panic hook already logged the message and backtrace.
        server_log!("{what} panicked; its work was abandoned");
    }
    outcome
}

/// Spawns a named thread that runs `tick` after `initial_delay` and then
/// every `interval`, forever. A panicking tick is retried after `backoff`
/// (doubling while it keeps panicking) instead of ending the loop.
///
/// # Errors
///
/// Fails only if the operating system refuses to create the thread.
pub fn spawn_periodic(
    name: &str,
    initial_delay: Duration,
    interval: Duration,
    mut backoff: Backoff,
    tick: impl Fn() + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let label = name.to_string();
    spawn_thread(name, move || {
        thread::sleep(initial_delay);
        loop {
            if catch_unwind(AssertUnwindSafe(&tick)).is_ok() {
                backoff.succeeded();
                thread::sleep(interval);
            } else {
                let wait = backoff.failed(Instant::now());
                server_log!(
                    "{label} panicked ({} in a row); restarting it in {wait:?}",
                    backoff.failures()
                );
                thread::sleep(wait);
            }
        }
    })
}

/// Spawns a named thread that runs `body` once, rerunning it after `backoff`
/// if it panics, up to `attempts` runs in total. For one-shot start-up work
/// whose effects are idempotent.
///
/// # Errors
///
/// Fails only if the operating system refuses to create the thread.
pub fn spawn_once(
    name: &str,
    attempts: u32,
    mut backoff: Backoff,
    body: impl Fn() + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let label = name.to_string();
    let attempts = attempts.max(1);
    spawn_thread(name, move || {
        for attempt in 1..=attempts {
            if catch_unwind(AssertUnwindSafe(&body)).is_ok() {
                return;
            }
            if attempt == attempts {
                server_log!("{label} panicked {attempt} time(s); giving up");
                return;
            }
            let wait = backoff.failed(Instant::now());
            server_log!("{label} panicked (attempt {attempt} of {attempts}); retrying in {wait:?}");
            thread::sleep(wait);
        }
    })
}

/// [`spawn_periodic`] with the production backoff, logging a refused thread
/// since there is no caller to act on it.
pub fn start_periodic(
    name: &str,
    initial_delay: Duration,
    interval: Duration,
    tick: impl Fn() + Send + 'static,
) {
    if let Err(error) = spawn_periodic(name, initial_delay, interval, default_backoff(), tick) {
        server_log!("could not start {name}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    use super::{run_guarded, spawn_once, spawn_periodic, Backoff};

    fn fast() -> Backoff {
        Backoff::new(Duration::from_millis(1), Duration::from_millis(4))
    }

    #[test]
    fn a_guarded_panic_is_contained() {
        assert_eq!(run_guarded("ok", || 7), Some(7));
        assert_eq!(run_guarded("boom", || -> u8 { panic!("boom") }), None);
    }

    /// The loop that panics keeps running: later ticks still happen.
    #[test]
    fn a_periodic_loop_survives_panicking_ticks() {
        let ticks = Arc::new(AtomicU32::new(0));
        let (done, finished) = mpsc::channel();
        let counter = Arc::clone(&ticks);
        spawn_periodic(
            "test-periodic",
            Duration::ZERO,
            Duration::from_millis(1),
            fast(),
            move || {
                let tick = counter.fetch_add(1, Ordering::SeqCst) + 1;
                assert!(tick > 3, "tick {tick} fails on purpose");
                let _ = done.send(tick);
            },
        )
        .expect("spawn");
        let tick = finished
            .recv_timeout(Duration::from_secs(5))
            .expect("the loop recovered from its panics");
        assert_eq!(tick, 4);
    }

    #[test]
    fn a_one_shot_task_is_retried_until_it_succeeds() {
        let runs = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&runs);
        spawn_once("test-once", 5, fast(), move || {
            let run = counter.fetch_add(1, Ordering::SeqCst) + 1;
            assert!(run >= 2, "first run fails on purpose");
        })
        .expect("spawn")
        .join()
        .expect("the supervisor itself never panics");
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_one_shot_task_gives_up_after_its_attempts() {
        let runs = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&runs);
        spawn_once("test-once-fails", 3, fast(), move || {
            counter.fetch_add(1, Ordering::SeqCst);
            panic!("always fails");
        })
        .expect("spawn")
        .join()
        .expect("the supervisor itself never panics");
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }
}

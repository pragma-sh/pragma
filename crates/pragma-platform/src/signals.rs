//! Termination requests sent to a long-lived process.
//!
//! A server that dies without a word leaves nothing to debug: its log simply
//! stops, and the next start looks like any other. Observing the request to
//! terminate lets the process record *that* it was asked to stop (and by which
//! signal) before it exits, so "killed" and "crashed" can be told apart.
//!
//! **Unix** watches `SIGTERM`, `SIGINT`, and `SIGHUP` through `signal-hook`:
//! the signal handler records which signal arrived in an atomic and writes a
//! byte to a self-pipe, and an ordinary thread blocked on that pipe runs the
//! callback, which may therefore log, take locks, and exit. Handlers are
//! reset across `exec`, so children (PTY shells, sidecars) keep the default
//! dispositions. `SIGKILL` cannot be observed by anyone.
//!
//! **The pipe is only a wake-up, never the source of truth, and a failed read
//! is never fatal.** `signal-hook`'s own `Signals` iterator panics on any read
//! error, and macOS produces one out of thin air: when some process inspects
//! (`proc_pidfdinfo`, i.e. `lsof`, Activity Monitor, a port scan) a child's
//! inherited copy of the socket at the instant the child's `exec` closes it,
//! the parent's blocked `read` returns `EBADF` although its descriptor is
//! fine. Under `panic = "abort"` that took the whole server, and every
//! session, down. The watcher here re-checks the atomic after every read,
//! whatever it returned, and the read carries a timeout, so even a pipe that
//! stays broken only degrades the watcher into a slow poll.
//!
//! **Windows** has no signals. A console process receives Ctrl-C and
//! Ctrl-Break as console control events, which `ctrlc` turns into the same
//! callback (reported as [`TerminationSignal::Interrupt`]). A process started
//! detached from any console never receives one, and `TerminateProcess` cannot
//! be intercepted, so there the callback simply never runs. `ctrlc` allows one
//! handler per process: do not combine this with
//! [`crate::process::survive_terminal_signals`] in the same process.

use std::io;

/// Which termination request arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminationSignal {
    /// `SIGTERM`: a polite request to stop, e.g. from `kill` or a supervisor.
    Terminate,
    /// `SIGINT` on Unix, Ctrl-C / Ctrl-Break on Windows.
    Interrupt,
    /// `SIGHUP`: the controlling terminal went away.
    HangUp,
}

impl TerminationSignal {
    /// The conventional name, for logs.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Terminate => "SIGTERM",
            Self::Interrupt => "SIGINT",
            Self::HangUp => "SIGHUP",
        }
    }

    /// The exit status a shell reports for a process killed by this signal
    /// (`128 + signal number`), so exiting with it keeps that meaning.
    #[must_use]
    pub fn exit_code(self) -> i32 {
        128 + match self {
            Self::HangUp => 1,
            Self::Interrupt => 2,
            Self::Terminate => 15,
        }
    }
}

/// Runs `handler` on a dedicated thread when the first termination request
/// arrives. The handler decides what to do — typically log and exit; if it
/// returns, later requests are not observed and fall back to nothing at all,
/// so it should exit.
///
/// # Errors
///
/// Fails if the signal handlers or the watching thread cannot be installed.
pub fn on_termination<F>(handler: F) -> io::Result<()>
where
    F: FnOnce(TerminationSignal) + Send + 'static,
{
    install(handler)
}

#[cfg(unix)]
fn install<F>(handler: F) -> io::Result<()>
where
    F: FnOnce(TerminationSignal) + Send + 'static,
{
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

    let pending = Arc::new(AtomicUsize::new(unix::NO_SIGNAL));
    let (wake_rx, wake_tx) = UnixStream::pair()?;
    wake_rx.set_read_timeout(Some(unix::RECHECK_INTERVAL))?;
    for signal in [SIGTERM, SIGINT, SIGHUP] {
        let value = usize::try_from(signal).map_err(io::Error::other)?;
        signal_hook::flag::register_usize(signal, Arc::clone(&pending), value)?;
        signal_hook::low_level::pipe::register(signal, wake_tx.try_clone()?)?;
    }
    std::thread::Builder::new()
        .name("termination-signals".to_string())
        .spawn(move || {
            let signal = unix::wait_for_signal(wake_rx, &pending);
            let signal = match i32::try_from(signal) {
                Ok(SIGINT) => TerminationSignal::Interrupt,
                Ok(SIGHUP) => TerminationSignal::HangUp,
                _ => TerminationSignal::Terminate,
            };
            handler(signal);
        })?;
    Ok(())
}

#[cfg(unix)]
mod unix {
    use std::io::{ErrorKind, Read};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// Value of the pending-signal atomic while nothing has arrived. No signal
    /// is numbered zero.
    pub(super) const NO_SIGNAL: usize = 0;

    /// Upper bound on how long a recorded signal can go unnoticed when its
    /// wake-up byte is lost, and the poll period if the pipe breaks for good.
    pub(super) const RECHECK_INTERVAL: Duration = Duration::from_secs(1);

    /// Pause after a read that failed outright, so a pipe that fails
    /// immediately and forever cannot spin a core.
    const FAILED_READ_BACKOFF: Duration = Duration::from_millis(100);

    /// Blocks until a signal number is recorded in `pending` and returns it.
    ///
    /// `wake` only shortens the wait: whatever a read returns (a byte, a
    /// timeout, end of file, or the spurious `EBADF` described in the module
    /// docs), the answer comes from `pending`.
    pub(super) fn wait_for_signal(mut wake: impl Read, pending: &AtomicUsize) -> usize {
        let mut buffer = [0_u8; 64];
        loop {
            let signal = pending.load(Ordering::SeqCst);
            if signal != NO_SIGNAL {
                return signal;
            }
            match wake.read(&mut buffer) {
                Ok(read) if read > 0 => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) => {}
                Ok(_) | Err(_) => std::thread::sleep(FAILED_READ_BACKOFF),
            }
        }
    }
}

#[cfg(windows)]
fn install<F>(handler: F) -> io::Result<()>
where
    F: FnOnce(TerminationSignal) + Send + 'static,
{
    use std::sync::Mutex;

    // `ctrlc` wants a repeatable callback; the handler runs at most once.
    let handler = Mutex::new(Some(handler));
    ctrlc::set_handler(move || {
        let taken = handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(handler) = taken {
            handler(TerminationSignal::Interrupt);
        }
    })
    .map_err(|error| io::Error::other(format!("could not install the console handler: {error}")))
}

#[cfg(test)]
mod tests {
    use super::TerminationSignal;

    #[test]
    fn exit_codes_follow_the_shell_convention() {
        assert_eq!(TerminationSignal::Terminate.exit_code(), 143);
        assert_eq!(TerminationSignal::Interrupt.exit_code(), 130);
        assert_eq!(TerminationSignal::HangUp.exit_code(), 129);
    }

    /// The handler runs off the signal handler, on its own thread, with the
    /// signal that arrived. Raising `SIGHUP` at ourselves is safe: the hook
    /// replaced its default (terminate) disposition before the raise.
    #[cfg(unix)]
    #[test]
    fn a_raised_signal_reaches_the_handler() {
        use std::time::Duration;

        let (tx, rx) = std::sync::mpsc::channel();
        super::on_termination(move |signal| {
            let _ = tx.send(signal);
        })
        .expect("install");
        signal_hook::low_level::raise(signal_hook::consts::SIGHUP).expect("raise");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5))
                .expect("handler ran"),
            TerminationSignal::HangUp
        );
    }

    /// macOS can fail the watcher's blocked read with `EBADF` while its
    /// descriptor is perfectly valid (see the module docs). That must neither
    /// panic nor be mistaken for a signal: the watcher keeps waiting and still
    /// reports the signal recorded afterwards.
    #[cfg(unix)]
    #[test]
    fn a_failed_wake_read_is_survived() {
        use std::io::{self, Read};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        /// Fails like the kernel does, and records a signal only after a few
        /// failures so the watcher has to outlive them.
        struct BrokenPipe {
            reads: usize,
            pending: Arc<AtomicUsize>,
        }

        impl Read for BrokenPipe {
            fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
                self.reads += 1;
                match self.reads {
                    1 => Err(io::Error::from_raw_os_error(9)),
                    2 => Ok(0),
                    _ => {
                        self.pending.store(15, Ordering::SeqCst);
                        Err(io::Error::from_raw_os_error(9))
                    }
                }
            }
        }

        let pending = Arc::new(AtomicUsize::new(super::unix::NO_SIGNAL));
        let wake = BrokenPipe {
            reads: 0,
            pending: Arc::clone(&pending),
        };
        assert_eq!(super::unix::wait_for_signal(wake, &pending), 15);
    }
}

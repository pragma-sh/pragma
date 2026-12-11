//! Termination requests sent to a long-lived process.
//!
//! A server that dies without a word leaves nothing to debug: its log simply
//! stops, and the next start looks like any other. Observing the request to
//! terminate lets the process record *that* it was asked to stop (and by which
//! signal) before it exits, so "killed" and "crashed" can be told apart.
//!
//! **Unix** watches `SIGTERM`, `SIGINT`, and `SIGHUP` through `signal-hook`'s
//! self-pipe iterator, so the callback runs on an ordinary thread rather than
//! inside a signal handler and may log, take locks, and exit. Handlers are
//! reset across `exec`, so children (PTY shells, sidecars) keep the default
//! dispositions. `SIGKILL` cannot be observed by anyone.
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
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    use signal_hook::iterator::Signals;

    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
    std::thread::Builder::new()
        .name("termination-signals".to_string())
        .spawn(move || {
            if let Some(signal) = signals.forever().next() {
                let signal = match signal {
                    SIGINT => TerminationSignal::Interrupt,
                    SIGHUP => TerminationSignal::HangUp,
                    _ => TerminationSignal::Terminate,
                };
                handler(signal);
            }
        })?;
    Ok(())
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
}

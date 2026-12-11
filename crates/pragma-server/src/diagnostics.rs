//! What the server writes about itself, so the next failure is explainable
//! from `server.log` alone.
//!
//! - [`server_log!`] prefixes every line with a local timestamp and the
//!   writing thread's name. Use it instead of `eprintln!` for anything the
//!   server itself reports.
//! - [`log_startup`] marks each boot with the facts needed to tell one run
//!   from the next (pid, version, build id, channel, panic strategy).
//! - [`install_panic_hook`] records the thread, location, message, and a
//!   backtrace of any panic *before* the release build's `panic = "abort"`
//!   takes the process down — previously such a crash left no trace at all.
//! - [`exit_on_termination`] records a `SIGTERM`/`SIGINT`/`SIGHUP` and how
//!   many sessions end with the process, then exits, so a kill is no longer
//!   indistinguishable from a crash.
//! - [`rotate_log`] keeps `server.log` bounded across restarts.
//!
//! Output from child processes (sidecars, watchers) shares the same file but
//! is not written through here, so those lines carry no timestamp.

use std::backtrace::Backtrace;
use std::fmt;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use pragma_protocol::logfile::{self, Rotation};

use crate::registry::Registry;

/// Writes one timestamped line to the server log (the process's stderr).
///
/// Takes `format!` arguments. The whole line goes out in one write, so lines
/// from concurrent threads never interleave mid-line.
macro_rules! server_log {
    ($($arg:tt)*) => {
        $crate::diagnostics::write_line(::std::format_args!($($arg)*))
    };
}
pub(crate) use server_log;

/// Writes `args` as one timestamped line to stderr. Prefer [`server_log!`].
pub fn write_line(args: fmt::Arguments<'_>) {
    let thread = std::thread::current();
    let line = format_line(
        &chrono::Local::now().format(TIMESTAMP_FORMAT).to_string(),
        thread.name(),
        args,
    );
    // Nowhere left to report a failure to write the log.
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
}

/// RFC 3339 with milliseconds and the local offset, e.g.
/// `2026-12-06T11:11:08.158-08:00`.
const TIMESTAMP_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3f%:z";

fn format_line(timestamp: &str, thread: Option<&str>, args: fmt::Arguments<'_>) -> String {
    format!("{timestamp} [{}] {args}\n", thread.unwrap_or("unnamed"))
}

/// Whether a panic ends the process (`panic = "abort"`, the release profile)
/// or unwinds to the nearest supervisor (dev and test builds).
fn panic_strategy() -> &'static str {
    if cfg!(panic = "abort") {
        "abort"
    } else {
        "unwind"
    }
}

/// Facts that identify one server run, logged once it is the server.
pub struct StartupFacts<'a> {
    /// Channel isolating this server from differently-built siblings.
    pub channel: &'a str,
    /// Socket the server is about to serve.
    pub socket: &'a Path,
    /// Hash of this executable, when it could be computed.
    pub build_id: Option<&'a str>,
    /// Soft `RLIMIT_NOFILE` in force, when it could be raised/read.
    pub open_file_limit: Option<u64>,
}

/// Logs the start-up banner. Call after detaching (the pid changes when the
/// process forks) and after taking the lock (so a losing duplicate start does
/// not look like a boot).
pub fn log_startup(facts: &StartupFacts<'_>) {
    let executable = std::env::current_exe()
        .map_or_else(|_| "unknown".to_string(), |path| path.display().to_string());
    server_log!(
        "pragma-server {version} starting: pid {pid}, channel {channel}, build {build}, \
         panic strategy {strategy}, open-file limit {limit}, socket {socket}, executable {executable}",
        version = env!("CARGO_PKG_VERSION"),
        pid = std::process::id(),
        channel = facts.channel,
        build = facts.build_id.unwrap_or("unknown"),
        strategy = panic_strategy(),
        limit = facts
            .open_file_limit
            .map_or_else(|| "unknown".to_string(), |limit| limit.to_string()),
        socket = facts.socket.display(),
    );
}

/// Logs every panic — thread, location, message, backtrace — before the
/// panic strategy runs. Under `panic = "abort"` this line is the only record
/// a crash leaves.
///
/// Release binaries are stripped, so their backtraces are addresses rather
/// than symbols; the thread, location, and message still are not.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let location = info.location().map_or_else(
            || "an unknown location".to_string(),
            |location| {
                format!(
                    "{}:{}:{}",
                    location.file(),
                    location.line(),
                    location.column()
                )
            },
        );
        let message = info.payload_as_str().unwrap_or("non-string panic payload");
        let fate = if cfg!(panic = "abort") {
            "the server aborts now; every session ends with it"
        } else {
            "unwinding to the thread's supervisor"
        };
        server_log!(
            "PANIC on thread '{}' at {location}: {message} ({fate})\n{}",
            thread.name().unwrap_or("unnamed"),
            Backtrace::force_capture(),
        );
    }));
}

/// Logs a termination request and exits with the conventional status, noting
/// how many live terminal sessions end with the process.
///
/// Without this a `SIGTERM` (the client replacing a stale server, a user's
/// `kill`) ended the server mid-line, and the log could not tell it from a
/// crash.
pub fn exit_on_termination(registry: &Arc<Registry>) {
    let registry = Arc::downgrade(registry);
    let installed = pragma_platform::signals::on_termination(move |signal| {
        let sessions = registry
            .upgrade()
            .map_or(0, |registry| registry.live_session_count());
        server_log!(
            "received {}: pragma-server (pid {}) is exiting; {sessions} live terminal \
             session(s) end with it",
            signal.name(),
            std::process::id(),
        );
        std::process::exit(signal.exit_code());
    });
    if let Err(error) = installed {
        server_log!("could not watch for termination signals: {error}");
    }
}

/// Rotates `server.log` past [`logfile::MAX_LOG_BYTES`], logging the outcome.
/// Only the lock holder may call this — see [`logfile::rotate_if_large`].
pub fn rotate_log(log: &Path) {
    match logfile::rotate_if_large(log, logfile::MAX_LOG_BYTES) {
        Ok(Rotation::Kept) => {}
        Ok(Rotation::Rotated(previous)) => {
            server_log!("rotated the previous server log to {}", previous.display());
        }
        Err(error) => server_log!("could not rotate {}: {error}", log.display()),
    }
}

/// Describes how many descriptors the process holds, for an `EMFILE` report:
/// a count near the limit with few connections points at a leak.
pub fn descriptor_usage() -> String {
    let count = pragma_platform::descriptors::open_descriptor_count()
        .map_or_else(|| "unknown".to_string(), |count| count.to_string());
    format!("{count} descriptors open")
}

#[cfg(test)]
mod tests {
    use super::format_line;

    #[test]
    fn a_line_carries_its_timestamp_and_thread() {
        let line = format_line(
            "2026-12-06T11:11:08.158-08:00",
            Some("client-7"),
            format_args!("accept failed: {}", 24),
        );
        assert_eq!(
            line,
            "2026-12-06T11:11:08.158-08:00 [client-7] accept failed: 24\n"
        );
    }

    #[test]
    fn an_unnamed_thread_is_labelled_as_such() {
        let line = format_line("t", None, format_args!("x"));
        assert_eq!(line, "t [unnamed] x\n");
    }

    #[test]
    fn the_timestamp_format_is_rfc3339_with_milliseconds() {
        let stamp = chrono::DateTime::parse_from_rfc3339("2026-12-06T11:11:08.158-08:00")
            .expect("parse")
            .format(super::TIMESTAMP_FORMAT)
            .to_string();
        assert_eq!(stamp, "2026-12-06T11:11:08.158-08:00");
    }
}

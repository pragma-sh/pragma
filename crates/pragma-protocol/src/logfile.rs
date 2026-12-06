//! Bounded log files for long-lived host processes.
//!
//! `pragma-server` and the gateway append to one log file for as long as the
//! host stays up, across every restart. Nothing ever shrank them, so a machine
//! that ran Pragma for months held hundreds of megabytes of log, and the lines
//! that explain the latest failure were buried under every previous one.
//!
//! [`rotate_if_large`] keeps one previous generation beside the live file
//! (`server.log` → `server.log.1`). It **copies then truncates** rather than
//! renaming, because the file is shared: the client opens it in append mode and
//! hands it to the server as its stdout and stderr, and on Windows that handle
//! *is* the server's output for its whole life. A rename would leave that
//! handle writing into the `.1` generation (and the next rotation would
//! overwrite it). Truncating keeps every existing handle valid, and because
//! all writers append, their next write lands at the new end of the file.
//!
//! Call it only from the process that owns the log — the one holding the
//! server lock — so two starting servers never rotate the same file at once.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// Size past which a host log is rotated at start-up: large enough to hold
/// days of ordinary activity, small enough to open in an editor and attach to
/// a bug report.
pub const MAX_LOG_BYTES: u64 = 16 * 1024 * 1024;

/// What [`rotate_if_large`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rotation {
    /// The log was missing or under the limit and was left alone.
    Kept,
    /// The log was copied to the returned path and truncated.
    Rotated(PathBuf),
}

/// The path of the previous generation of `log`: the same name with `.1`
/// appended.
#[must_use]
pub fn previous_generation(log: &Path) -> PathBuf {
    let mut name = log.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

/// Moves `log`'s contents to [`previous_generation`] and empties it when it
/// holds more than `max_bytes`, replacing any older generation.
///
/// # Errors
///
/// Returns an I/O error if the log exists but cannot be read, copied, or
/// truncated. A failed rotation leaves the live log intact: it is truncated
/// only after the copy succeeded.
pub fn rotate_if_large(log: &Path, max_bytes: u64) -> io::Result<Rotation> {
    let size = match fs::metadata(log) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Rotation::Kept),
        Err(error) => return Err(error),
    };
    if size <= max_bytes {
        return Ok(Rotation::Kept);
    }
    let previous = previous_generation(log);
    fs::copy(log, &previous)?;
    OpenOptions::new().write(true).open(log)?.set_len(0)?;
    Ok(Rotation::Rotated(previous))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::{previous_generation, rotate_if_large, Rotation};

    #[test]
    fn a_small_or_missing_log_is_kept() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = dir.path().join("server.log");
        assert_eq!(rotate_if_large(&log, 10).expect("missing"), Rotation::Kept);
        std::fs::write(&log, b"short").expect("write");
        assert_eq!(rotate_if_large(&log, 10).expect("small"), Rotation::Kept);
        assert_eq!(std::fs::read(&log).expect("read"), b"short");
        assert!(!previous_generation(&log).exists());
    }

    #[test]
    fn a_large_log_moves_to_the_previous_generation() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = dir.path().join("server.log");
        std::fs::write(previous_generation(&log), b"oldest").expect("older generation");
        std::fs::write(&log, b"0123456789abcdef").expect("write");

        let rotation = rotate_if_large(&log, 10).expect("rotate");
        assert_eq!(rotation, Rotation::Rotated(previous_generation(&log)));
        assert_eq!(
            std::fs::read(previous_generation(&log)).expect("read .1"),
            b"0123456789abcdef"
        );
        assert_eq!(std::fs::metadata(&log).expect("live log").len(), 0);
    }

    /// The property the copy-truncate design exists for: a handle opened in
    /// append mode before the rotation (the client's, which is the server's
    /// stdout and stderr) keeps writing into the live log, from its start.
    #[test]
    fn an_append_handle_opened_before_rotation_keeps_writing_to_the_live_log() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = dir.path().join("server.log");
        std::fs::write(&log, vec![b'x'; 64]).expect("write");
        let mut writer = std::fs::OpenOptions::new()
            .append(true)
            .open(&log)
            .expect("append handle");

        rotate_if_large(&log, 10).expect("rotate");
        writer.write_all(b"after\n").expect("append");
        drop(writer);

        assert_eq!(std::fs::read(&log).expect("read"), b"after\n");
        assert_eq!(
            std::fs::metadata(previous_generation(&log))
                .expect(".1")
                .len(),
            64
        );
    }
}

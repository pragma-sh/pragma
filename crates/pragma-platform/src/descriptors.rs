//! How many file descriptors this process holds, for diagnosing exhaustion.
//!
//! When `accept` starts failing with `EMFILE`, the useful question is whether
//! the process is leaking descriptors or simply busy. Logging the count next to
//! the error answers it from the log alone.
//!
//! **Unix** counts the entries of `/dev/fd` (a view of `/proc/self/fd` on
//! Linux). Listing that directory itself takes one descriptor, which is
//! subtracted again, so the count is the process's own.
//!
//! **Windows** has no per-process descriptor table: sockets and files are
//! kernel handles with a quota in the millions, so `EMFILE`-style exhaustion
//! does not occur there and the count is reported as unknown (`None`). That is
//! a statement about the platform, not a gap: there is no limit to approach.

/// Number of open file descriptors in this process, or `None` where the
/// platform has no such table or it cannot be read.
#[must_use]
pub fn open_descriptor_count() -> Option<usize> {
    count()
}

#[cfg(unix)]
fn count() -> Option<usize> {
    let entries = std::fs::read_dir("/dev/fd").ok()?.count();
    // The directory stream listing `/dev/fd` is itself one of the entries.
    Some(entries.saturating_sub(1))
}

#[cfg(windows)]
fn count() -> Option<usize> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn the_count_includes_descriptors_we_hold() {
        let dir = tempfile::tempdir().expect("temp dir");
        let files: Vec<_> = (0..8)
            .map(|index| std::fs::File::create(dir.path().join(index.to_string())).expect("file"))
            .collect();
        let during = super::open_descriptor_count().expect("count");
        drop(files);
        // Parallel tests open and close descriptors too, so an exact
        // difference is not stable; the eight files plus stdio always are.
        assert!(during >= 8 + 3, "only {during} descriptors counted");
    }

    #[cfg(windows)]
    #[test]
    fn windows_reports_no_descriptor_table() {
        assert_eq!(super::open_descriptor_count(), None);
    }
}

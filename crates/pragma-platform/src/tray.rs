//! Whether this desktop can host a menu bar / system tray icon.
//!
//! macOS and Windows always can. On Linux the icon goes through the
//! `AppIndicator` library, which the toolkit loads at runtime and **panics**
//! without (an abort in release builds), so callers must ask [`supported`]
//! before creating one. A desktop that has the library but shows no indicators
//! (stock GNOME) is still "supported": the icon is registered and simply not
//! drawn until the user enables an extension.

/// Whether creating a tray icon is safe on this machine.
#[must_use]
pub fn supported() -> bool {
    imp::supported()
}

#[cfg(not(target_os = "linux"))]
mod imp {
    pub(super) fn supported() -> bool {
        true
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::path::Path;

    /// Shared objects the tray implementation loads, in its order.
    const LIBRARIES: [&str; 2] = ["libayatana-appindicator3.so.1", "libappindicator3.so.1"];

    /// `ldconfig` lives in an `sbin` that is often missing from a user's `PATH`.
    const LDCONFIG: [&str; 3] = ["/sbin/ldconfig", "/usr/sbin/ldconfig", "ldconfig"];

    pub(super) fn supported() -> bool {
        in_library_path() || in_linker_cache()
    }

    fn in_library_path() -> bool {
        std::env::var_os("LD_LIBRARY_PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| has_library(&dir)))
    }

    fn has_library(dir: &Path) -> bool {
        LIBRARIES.iter().any(|library| dir.join(library).exists())
    }

    fn in_linker_cache() -> bool {
        LDCONFIG
            .iter()
            .find_map(|program| {
                crate::process::command(program)
                    .arg("-p")
                    .output()
                    .ok()
                    .filter(|output| output.status.success())
            })
            .is_some_and(|output| lists_library(&String::from_utf8_lossy(&output.stdout)))
    }

    fn lists_library(cache: &str) -> bool {
        cache
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .any(|name| LIBRARIES.contains(&name))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn finds_either_indicator_library_in_the_linker_cache() {
            assert!(lists_library(
                "2 libs found\n\tlibayatana-appindicator3.so.1 (libc6,x86-64) => /lib/a.so.1\n"
            ));
            assert!(lists_library(
                "\tlibappindicator3.so.1 (libc6,x86-64) => /lib/b.so.1\n"
            ));
            assert!(!lists_library("\tlibgtk-3.so.0 (libc6,x86-64) => /lib/c\n"));
        }

        #[test]
        fn finds_the_library_in_a_directory() {
            let dir = tempfile::tempdir().unwrap();
            assert!(!has_library(dir.path()));
            std::fs::write(dir.path().join(LIBRARIES[0]), "").unwrap();
            assert!(has_library(dir.path()));
        }
    }
}

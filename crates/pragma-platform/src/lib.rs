//! Operating-system primitives shared by every Pragma crate.
//!
//! Pragma runs the same session, gateway, and client code on macOS, Linux, and
//! Windows. The differences between those systems are deliberately collected
//! here instead of being spread across `#[cfg(unix)]` blocks at the call sites,
//! so a platform gap is a missing implementation in one crate rather than a
//! guarantee that silently evaporates somewhere in the tree.
//!
//! The seams live here:
//!
//! - [`descriptors`] — how many file descriptors this process holds.
//! - [`desktop`] — bringing an existing app forward for explicit user navigation.
//! - [`disk`] — how many bytes a file occupies on disk, and which hard-linked
//!   entries share one copy of the data.
//! - [`dock`] — the "New Pragma Mini Window" entry on the app's dock or
//!   taskbar icon.
//! - [`install`] — replacing the installed desktop app with a downloaded build
//!   and relaunching it.
//! - [`ipc`] — the local socket the server binds and clients connect to.
//! - [`listeners`] — which TCP ports a given set of processes listens on.
//! - [`path`] — canonical paths external programs can read back.
//! - [`perms`] — owner-only files and directories.
//! - [`power`] — keeping the system awake while a remote client is served.
//! - [`process`] — killing a process, asking whether one is alive, and
//!   spawning a child without flashing a console window.
//! - [`shell`] — resolving the interactive shell a PTY should launch.
//! - [`signals`] — observing a request to terminate before exiting.
//! - [`tray`] — whether a menu bar / system tray icon can be created.
//! - [`wsl`] — enumerating the WSL distributions a machine has installed.

pub mod descriptors;
pub mod desktop;
pub mod disk;
pub mod dock;
pub mod install;
pub mod ipc;
pub mod listeners;
pub mod path;
pub mod perms;
pub mod power;
pub mod process;
pub mod shell;
pub mod signals;
pub mod tray;
pub mod wsl;

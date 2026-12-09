//! Killing processes and asking whether one is still alive.
//!
//! Pragma supervises processes it did not spawn as children — a detached
//! server recorded in a lock file, a superseded gateway named in a discovery
//! file. Those are addressed by pid, which means every caller needs the same
//! two things: a way to end the process, and a way to confirm the pid still
//! belongs to the program it claims to (pids get recycled, and killing a
//! recycled pid kills an unrelated program).
//!
//! Process-table snapshots use `sysinfo`; termination and one-pid liveness
//! checks use `kill`/`pkill`/`ps` on Unix and `taskkill`/`tasklist` on Windows.
//! They are wrapped here so no caller has to know which it is running on.
//!
//! The platform helpers are *console* programs, which is why this module also
//! owns [`command`]/[`hide_console`]: on Windows a console program spawned from
//! a GUI process gets its own console window unless told otherwise.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

/// Creates a child-process command that never flashes a console window.
///
/// Prefer this over `Command::new` for anything Pragma runs on the user's
/// behalf. See [`hide_console`] for why.
///
/// Windows batch shims (`.cmd`/`.bat` — `npm`, `npx`, and the agent CLIs installed
/// through them) are not PE images, so `CreateProcess` cannot start one. They run
/// through `cmd.exe` by Rust’s standard library, which quotes the complete command.
/// Passing the resolved path here rather than a bare
/// name is what lets a caller use [`pragma_platform::shell::find_on_path`] first.
///
/// `cmd.exe` parses the arguments, so only pass arguments that are safe in a batch
/// command line (no unquoted `&`, `|`, `>`, `<`, `^`, or `%`). The plugin installer
/// uses this for validated package specs and paths it owns.
#[must_use]
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let program = program.as_ref();
    let mut command = Command::new(program);
    hide_console(&mut command);
    command
}

/// Suppresses the console window Windows gives a console program spawned from
/// a GUI process. No-op on Unix.
///
/// Pragma's UI process shells out frequently — `git` on status refresh and
/// `wsl.exe` when enumerating distributions. Without `CREATE_NO_WINDOW` each
/// invocation is a console window that pops up, steals focus, and vanishes.
/// Process-table polling does not shell out; [`list_processes`] uses `sysinfo`.
///
/// This is deliberately separate from the detach flags in `pragma-client`'s
/// server spawn: those additionally cut the child loose from this process's
/// console and process group, which a short-lived query must *not* do.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

/// Detaches a long-lived child from this process, where the platform needs it.
///
/// Used for children that must outlive the app: the server, and the update
/// helper that replaces the app after it quits. On Unix there is nothing to do
/// — a child already survives its parent's exit (the server additionally
/// detaches itself with `daemonize`). Windows has no `fork`, so detaching has
/// to happen at creation time instead:
///
/// - `CREATE_NO_WINDOW` gives the child its own console that is never displayed.
///   That keeps it off *this* process's console — so closing the app's console
///   delivers no close event — while still leaving it *a* console to inherit
///   down the chain.
/// - `CREATE_NEW_PROCESS_GROUP` stops a Ctrl+C in the launching console from
///   being broadcast to the child.
///
/// **`DETACHED_PROCESS` must not be added back.** Win32 documents
/// `CREATE_NO_WINDOW` as *ignored* when combined with `DETACHED_PROCESS` (or
/// `CREATE_NEW_CONSOLE`), so the pair left the child with **no** console at all
/// — and a console grandchild spawned from a consoleless parent gets a brand-new
/// *visible* one. In a debug build the server and gateway are started via
/// `cargo run`, so every `cargo`, `rustc`, and `pragma-server.exe` in that chain
/// popped a console window: the "command prompts launching at random" during
/// `bun run dev`.
pub fn detach(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

/// Windows process-creation flag: run a console program with no console window.
///
/// Exported for spawners that cannot take a `std::process::Command` — notably
/// `tokio::process::Command`, whose `creation_flags` is its own method — so the
/// value itself still has exactly one definition.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Returns the Unix signal that terminated a child, when available.
/// Windows process exits do not carry a Unix signal.
#[must_use]
pub fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    }
    #[cfg(windows)]
    {
        let _ = status;
        None
    }
}

/// Keeps this process alive through terminal-generated cancellation signals so
/// a supervisor can observe the child it started.
///
/// This is what lets `pragma-cli agent run` report the agent's *real* exit
/// after a Ctrl-C instead of dying first and leaving the host to reconcile an
/// interrupted run.
///
/// **Windows** delivers Ctrl-C and Ctrl-Break as console control events to
/// every process attached to the console, so the default disposition would end
/// the wrapper and the agent at the same time. A safe `ctrlc` handler (the
/// crate wraps `SetConsoleCtrlHandler`) returns `TRUE` for both events and
/// leaves the wrapper running. Control handlers are **not inherited** by child
/// processes, and `ctrlc` registers a real handler rather than the special
/// `SetConsoleCtrlHandler(NULL, TRUE)` ignore flag (that flag *is* inherited),
/// so the agent's TUI still receives Ctrl-C normally.
///
/// **Unix** registers `SIGINT`, `SIGTERM`, and `SIGHUP` against a flag.
/// Signal handlers are reset across `exec`, so the child keeps default
/// dispositions there too. The CLI supervisor currently keeps its own
/// `signal-hook` registration on Unix; this seam is ready for it to adopt.
///
/// Idempotent: later calls return the first call's result instead of failing
/// with a duplicate-handler error.
pub fn survive_terminal_signals() -> Result<(), String> {
    static GUARD: OnceLock<Result<(), String>> = OnceLock::new();
    GUARD.get_or_init(install_terminal_signal_guard).clone()
}

#[cfg(windows)]
fn install_terminal_signal_guard() -> Result<(), String> {
    ctrlc::set_handler(|| {})
        .map_err(|error| format!("could not install the console control handler: {error}"))
}

#[cfg(unix)]
fn install_terminal_signal_guard() -> Result<(), String> {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    let flag = Arc::new(AtomicBool::new(false));
    for signal in [
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&flag))
            .map_err(|error| format!("could not guard terminal signal {signal}: {error}"))?;
    }
    Ok(())
}

/// A process in the host's process table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessEntry {
    /// Pid of this process's parent, used to walk descendants of a shell.
    pub parent_pid: u32,
    /// Executable file name, without any directory part.
    pub name: String,
}

/// Lists every process on the host, keyed by pid.
///
/// Used to attribute a listening TCP port to the terminal session that
/// ultimately spawned the process holding it, which needs the whole
/// parent/child chain rather than one process at a time. The `System` is kept
/// between calls so the two-second port poll refreshes a native snapshot
/// instead of spawning and parsing a new `ps` or PowerShell process.
pub fn list_processes() -> Result<HashMap<u32, ProcessEntry>, String> {
    static PROCESS_SYSTEM: OnceLock<Mutex<System>> = OnceLock::new();

    let mut system = PROCESS_SYSTEM
        .get_or_init(|| Mutex::new(System::new()))
        .lock()
        .map_err(|error| format!("failed to inspect processes: {error}"))?;
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());

    Ok(system
        .processes()
        .iter()
        .map(|(&pid, process)| {
            (
                pid.as_u32(),
                ProcessEntry {
                    parent_pid: process.parent().map_or(0, sysinfo::Pid::as_u32),
                    name: process_entry_name(process),
                },
            )
        })
        .collect())
}

/// Linux's kernel process name is capped at 15 bytes, so load `argv[0]` once
/// when a process first appears. This preserves the full names the old `/proc`
/// enrichment returned without rereading every command line on every poll.
fn process_refresh_kind() -> ProcessRefreshKind {
    let refresh_kind = ProcessRefreshKind::nothing();
    #[cfg(target_os = "linux")]
    let refresh_kind = refresh_kind.with_cmd(sysinfo::UpdateKind::OnlyIfNotSet);
    refresh_kind
}

fn process_entry_name(process: &sysinfo::Process) -> String {
    #[cfg(target_os = "linux")]
    let name = process
        .cmd()
        .first()
        .map_or(process.name(), std::ffi::OsString::as_os_str);
    #[cfg(not(target_os = "linux"))]
    let name = process.name();
    base_name(&name.to_string_lossy())
}

/// Strips any directory part from a program path.
fn base_name(command: &str) -> String {
    Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(command)
        .to_string()
}

/// Ends a single process immediately.
///
/// Returns whether the process was signalled. A `false` result usually means
/// the pid is already gone, which callers generally treat as success — so the
/// helper's own output is captured rather than inherited, like the Windows
/// branch below. Otherwise every such call leaks `kill: 1234: No such process`
/// into the caller's stderr, which reads as a failure of whatever was running.
#[must_use]
pub fn kill(pid: u32) -> bool {
    #[cfg(unix)]
    {
        command("kill")
            .args(["-KILL", &pid.to_string()])
            .output()
            .is_ok_and(|output| output.status.success())
    }
    #[cfg(windows)]
    {
        command("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output()
            .is_ok_and(|output| output.status.success())
    }
}

/// Ends a process together with everything it spawned.
///
/// On Windows `taskkill /T` walks the parent/child chain, which is the
/// supported way to reach the whole tree without opening a job object — that
/// would need the Win32 API and therefore `unsafe`, which this workspace
/// forbids. On Unix the direct children are killed first so they cannot be
/// reparented to init and outlive the request.
#[must_use]
pub fn kill_tree(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let _ = command("pkill")
            .args(["-KILL", "-P", &pid.to_string()])
            .status();
        kill(pid)
    }
    #[cfg(windows)]
    {
        command("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .output()
            .is_ok_and(|output| output.status.success())
    }
}

/// Ends `pid` together with every process descended from it, at any depth.
///
/// [`kill_tree`] only reaches one generation (`pkill -P`/`taskkill /T`'s
/// direct-child view), and a process-group signal (`kill -- -pid`) misses a
/// backgrounded job entirely: an interactive shell's job control puts each
/// `cmd &` in a *new* process group of its own, so it never shares the
/// shell's group even though it stays the shell's child. This instead reads
/// the whole process table once ([`list_processes`]) and walks it by parent
/// pid — which job control does not change — so it reaches a backgrounded
/// job and anything that job goes on to fork, not just what stayed in the
/// shell's own process group.
#[must_use]
pub fn kill_process_tree(pid: u32) -> bool {
    let Ok(processes) = list_processes() else {
        return kill_tree(pid);
    };
    let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&child_pid, entry) in &processes {
        children_by_parent
            .entry(entry.parent_pid)
            .or_default()
            .push(child_pid);
    }
    let mut descendants = vec![pid];
    let mut visited = std::collections::HashSet::from([pid]);
    let mut frontier = vec![pid];
    while let Some(next) = frontier.pop() {
        for &child in children_by_parent.get(&next).into_iter().flatten() {
            if visited.insert(child) {
                descendants.push(child);
                frontier.push(child);
            }
        }
    }
    // The whole tree was captured from one snapshot before any signal went
    // out, so kill order does not matter: every pid killed here was already
    // a confirmed descendant, regardless of which of its ancestors dies (and
    // gets reparented away from) first.
    let mut root_killed = false;
    for target in descendants {
        let ok = kill(target);
        root_killed |= ok && target == pid;
    }
    root_killed
}

/// Pids of running processes whose executable name contains `name` and whose
/// environment holds every `(key, value)` pair in `identity`, compared exactly.
///
/// This identifies one launch, not a program: callers pass variables only the
/// process they started carries (a server's channel and data directory), so a
/// same-named process of another channel never matches, and another user's
/// environment is not readable at all. There is deliberately no way here to
/// find or kill processes by name alone — that once took down every
/// `pragma-server` on the machine to replace one.
#[must_use]
pub fn find_by_environment(name: &str, identity: &[(&str, &std::ffi::OsStr)]) -> Vec<u32> {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        process_refresh_kind().with_environ(sysinfo::UpdateKind::Always),
    );
    system
        .processes()
        .iter()
        .filter(|(_, process)| {
            // On Linux sysinfo lists every thread as its own entry carrying
            // the process's environment; only the process itself is a launch.
            process.thread_kind().is_none()
                && process_entry_name(process).contains(name)
                && identity
                    .iter()
                    .all(|(key, value)| environment_has(process.environ(), key, value))
        })
        .map(|(pid, _)| pid.as_u32())
        .collect()
}

/// Whether `environ` (`KEY=VALUE` entries) sets `key` to exactly `value`.
fn environment_has(environ: &[std::ffi::OsString], key: &str, value: &std::ffi::OsStr) -> bool {
    let mut expected = Vec::from(key.as_bytes());
    expected.push(b'=');
    expected.extend_from_slice(value.as_encoded_bytes());
    environ
        .iter()
        .any(|entry| entry.as_encoded_bytes() == expected.as_slice())
}

/// Reads the executable name a pid currently belongs to.
///
/// Returns `None` when the process is gone or cannot be inspected. Callers use
/// this to confirm a recorded pid has not been recycled before killing it.
#[must_use]
pub fn process_name(pid: u32) -> Option<String> {
    #[cfg(unix)]
    {
        let output = command("ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!name.is_empty()).then_some(name)
    }
    #[cfg(windows)]
    {
        let output = command("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        parse_tasklist_image_name(&String::from_utf8_lossy(&output.stdout))
    }
}

/// Whether a pid is alive *and* still running the expected program.
///
/// The name is compared as a substring so callers can pass `"pragma-gateway"`
/// and match `pragma-gateway.exe`.
#[must_use]
pub fn is_running(pid: u32, expected_name: &str) -> bool {
    process_name(pid).is_some_and(|name| name.contains(expected_name))
}

/// Extracts the image name from a `tasklist /FO CSV /NH` row.
///
/// A miss is reported as `None` rather than a fabricated name: `tasklist`
/// prints an informational line ("No tasks are running...") on stdout with a
/// success status when the filter matches nothing, so an unparsed row must not
/// be mistaken for a live process.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_tasklist_image_name(output: &str) -> Option<String> {
    let row = output.lines().find(|line| line.starts_with('"'))?;
    let name = row.split('"').nth(1)?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};

    use super::{
        environment_has, find_by_environment, is_running, list_processes,
        parse_tasklist_image_name, process_name, survive_terminal_signals,
    };

    #[cfg(windows)]
    #[test]
    fn batch_shim_accepts_spaced_program_and_argument() {
        let dir = tempfile::tempdir().expect("temp directory");
        let spaced = dir.path().join("Program Files");
        std::fs::create_dir(&spaced).expect("directory");
        let script = spaced.join("test shim.cmd");
        std::fs::write(&script, "@echo off\r\necho %~1\r\n").expect("script");
        let output = super::command(&script)
            .arg("C:\\Users\\Jane Doe")
            .output()
            .expect("batch output");
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "C:\\Users\\Jane Doe"
        );
    }

    #[test]
    fn the_host_process_table_includes_this_process() {
        let processes = list_processes().expect("the process table is listable");
        let current = processes
            .get(&std::process::id())
            .expect("the running test process must appear in the process table");
        assert!(!current.name.is_empty(), "the process name must be present");
        #[cfg(target_os = "linux")]
        assert_eq!(
            current.name,
            std::env::current_exe()
                .expect("the test executable path is available")
                .file_name()
                .expect("the test executable has a file name")
                .to_string_lossy(),
            "Linux process names must not be truncated to TASK_COMM_LEN",
        );
    }

    #[test]
    fn an_environment_entry_matches_only_its_exact_value() {
        let environ = [
            OsString::from("PRAGMA_SERVER_CHANNEL=pragma"),
            OsString::from("PATH=/usr/bin"),
        ];
        assert!(environment_has(
            &environ,
            "PRAGMA_SERVER_CHANNEL",
            OsStr::new("pragma")
        ));
        assert!(!environment_has(
            &environ,
            "PRAGMA_SERVER_CHANNEL",
            OsStr::new("pragma-dev")
        ));
        assert!(!environment_has(
            &environ,
            "PRAGMA_SERVER",
            OsStr::new("CHANNEL=pragma")
        ));
        assert!(!environment_has(
            &environ,
            "PRAGMA_APP_DATA_DIR",
            OsStr::new("/tmp")
        ));
    }

    /// Stands in for a server in the test below: a child of this test binary
    /// that just stays alive until it is killed.
    #[test]
    #[ignore = "a helper process for a_launch_is_found_by_its_environment"]
    fn idle_child_for_environment_lookup() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }

    #[test]
    fn a_launch_is_found_by_its_environment() {
        let exe = std::env::current_exe().expect("the test executable path");
        let name = exe
            .file_name()
            .expect("the test executable has a file name")
            .to_string_lossy()
            .into_owned();
        let identity = format!("launch-{}", std::process::id());
        let mut child = std::process::Command::new(&exe)
            .args([
                "--ignored",
                "--exact",
                "process::tests::idle_child_for_environment_lookup",
            ])
            .env("PRAGMA_TEST_LAUNCH", &identity)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn the helper");

        let wanted = [("PRAGMA_TEST_LAUNCH", OsStr::new(&identity))];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut found = find_by_environment(&name, &wanted);
        while found.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
            found = find_by_environment(&name, &wanted);
        }
        let other =
            find_by_environment(&name, &[("PRAGMA_TEST_LAUNCH", OsStr::new("someone-else"))]);
        let _ = child.kill();
        let _ = child.wait();

        assert_eq!(found, [child.id()]);
        assert!(
            other.is_empty(),
            "another launch's identity matched: {other:?}"
        );
    }

    #[test]
    fn the_current_process_is_inspectable() {
        let pid = std::process::id();
        assert!(
            process_name(pid).is_some(),
            "the running test process must be visible to the process lister"
        );
    }

    /// Pid 0 is never a real user process on any supported platform, so it
    /// stands in for the recycled/dead pid a caller must not kill blindly.
    #[test]
    fn an_absent_process_reports_no_name() {
        assert!(!is_running(0, "pragma-gateway"));
    }

    #[test]
    fn a_tasklist_row_yields_its_image_name() {
        let output = "\"pragma-gateway.exe\",\"4242\",\"Console\",\"1\",\"9,000 K\"\r\n";
        assert_eq!(
            parse_tasklist_image_name(output).as_deref(),
            Some("pragma-gateway.exe")
        );
    }

    /// `tasklist` exits successfully when its filter matches nothing. Treating
    /// that message as a process name would make a dead pid look alive, and the
    /// recycled-pid guard would then wave through a kill it should refuse.
    #[test]
    fn a_tasklist_miss_is_not_mistaken_for_a_process() {
        let output = "INFO: No tasks are running which match the specified criteria.\r\n";
        assert_eq!(parse_tasklist_image_name(output), None);
    }

    #[test]
    fn an_empty_tasklist_response_yields_nothing() {
        assert_eq!(parse_tasklist_image_name(""), None);
    }

    /// Every supported target must install a real guard. A `cfg(not(unix))`
    /// no-op would compile here on Windows but leave the wrapper to die before
    /// it reports the child's exit, so the assertion runs on both families.
    #[test]
    fn terminal_signal_guarding_is_implemented_and_idempotent() {
        assert!(
            survive_terminal_signals().is_ok(),
            "installing the terminal signal guard must succeed"
        );
        assert!(
            survive_terminal_signals().is_ok(),
            "a second call must return the first result instead of a duplicate-handler error"
        );
    }
}

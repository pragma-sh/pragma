//! Where the host's sidecars live, and how to run a one-shot one.
//!
//! Every supervisor here (`pragma-plugins`, `pragma-watch`, `pragma-github`,
//! the fanout host) resolves its executable the same way and, in a dev build,
//! runs the TypeScript entry point through `bun` instead. That resolution
//! belongs in one place: three copies of it drifted apart once already, and a
//! sidecar that resolves differently from its neighbours fails only in a
//! packaged build.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use pragma_core::bounded_child::{self, Limits};

pub mod supervise;

/// Longest a one-shot sidecar may run before it is killed with its tree.
///
/// Generous on purpose: an AI commit plan or pull-request draft waits on a
/// model. The bound exists so a wedged sidecar costs one failed request, not a
/// connection thread and three pipes held for the life of the server.
pub const ONESHOT_TIMEOUT: Duration = Duration::from_mins(10);

/// Most stdout a one-shot sidecar may return (its result is one JSON line).
const ONESHOT_MAX_STDOUT: usize = 32 * 1024 * 1024;

/// Most stderr kept from a one-shot sidecar for its error message.
const ONESHOT_MAX_STDERR: usize = 64 * 1024;

/// A sidecar's file name on this platform.
///
/// Never a bare string: on Windows the executable is `pragma-github.exe`, and a
/// suffix-less path is both unreadable and not something an agent resolving it
/// from `PATH` can execute.
pub fn executable_name(name: &str) -> String {
    let suffix = std::env::consts::EXE_SUFFIX;
    if suffix.is_empty() || name.ends_with(suffix) {
        name.to_string()
    } else {
        format!("{name}{suffix}")
    }
}

/// Absolute path of a packaged sidecar, beside this executable.
pub fn sidecar_executable(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|parent| parent.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// The repository root, for dev builds that run a sidecar from source.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")))
        .to_path_buf()
}

/// Builds the command that runs a sidecar: its TypeScript entry point under
/// `bun` in a dev build, the compiled binary otherwise.
///
/// Always through `pragma_platform::process::command`, never a bare
/// `Command::new`: a console program started from a GUI process pops a console
/// window on Windows without `CREATE_NO_WINDOW`.
pub fn sidecar_command(name: &str, dev_entry: &str) -> Command {
    if cfg!(debug_assertions) {
        let mut command = pragma_platform::process::command("bun");
        command.arg(dev_entry).current_dir(workspace_root());
        command
    } else {
        pragma_platform::process::command(sidecar_executable(&executable_name(name)))
    }
}

/// Runs a one-shot sidecar command and returns the last JSON line it printed,
/// killing it (and anything it started) after [`ONESHOT_TIMEOUT`].
///
/// One-shot rather than supervised: these calls are user-initiated, infrequent,
/// and independent, so a process per call costs nothing and keeps a crash from
/// taking down anything else. `stdin_data` carries a payload too long or too
/// private for a command line — a pull request body, a token.
pub fn run_oneshot(
    name: &str,
    dev_entry: &str,
    args: &[&str],
    env: &[(&str, &str)],
    stdin_data: Option<&str>,
) -> Result<serde_json::Value, String> {
    run_oneshot_within(name, dev_entry, args, env, stdin_data, ONESHOT_TIMEOUT)
}

/// [`run_oneshot`] with an explicit time limit.
pub fn run_oneshot_within(
    name: &str,
    dev_entry: &str,
    args: &[&str],
    env: &[(&str, &str)],
    stdin_data: Option<&str>,
    timeout: Duration,
) -> Result<serde_json::Value, String> {
    let mut command = sidecar_command(name, dev_entry);
    command.args(args).envs(env.iter().copied());
    run_oneshot_command(name, command, stdin_data, timeout)
}

/// Runs an already-built one-shot command with the shared bounds and result
/// rules. Split from [`run_oneshot_within`] so tests can drive any program.
fn run_oneshot_command(
    name: &str,
    mut command: Command,
    stdin_data: Option<&str>,
    timeout: Duration,
) -> Result<serde_json::Value, String> {
    command
        .stdin(if stdin_data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = command
        .spawn()
        .map_err(|error| format!("spawn {name}: {error}"))?;
    // The payload is written on its own thread inside `bounded_child::run`,
    // and dropping that handle closes the pipe — which is what tells a sidecar
    // reading all of stdin that the payload is complete.
    let output = bounded_child::run(
        child,
        stdin_data.map(|data| data.as_bytes().to_vec()),
        &Limits {
            timeout,
            max_stdout: ONESHOT_MAX_STDOUT,
            max_stderr: ONESHOT_MAX_STDERR,
            kill_tree: true,
        },
    )
    .map_err(|error| format!("{name} {error}"))?;
    if output.stdout_overflowed {
        return Err(format!("{name} output exceeds {ONESHOT_MAX_STDOUT} bytes"));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .next_back();
    let Some(value) = last else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{name} produced no result: {}", stderr.trim()));
    };
    // The sidecar reports its own failures as an `error` event; a non-zero exit
    // with no such event still has to fail rather than look like success.
    if let Some(error) = value.get("error").and_then(serde_json::Value::as_str) {
        return Err(error.to_string());
    }
    if !output.status.success() {
        return Err(format!("{name} exited with {}", output.status));
    }
    Ok(value)
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::{Duration, Instant};

    use super::run_oneshot_command;

    fn sh(script: &str) -> std::process::Command {
        let mut command = pragma_platform::process::command("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn returns_the_last_json_line() {
        let value = run_oneshot_command(
            "fake",
            sh(r#"cat >/dev/null; echo '{"a":1}'; echo noise; echo '{"b":2}'"#),
            Some("payload"),
            Duration::from_secs(10),
        )
        .expect("result");
        assert_eq!(value["b"], 2);
    }

    #[test]
    fn a_reported_error_and_a_bad_exit_are_failures() {
        let error = run_oneshot_command(
            "fake",
            sh(r#"echo '{"error":"nope"}'"#),
            None,
            Duration::from_secs(10),
        )
        .expect_err("error event");
        assert_eq!(error, "nope");
        let error = run_oneshot_command(
            "fake",
            sh(r#"echo '{"ok":true}'; exit 4"#),
            None,
            Duration::from_secs(10),
        )
        .expect_err("bad exit");
        assert!(error.contains("exited with"), "{error}");
    }

    #[test]
    fn a_hung_sidecar_is_killed_at_the_timeout() {
        let started = Instant::now();
        let error = run_oneshot_command(
            "fake",
            sh("sleep 60"),
            Some("payload"),
            Duration::from_millis(300),
        )
        .expect_err("timeout");
        assert!(error.contains("timed out"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_missing_sidecar_is_a_spawn_error() {
        let error = run_oneshot_command(
            "fake",
            pragma_platform::process::command("/definitely/not/a/sidecar"),
            None,
            Duration::from_secs(10),
        )
        .expect_err("spawn");
        assert!(error.starts_with("spawn fake"), "{error}");
    }
}

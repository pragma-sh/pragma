//! Run a one-shot child process without letting it hang or flood its caller.
//!
//! `Command::output` / `Child::wait_with_output` wait forever, buffer unbounded
//! output, and — when the caller writes stdin first — deadlock against a child
//! that fills its stdout pipe before reading its input. A long-lived host
//! cannot afford any of that: every connection thread stuck on a wedged child
//! is one more thread and three more file descriptors that never come back.
//!
//! [`run`] services each pipe on its own thread, waits against a deadline,
//! kills the child (and, optionally, its process tree) on overrun, always
//! reaps it, and keeps at most a fixed number of output bytes.

use std::io::{self, Read, Write};
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How often the caller checks whether the child has exited.
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// How long the pipes may stay open after the child is gone. A descendant
/// that inherited stdout (a daemon the child started) can hold it open
/// indefinitely; past this the caller stops waiting for it.
const PIPE_GRACE: Duration = Duration::from_secs(5);

/// Bounds for one child run.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Longest the child may run before it is killed.
    pub timeout: Duration,
    /// Most stdout bytes kept; the rest is drained and discarded.
    pub max_stdout: usize,
    /// Most stderr bytes kept; the rest is drained and discarded.
    pub max_stderr: usize,
    /// Kill the child's descendants too on a timeout (for a child that runs
    /// others, such as a `bun` sidecar), not just the child itself.
    pub kill_tree: bool,
}

/// What a child that exited on its own produced.
#[derive(Debug)]
pub struct Output {
    /// How it exited.
    pub status: ExitStatus,
    /// Up to [`Limits::max_stdout`] bytes of stdout.
    pub stdout: Vec<u8>,
    /// Up to [`Limits::max_stderr`] bytes of stderr.
    pub stderr: Vec<u8>,
    /// Whether stdout was longer than [`Limits::max_stdout`].
    pub stdout_overflowed: bool,
}

/// Why a child produced no [`Output`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    /// It ran past [`Limits::timeout`] and was killed.
    TimedOut(Duration),
    /// Its status could not be read; it was killed.
    Wait(String),
    /// A pipe worker thread could not be started; the child was killed.
    Thread(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut(limit) => write!(formatter, "timed out after {}s", limit.as_secs()),
            Self::Wait(error) => write!(formatter, "wait: {error}"),
            Self::Thread(error) => write!(formatter, "pipe worker: {error}"),
        }
    }
}

/// Feeds `stdin_data` to a started child (whose stdio the caller set to piped
/// where it wants them serviced), waits within the limits, and collects its output.
///
/// The child is always reaped before this returns, so it never leaves a zombie.
pub fn run(
    mut child: Child,
    stdin_data: Option<Vec<u8>>,
    limits: &Limits,
) -> Result<Output, RunError> {
    // Every pipe is serviced on its own thread so a child that stops reading
    // or floods one stream can never deadlock the caller; the deadline below
    // is the only thing the caller waits on.
    //
    // Workers are created fallibly: a host out of threads must fail this one
    // request, not panic the long-lived process that called it.
    let workers = start_workers(&mut child, stdin_data, limits);
    let (writer, stdout, stderr) = match workers {
        Ok(workers) => workers,
        Err(error) => {
            stop(&mut child, limits);
            return Err(RunError::Thread(error.to_string()));
        }
    };

    let deadline = Instant::now() + limits.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                break Err(RunError::TimedOut(limits.timeout))
            }
            Ok(None) => thread::sleep(POLL_INTERVAL),
            Err(error) => break Err(RunError::Wait(error.to_string())),
        }
    };
    if status.is_err() {
        stop(&mut child, limits);
    }
    // The writer is never joined: it ends when the child's stdin closes, and
    // a descendant holding that pipe must not hold this caller too.
    drop(writer);
    let pipes_deadline = Instant::now() + PIPE_GRACE;
    let (stdout, stdout_overflowed) = join_drain(stdout, pipes_deadline);
    let (stderr, _) = join_drain(stderr, pipes_deadline);
    Ok(Output {
        status: status?,
        stdout,
        stderr,
        stdout_overflowed,
    })
}

/// A drain worker's eventual `(kept bytes, overflowed)`.
type Drained = Receiver<(Vec<u8>, bool)>;

/// The stdin writer and the stdout/stderr drains, each on its own thread.
type Workers = (Option<JoinHandle<()>>, Option<Drained>, Option<Drained>);

/// Starts a worker for each pipe the caller set up. On an error the workers
/// already started end on their own once the caller kills the child.
fn start_workers(
    child: &mut Child,
    stdin_data: Option<Vec<u8>>,
    limits: &Limits,
) -> io::Result<Workers> {
    let writer = match (child.stdin.take(), stdin_data) {
        (Some(mut stdin), Some(data)) => Some(
            thread::Builder::new()
                .name("bounded-child-stdin".to_string())
                .spawn(move || {
                    // A child that dies early closes the pipe; that is
                    // reported through its exit status instead.
                    let _ = stdin.write_all(&data);
                })?,
        ),
        // Dropping an unused stdin closes it, so a child reading to EOF ends.
        _ => None,
    };
    let stdout = child
        .stdout
        .take()
        .map(|pipe| drain(pipe, limits.max_stdout))
        .transpose()?;
    let stderr = child
        .stderr
        .take()
        .map(|pipe| drain(pipe, limits.max_stderr))
        .transpose()?;
    Ok((writer, stdout, stderr))
}

/// Kills the child (with every descendant, at any depth, when the limits ask
/// for it) and reaps it, so it leaves no zombie and its pipes close — which is
/// what lets the drain workers finish.
fn stop(child: &mut Child, limits: &Limits) {
    if limits.kill_tree {
        // Recursive: a sidecar's shell's grandchild would otherwise survive
        // and keep the drains' pipes open.
        let _ = pragma_platform::process::kill_process_tree(child.id());
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads a pipe to EOF on its own thread, keeping at most `limit` bytes and
/// discarding the rest so the writer never blocks on a full pipe.
fn drain(mut pipe: impl Read + Send + 'static, limit: usize) -> io::Result<Drained> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("bounded-child-drain".to_string())
        .spawn(move || {
            let mut kept = Vec::new();
            let mut overflowed = false;
            let mut buffer = vec![0_u8; 16 * 1024];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        let chunk = buffer.get(..read).unwrap_or_default();
                        let room = limit.saturating_sub(kept.len());
                        if chunk.len() > room {
                            overflowed = true;
                        }
                        kept.extend_from_slice(
                            chunk.get(..room.min(chunk.len())).unwrap_or_default(),
                        );
                    }
                }
            }
            let _ = sender.send((kept, overflowed));
        })?;
    Ok(receiver)
}

/// Waits for a drain thread until `deadline`; a pipe still held open past it
/// yields nothing rather than blocking the caller.
fn join_drain(receiver: Option<Drained>, deadline: Instant) -> (Vec<u8>, bool) {
    receiver
        .and_then(|receiver| {
            receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
        })
        .unwrap_or_default()
}

#[cfg(all(test, unix))]
mod tests {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use super::{run, Limits, RunError};

    fn limits(timeout: Duration) -> Limits {
        Limits {
            timeout,
            max_stdout: 16,
            max_stderr: 16,
            kill_tree: true,
        }
    }

    fn sh(script: &str) -> std::process::Child {
        pragma_platform::process::command("sh")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn sh")
    }

    #[test]
    fn collects_output_and_feeds_stdin() {
        let output = run(
            sh("cat; echo err >&2"),
            Some(b"hello".to_vec()),
            &limits(Duration::from_secs(10)),
        )
        .expect("run");
        assert!(output.status.success());
        assert_eq!(output.stdout, b"hello");
        assert_eq!(output.stderr, b"err\n");
        assert!(!output.stdout_overflowed);
    }

    #[test]
    fn caps_output_without_blocking_the_child() {
        let output = run(
            sh("head -c 1000000 /dev/zero"),
            None,
            &limits(Duration::from_secs(10)),
        )
        .expect("run");
        assert!(output.status.success());
        assert_eq!(output.stdout.len(), 16);
        assert!(output.stdout_overflowed);
    }

    #[test]
    fn kills_a_child_that_overruns() {
        let started = Instant::now();
        let error =
            run(sh("sleep 60"), None, &limits(Duration::from_millis(300))).expect_err("timeout");
        assert_eq!(error, RunError::TimedOut(Duration::from_millis(300)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_timeout_kills_grandchildren_holding_the_pipes() {
        // `sleep` is the child's grandchild (`; true` stops the inner shell
        // exec'ing it) and inherits stdout. A one-generation kill leaves it
        // holding the pipe, so the caller would sit out the whole pipe grace.
        let started = Instant::now();
        let error = run(
            sh("sh -c 'sleep 60; true' & wait"),
            None,
            &limits(Duration::from_millis(300)),
        )
        .expect_err("timeout");
        assert_eq!(error, RunError::TimedOut(Duration::from_millis(300)));
        assert!(started.elapsed() < super::PIPE_GRACE);
    }

    #[test]
    fn a_child_that_never_reads_stdin_cannot_deadlock_the_writer() {
        // 1 MiB of stdin into a child that ignores it: the writer thread's
        // write fails once the child exits, instead of blocking the caller.
        let output = run(
            sh("exit 3"),
            Some(vec![0; 1024 * 1024]),
            &limits(Duration::from_secs(10)),
        )
        .expect("run");
        assert_eq!(output.status.code(), Some(3));
    }
}

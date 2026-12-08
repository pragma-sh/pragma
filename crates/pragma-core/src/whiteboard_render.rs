//! Whiteboard PNG rendering, isolated in a one-shot helper process.
//!
//! Rendering runs the bundled Excalidraw core inside V8 (`excalidraw-image` ->
//! `deno_core`). V8 does not report resource exhaustion as an error: it calls
//! its fatal-OOM handler, which aborts the **whole process**. Running it inside
//! `pragma-server` therefore meant one bad render took every terminal down with
//! it — the server log carried hundreds of
//! `Fatal process out of memory: Failed to reserve virtual memory for CodeRange`
//! aborts, each followed by a fresh boot, from renders that built a V8 isolate
//! per request on the server's per-connection threads.
//!
//! A long-lived host therefore never calls V8 itself. It holds a
//! [`WhiteboardRenderer`] describing how to start the helper, and each render
//! re-executes a binary in helper mode ([`HELPER_ARG`]): scene JSON on stdin,
//! a framed PNG on stdout, a non-zero exit and a message on stderr on failure.
//! The caller bounds every render with a timeout (and kills the helper on
//! overrun), caps how many helpers run at once, caps the output it accepts, and
//! returns every failure — a crash, an abort, a hang — as an error value.
//!
//! Only a process that dispatches [`run_helper_if_requested`] at the top of its
//! `main` can serve as the default helper: [`WhiteboardRenderer::current_exe`]
//! refuses to re-execute a binary that never registered that dispatch, so a
//! host that links this crate without it (the desktop app) gets an error rather
//! than a second copy of itself.

use std::ffi::OsString;
use std::fmt;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use excalidraw_image::argv::Args as RenderArgs;
use excalidraw_image::engine::Engine;
use excalidraw_image::raster::{svg_to_png, RasterOptions};
use pragma_constants::CONSTANTS;

use crate::bounded_child::{self, Limits, RunError};
use crate::CoreError;

/// First argument that puts a host binary into whiteboard-render helper mode.
pub const HELPER_ARG: &str = "--render-whiteboard";

/// Second argument selecting the dark theme for a helper render.
const DARK_ARG: &str = "--dark";

/// Marker line that precedes the PNG on the helper's stdout. Anything printed
/// before it (a V8 warning, a test harness banner) is ignored.
const FRAME_MARKER: &[u8] = b"\0PRAGMA-WHITEBOARD-PNG ";

/// How long one helper may run before it is killed.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Helpers allowed to run at once; further renders queue behind them.
const DEFAULT_MAX_CONCURRENT: usize = 2;

/// Largest PNG a helper may return. A render is capped at
/// `whiteboards.maxRenderDimension` squared RGBA pixels, which compresses far
/// below this; anything bigger is a misbehaving helper, not a whiteboard.
const MAX_PNG_BYTES: usize = 64 * 1024 * 1024;

/// Most of a helper's stderr kept for the error message.
const MAX_STDERR_BYTES: usize = 8 * 1024;

/// Set by [`run_helper_if_requested`]: this binary dispatches helper mode.
static HELPER_DISPATCH: AtomicBool = AtomicBool::new(false);

/// Why an out-of-process render failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// This binary never registered helper dispatch, so it cannot re-execute itself.
    NoHelper,
    /// The helper could not be started.
    Spawn(String),
    /// Every render slot stayed busy for the whole timeout.
    Busy,
    /// The helper ran past its timeout and was killed.
    TimedOut(Duration),
    /// The helper was killed by a signal or aborted (a V8 fatal error lands here).
    Crashed { status: String, stderr: String },
    /// The helper reported a render failure.
    Failed(String),
    /// The helper wrote more than [`MAX_PNG_BYTES`].
    OutputTooLarge,
    /// The helper exited successfully but its output was not a framed PNG.
    Malformed(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHelper => write!(
                formatter,
                "this process cannot render whiteboards (no render helper registered)"
            ),
            Self::Spawn(error) => write!(formatter, "start whiteboard renderer: {error}"),
            Self::Busy => write!(formatter, "whiteboard renderer is busy; try again"),
            Self::TimedOut(limit) => write!(
                formatter,
                "whiteboard render timed out after {}s",
                limit.as_secs()
            ),
            Self::Crashed { status, stderr } => {
                write!(formatter, "whiteboard renderer crashed ({status})")?;
                if stderr.is_empty() {
                    Ok(())
                } else {
                    write!(formatter, ": {stderr}")
                }
            }
            Self::Failed(error) => write!(formatter, "render whiteboard: {error}"),
            Self::OutputTooLarge => write!(
                formatter,
                "whiteboard renderer output exceeds {MAX_PNG_BYTES} bytes"
            ),
            Self::Malformed(reason) => {
                write!(formatter, "whiteboard renderer returned no image: {reason}")
            }
        }
    }
}

impl From<RenderError> for CoreError {
    fn from(error: RenderError) -> Self {
        Self::Operation(error.to_string())
    }
}

/// Which program a [`WhiteboardRenderer`] starts.
#[derive(Debug, Clone)]
enum Program {
    /// This executable, in helper mode — only valid once dispatch is registered.
    CurrentExe,
    /// An explicit program and leading arguments.
    Explicit(PathBuf, Vec<OsString>),
}

/// A counting semaphore whose waits are bounded.
#[derive(Debug)]
struct Slots {
    in_use: Mutex<usize>,
    freed: Condvar,
    max: usize,
}

impl Slots {
    fn acquire(self: &Arc<Self>, timeout: Duration) -> Result<SlotGuard, RenderError> {
        let deadline = Instant::now() + timeout;
        // A panic while holding this lock cannot leave the count wrong (the
        // only mutations are a single increment/decrement), so a poisoned lock
        // is recovered rather than disabling rendering for the process.
        let mut in_use = self.in_use.lock().unwrap_or_else(PoisonError::into_inner);
        while *in_use >= self.max {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(RenderError::Busy);
            }
            in_use = self
                .freed
                .wait_timeout(in_use, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *in_use += 1;
        Ok(SlotGuard {
            slots: Arc::clone(self),
        })
    }
}

/// Releases one render slot on drop.
struct SlotGuard {
    slots: Arc<Slots>,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        let mut in_use = self
            .slots
            .in_use
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *in_use = in_use.saturating_sub(1);
        self.slots.freed.notify_one();
    }
}

/// How a long-lived host renders whiteboards: by starting a helper process.
///
/// Cloning shares the concurrency cap, so every clone counts against the same
/// limit.
#[derive(Debug, Clone)]
pub struct WhiteboardRenderer {
    program: Program,
    envs: Vec<(OsString, OsString)>,
    timeout: Duration,
    slots: Arc<Slots>,
}

impl WhiteboardRenderer {
    /// Re-executes this binary with [`HELPER_ARG`]. Rendering fails with
    /// [`RenderError::NoHelper`] unless the binary called
    /// [`run_helper_if_requested`] at the top of its `main`.
    #[must_use]
    pub fn current_exe() -> Self {
        Self::with_program(Program::CurrentExe)
    }

    /// Starts `program` with `args` followed by the helper's own arguments.
    #[must_use]
    pub fn command(program: impl Into<PathBuf>, args: impl IntoIterator<Item = OsString>) -> Self {
        Self::with_program(Program::Explicit(
            program.into(),
            args.into_iter().collect(),
        ))
    }

    fn with_program(program: Program) -> Self {
        Self {
            program,
            envs: Vec::new(),
            timeout: DEFAULT_TIMEOUT,
            slots: Arc::new(Slots {
                in_use: Mutex::new(0),
                freed: Condvar::new(),
                max: DEFAULT_MAX_CONCURRENT,
            }),
        }
    }

    /// Adds an environment variable to every helper this renderer starts.
    #[must_use]
    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.envs.push((key.into(), value.into()));
        self
    }

    /// Replaces the per-render timeout (also the longest a render queues for a slot).
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Renders an Excalidraw scene (as JSON) to PNG bytes in a helper process.
    pub fn render_png(&self, scene: &str, dark: bool) -> Result<Vec<u8>, RenderError> {
        let _slot = self.slots.acquire(self.timeout)?;
        let mut command = match &self.program {
            Program::CurrentExe => {
                if !HELPER_DISPATCH.load(Ordering::SeqCst) {
                    return Err(RenderError::NoHelper);
                }
                let exe = std::env::current_exe()
                    .map_err(|error| RenderError::Spawn(error.to_string()))?;
                pragma_platform::process::command(exe)
            }
            Program::Explicit(program, args) => {
                let mut command = pragma_platform::process::command(program);
                command.args(args);
                command
            }
        };
        command.arg(HELPER_ARG);
        if dark {
            command.arg(DARK_ARG);
        }
        command
            .envs(self.envs.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command
            .spawn()
            .map_err(|error| RenderError::Spawn(error.to_string()))?;
        run_helper_child(child, scene.as_bytes().to_vec(), self.timeout)
    }
}

/// Feeds a started helper, waits for it within `timeout`, and decodes its output.
fn run_helper_child(
    child: Child,
    stdin_data: Vec<u8>,
    timeout: Duration,
) -> Result<Vec<u8>, RenderError> {
    let limits = Limits {
        timeout,
        max_stdout: MAX_PNG_BYTES + FRAME_MARKER.len() + 32,
        max_stderr: MAX_STDERR_BYTES,
        // The helper starts no processes of its own.
        kill_tree: false,
    };
    let output =
        bounded_child::run(child, Some(stdin_data), &limits).map_err(|error| match error {
            RunError::TimedOut(limit) => RenderError::TimedOut(limit),
            RunError::Wait(error) => RenderError::Spawn(format!("wait: {error}")),
            RunError::Thread(error) => RenderError::Spawn(format!("pipe worker: {error}")),
        })?;
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(match output.status.code() {
            Some(1) => RenderError::Failed(if stderr.is_empty() {
                "renderer exited with status 1".to_string()
            } else {
                stderr
            }),
            _ => RenderError::Crashed {
                status: output.status.to_string(),
                stderr,
            },
        });
    }
    if output.stdout_overflowed {
        return Err(RenderError::OutputTooLarge);
    }
    decode_frame(&output.stdout)
}

/// Writes `png` to `out` behind the frame marker and its length.
fn encode_frame(out: &mut impl Write, png: &[u8]) -> std::io::Result<()> {
    out.write_all(FRAME_MARKER)?;
    writeln!(out, "{}", png.len())?;
    out.write_all(png)?;
    out.flush()
}

/// Extracts the PNG from a helper's stdout, ignoring anything before the marker.
fn decode_frame(stdout: &[u8]) -> Result<Vec<u8>, RenderError> {
    let start = stdout
        .windows(FRAME_MARKER.len())
        .position(|window| window == FRAME_MARKER)
        .ok_or_else(|| RenderError::Malformed("missing frame marker".to_string()))?;
    let rest = stdout.get(start + FRAME_MARKER.len()..).unwrap_or_default();
    let newline = rest
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or_else(|| RenderError::Malformed("missing frame length".to_string()))?;
    let length = std::str::from_utf8(rest.get(..newline).unwrap_or_default())
        .ok()
        .and_then(|text| text.trim().parse::<usize>().ok())
        .ok_or_else(|| RenderError::Malformed("invalid frame length".to_string()))?;
    if length > MAX_PNG_BYTES {
        return Err(RenderError::OutputTooLarge);
    }
    let png = rest
        .get(newline + 1..)
        .and_then(|body| body.get(..length))
        .ok_or_else(|| RenderError::Malformed("truncated image".to_string()))?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(RenderError::Malformed("not a PNG".to_string()));
    }
    Ok(png.to_vec())
}

/// Helper-mode entry point. Call it first thing in `main`: when this process
/// was started as a render helper it renders, writes the result, and returns
/// the exit code to exit with; otherwise it returns `None` and registers this
/// binary as able to serve [`WhiteboardRenderer::current_exe`].
#[must_use]
pub fn run_helper_if_requested() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(HELPER_ARG)) {
        HELPER_DISPATCH.store(true, Ordering::SeqCst);
        return None;
    }
    let dark = args.any(|arg| arg == DARK_ARG);
    Some(run_helper(dark))
}

/// Renders the scene on stdin and writes the framed PNG to stdout. Returns 0 on
/// success, 1 (with a message on stderr) on a render failure.
fn run_helper(dark: bool) -> i32 {
    let result = read_scene().and_then(|scene| render_png_in_process(&scene, dark));
    match result {
        Ok(png) => {
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            match encode_frame(&mut out, &png) {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("write image: {error}");
                    1
                }
            }
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn read_scene() -> Result<String, String> {
    let max = usize::try_from(CONSTANTS.whiteboards.max_scene_bytes.get()).unwrap_or(usize::MAX);
    let mut scene = String::new();
    std::io::stdin()
        .lock()
        .take(u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1))
        .read_to_string(&mut scene)
        .map_err(|error| format!("read scene: {error}"))?;
    if scene.len() > max {
        return Err(format!("scene exceeds {max} bytes"));
    }
    Ok(scene)
}

/// Renders a scene to PNG with V8 **in this process**. Only the helper may
/// call this: a V8 fatal error aborts the calling process.
fn render_png_in_process(scene: &str, dark: bool) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|error| format!("renderer runtime: {error}"))?;
    let options = RenderArgs {
        dark,
        ..RenderArgs::default()
    }
    .opts_json(false);
    // Not `Engine::new_cached`: on a cache miss it re-executes the current
    // binary to bake a snapshot, and the current binary is a Pragma host.
    let mut engine = Engine::new();
    let svg = runtime
        .block_on(engine.render(scene, &options))
        .map_err(|error| error.to_string())?
        .svg;
    let max = u32::try_from(CONSTANTS.whiteboards.max_render_dimension.get())
        .map_err(|error| error.to_string())?;
    svg_to_png(
        &svg,
        &RasterOptions {
            scale: None,
            max: Some(max),
        },
    )
    .map_err(|error| format!("rasterize whiteboard: {error}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::{Duration, Instant};

    use super::{decode_frame, encode_frame, RenderError, WhiteboardRenderer, FRAME_MARKER};

    /// Environment variable that turns [`helper_process_entry`] into a fake helper.
    const MODE_ENV: &str = "PRAGMA_TEST_WHITEBOARD_HELPER";

    /// Test name the fake helper runs as.
    const ENTRY: &str = "whiteboard_render::tests::helper_process_entry";

    pub(crate) const RECTANGLE_SCENE: &str = r##"{"type":"excalidraw","version":2,"source":"pragma","elements":[{"id":"rectangle-1","type":"rectangle","x":0,"y":0,"width":100,"height":50,"angle":0,"strokeColor":"#000000","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"solid","roughness":1,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"boundElements":null,"updated":0,"link":null,"locked":false}],"appState":{"viewBackgroundColor":"#ffffff"},"files":{}}"##;

    /// A renderer that re-runs this test binary as a helper in `mode`.
    pub(crate) fn fake_helper(mode: &str) -> WhiteboardRenderer {
        let exe = std::env::current_exe().expect("test binary path");
        WhiteboardRenderer::command(
            exe,
            ["--exact", ENTRY, "--nocapture", "--test-threads=1", "--"]
                .into_iter()
                .map(Into::into),
        )
        .env(MODE_ENV, mode)
    }

    /// Not a test of its own: when [`MODE_ENV`] is set, this process is a
    /// helper started by one of the tests below, and it never returns.
    #[test]
    fn helper_process_entry() {
        let Ok(mode) = std::env::var(MODE_ENV) else {
            return;
        };
        let dark = std::env::args().any(|arg| arg == super::DARK_ARG);
        let code = match mode.as_str() {
            "render" => super::run_helper(dark),
            "abort" => std::process::abort(),
            "hang" => {
                std::thread::sleep(Duration::from_secs(120));
                0
            }
            "fail" => {
                eprintln!("scene is cursed");
                1
            }
            "garbage" => {
                println!("hello, not an image");
                0
            }
            "flood" => {
                let mut out = std::io::stdout().lock();
                let chunk = vec![0_u8; 1024 * 1024];
                for _ in 0..80 {
                    if std::io::Write::write_all(&mut out, &chunk).is_err() {
                        break;
                    }
                }
                0
            }
            _ => 2,
        };
        std::process::exit(code);
    }

    #[test]
    fn helper_round_trip_renders_light_and_dark_pngs() {
        let renderer = fake_helper("render");
        let light = renderer.render_png(RECTANGLE_SCENE, false).expect("light");
        let dark = renderer.render_png(RECTANGLE_SCENE, true).expect("dark");
        assert!(light.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(dark.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_ne!(light, dark);
    }

    #[test]
    fn helper_reports_an_invalid_scene_as_a_render_failure() {
        let error = fake_helper("render")
            .render_png("{not json", false)
            .expect_err("invalid scene");
        assert!(matches!(error, RenderError::Failed(_)), "{error:?}");
    }

    #[test]
    fn aborting_helper_is_an_error_not_a_crash() {
        let error = fake_helper("abort")
            .render_png(RECTANGLE_SCENE, false)
            .expect_err("abort");
        assert!(matches!(error, RenderError::Crashed { .. }), "{error:?}");
    }

    #[test]
    fn hung_helper_is_killed_at_the_timeout() {
        let started = Instant::now();
        let error = fake_helper("hang")
            .timeout(Duration::from_secs(2))
            .render_png(RECTANGLE_SCENE, false)
            .expect_err("timeout");
        assert_eq!(error, RenderError::TimedOut(Duration::from_secs(2)));
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn failing_helper_surfaces_its_stderr() {
        let error = fake_helper("fail")
            .render_png(RECTANGLE_SCENE, false)
            .expect_err("failure");
        assert_eq!(error, RenderError::Failed("scene is cursed".to_string()));
    }

    #[test]
    fn helper_output_must_be_a_framed_png() {
        let error = fake_helper("garbage")
            .render_png(RECTANGLE_SCENE, false)
            .expect_err("garbage");
        assert!(matches!(error, RenderError::Malformed(_)), "{error:?}");
    }

    #[test]
    fn flooding_helper_is_capped() {
        let error = fake_helper("flood")
            .render_png(RECTANGLE_SCENE, false)
            .expect_err("flood");
        assert_eq!(error, RenderError::OutputTooLarge);
    }

    #[test]
    fn missing_helper_binary_is_a_spawn_error() {
        let error = WhiteboardRenderer::command("/definitely/not/a/pragma/helper", [])
            .render_png(RECTANGLE_SCENE, false)
            .expect_err("spawn");
        assert!(matches!(error, RenderError::Spawn(_)), "{error:?}");
    }

    #[test]
    fn current_exe_without_dispatch_refuses_to_re_execute() {
        // The test binary never calls `run_helper_if_requested`.
        let error = WhiteboardRenderer::current_exe()
            .render_png(RECTANGLE_SCENE, false)
            .expect_err("no helper");
        assert_eq!(error, RenderError::NoHelper);
    }

    #[test]
    fn concurrency_is_capped_and_waiting_is_bounded() {
        let renderer = fake_helper("hang").timeout(Duration::from_millis(600));
        let busy: Vec<_> = (0..2)
            .map(|_| {
                let renderer = renderer.clone();
                std::thread::spawn(move || renderer.render_png(RECTANGLE_SCENE, false))
            })
            .collect();
        std::thread::sleep(Duration::from_millis(150));
        // Both slots are held by hung helpers; a third render cannot start
        // before they are killed, and its wait is bounded by the same timeout.
        let third = renderer.render_png(RECTANGLE_SCENE, false);
        assert!(matches!(
            third,
            Err(RenderError::Busy | RenderError::TimedOut(_))
        ));
        for handle in busy {
            assert!(matches!(
                handle.join().expect("render thread"),
                Err(RenderError::TimedOut(_))
            ));
        }
    }

    #[test]
    fn frame_ignores_leading_noise() {
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let mut out = b"running 1 test\n".to_vec();
        encode_frame(&mut out, &png).expect("encode");
        out.extend_from_slice(b"trailing");
        assert_eq!(decode_frame(&out).expect("decode"), png);
        let mut truncated = FRAME_MARKER.to_vec();
        truncated.extend_from_slice(b"100\n\x89PNG");
        assert!(matches!(
            decode_frame(&truncated),
            Err(RenderError::Malformed(_))
        ));
    }
}

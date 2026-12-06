# crates/pragma-client - Native Client Transport

Rust client library used by the Tauri app and future CLI code. It owns frame I/O,
local/remote connection decisions, and the SSH streamlocal bridge.

## Responsibilities

- Synchronous frame I/O over a local `AF_UNIX` socket (macOS, Linux, **and** Windows —
  see `crates/pragma-platform`) for PTY, RPC, and subscriptions.
- Bridges that present something remote as a local socket: SSH streamlocal for remote
  hosts (`ssh.rs`), and a `wsl.exe` stdio relay for WSL distributions (`wsl.rs`). Both
  share the accept/pump machinery in `bridge.rs`.
  `PragmaClient::rpc(method, payload)` is the single entry for the host
  business-logic methods (`filesystem`, `git`); `server_protocol_version()`
  reads the `Hello` frame to verify a remote server before routing to it.
  Requests/RPCs check a connection out of a small idle pool
  (`REQUEST_POOL_MAX_IDLE`) so concurrent calls run in parallel on their own
  connections — never funnel them back through one shared stream, or file
  reads and diffs will queue behind slow git polls again. RPC response reads
  have no deadline while host work is active because operations such as a
  user-defined `git push` hook may run long; the normal timeout is restored before the
  connection returns to the pool. Brokered control requests use the same unbounded wait:
  retrying an `agentSessionLaunch` after a 5s socket timeout can duplicate a launch that
  already succeeded server-side.
- Timeout changes go through `pragma_platform::ipc::{set_read_timeout,set_write_timeout}`.
  macOS rejects options on a disconnected socket with `EINVAL`, even with replies
  buffered. Do not turn timeout restoration after a successful RPC into a retry
  of an acknowledged mutation; do not swallow actual read/write failures.
- Local managed-server bootstrap for development and packaged native clients.
  A running server is kept when `hello_is_current`: the protocol matches **and**, for
  a bundled release, the hello `buildId` equals the hash of the `pragma-server` beside
  this binary (hashed once per process). A desktop update can ship a new server without
  a protocol change, and without the build check the relaunched app would keep talking
  to the old one. Debug builds (`cargo run`) and socket endpoints stay on the protocol
  check alone; a server too old to send a `buildId` counts as stale. If the bundled
  binary on disk has since _become_ the server's build (an in-place update), the server
  is kept: replacing it would only start the same binary again, in a loop.
- **When a client may replace (kill) a server** — `supervisor.rs` is the only place,
  because a kill ends every terminal and agent the user has open:
  - **Stale:** a hello was actually decoded and names another protocol/build.
  - **Last resort:** the pid in this channel's lock has been silent (hello timeouts,
    refused connects) on every attempt for `UNRESPONSIVE_GRACE` (30s, ≥3 attempts;
    monotonic clock, so machine sleep does not count).
  - **Never** for a hang-up, before or after the hello: the accept loop is alive and
    the server repairs a broken listener in place (`pragma-server`'s `listener.rs`).
    `recover_from_hang_up` resends for `HANG_UP_WINDOW` (8s), then returns the hang-up.
  - Short of those, failures retry with backoff (`UNRESPONSIVE_WAIT`, 10s per call) and
    then fail with a typed `ServerUnavailable`, carried inside `ClientError::Io` so
    exhaustive matches still compile; read it with `ClientError::server_unavailable`.
  - Only the pid recorded in **this** channel's lock, re-checked as a running
    `pragma-server`. Never by name (`kill_matching` was removed): that killed the other
    channel's server and other users'. Windows locks are mandatory, so there the lock
    file is unreadable and the pid is found by the launch's environment
    (`process::find_by_environment` on `PRAGMA_SERVER_CHANNEL` + `PRAGMA_APP_DATA_DIR`).
  - At most one automatic replacement per channel per process per `REPLACE_INTERVAL`
    (10 min). `restart()` (the user's Restart Server) is exempt.
  - Every replacement and spawn appends a timestamped reason to `server.log`.
  - A missing server is spawned only when the lock holder is not alive and no spawn
    from this process is still starting; a live lock holder that is not accepting is
    waited for, not respawned (that is what produced "already running" errors).
- Remote SSH bridge using `russh` and `channel_open_direct_streamlocal`, with
  agent (default), key-file, and password auth (`RemoteAuth`). `ssh_exec` runs
  one-shot remote commands (path/git/version probing) over a fresh session,
  separate from the long-lived bridge.
- Keeping SSH async code quarantined in this crate; callers above the seam keep
  using synchronous `UnixStream` frame code.
- Client-local router DB mapping projects to hosts plus device-local preferences.
  The desktop app's `Hosts` registry owns this DB and resolves each project to
  its host client. SSH routes persist only non-secret connection preferences so
  the app can reconnect agent-authenticated remotes on startup.

## Cargo features

- Default features are `ssh` and `router`, matching the desktop app's full native
  client needs.
- `ssh` gates the `russh`/`tokio` SSH streamlocal bridge and remote exec helpers.
- `router` gates the `rusqlite` client-local router database.
- `cargo build -p pragma-client --no-default-features` must keep compiling for
  lightweight consumers such as `pragma-gateway`, which only need Unix-socket frame I/O.

## Rules

- No TCP listener, TLS, pairing, tokens, or custom auth layer.
- Remote access forwards the remote `daemon.sock`; `pragma-server` does not know
  SSH exists.
- Do not parse or reframe PTY output in the bridge. It copies raw socket bytes.
- Keep terminal output on `write_output_frame` / binary frame fast path.
- Interactive attach accepts an absolute output-byte cursor. Preserve it across transport
  reconnects so the server sends only missing output; `Replay.reset` is the explicit stale-cursor
  path. Passive observers and first attach pass no cursor.
- Keep terminal input on `write_input_frame` / binary fire-and-forget fast path. Do not
  reintroduce per-keystroke JSON requests or response draining.
- Input delivery uses one message- and byte-bounded writer queue (`INPUT_QUEUE_CAPACITY` /
  `INPUT_QUEUE_MAX_BYTES`) and splits writes at `INPUT_FRAME_DATA_MAX`. A full/disconnected
  queue is an explicit error, never silent loss or unbounded memory growth.
- Writer scheduling preserves per-session byte order while rotating across ready sessions;
  one paste-heavy tab must not starve keystrokes from another tab.
- Frame selection is transactional: failed socket writes retain the exact frame and its queue
  accounting, reconnect, and retry with capped exponential backoff. Consume/decrement only
  after `write_input_frame` succeeds; later bytes for that session never overtake a failure.

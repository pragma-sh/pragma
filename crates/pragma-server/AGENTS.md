# crates/pragma-server - Persistent Host Server

`pragma-server` owns host-side runtime state and listens on an owner-only Unix socket
only. It replaces the old `pragma-daemon` name while preserving the existing PTY,
scrollback, raw output, and agent-status strengths.

## Responsibilities

- Spawning and managing PTY sessions.
- Discovering TCP listeners owned by live PTY shell process trees.
- Coalescing and broadcasting PTY output.
- Tracking runtime agent status in memory.
- Serving `pragma-core` RPC and snapshot-then-delta event subscriptions over the
  existing length-prefixed frame codec.
- Spawning host-side sidecars (`pragma-ai`, `pragma-github`, `pragma-automations`,
  `pragma-plugins`). Automation discovery still scans on its existing cadence, but
  persists and broadcasts runtime state only when the full state changes.
- Supervising persisted remote-access tunnels so mobile connectivity survives desktop
  client exits and restarts.

## GitHub and AI on the host

The GitHub token lives in this server's directory, beside the socket — not in
the desktop's app data — because that is what lets a phone open a pull request
with no desktop window running. Owner-only permissions come from
`pragma_platform::perms`, so Windows gets a real ACL.

**The `github` RPC domain has no action that returns the token, and must not
grow one:** the gateway proxies that domain to paired phones. The desktop, which
still needs it for its own Octokit calls, reads the host's file directly — a
local read that is not reachable over the wire.

`branches` answers what a pull request from a worktree could merge into: the
remote's branch names, the repository default, and the worktree's own head. A
client picking a merge target needs all three, and none of them are worth a
second GitHub implementation per client.

AI commits are **jobs**, in `ai.rs`. They outlive the request that started them,
record their stage after every step, and are idempotent per caller request id.
A job still marked running when the server starts is reported as `interrupted`,
because that is what it was — and it keeps its commit count, since those commits
are real. Cancelling stops the next step and never un-commits anything. Both the
desktop and the phone call this same RPC, which is also what makes the
per-project git lock mean something: two locks would exclude nothing.

## Host-owned tabs, viewports, and script runs

Three things the server owns outright, because a phone must work with the
desktop window closed:

- **Managed tabs** (`managed-tabs.json` beside the socket). The desktop's SQLite
  rows stay authoritative for tabs _it_ made; for tabs the host made, the host
  wins, so a publish that knows nothing about a just-opened terminal cannot
  erase it. A closed tab leaves a **tombstone**, so a snapshot composed before
  the close cannot resurrect it. Opens are idempotent per client `requestId`.
- **Viewport leases** (`session.rs`). A session's grid is shared; a client that
  needs a different size takes a lease, and everyone else's resize is recorded
  as the size to restore rather than applied. Expiry is swept **on a timer**,
  never lazily: the client that would trigger a lazy check is the one that
  vanished, and a suspended phone would otherwise leave a desktop terminal stuck
  at phone size. A stale release is ignored, never allowed to resize out from
  under a newer holder.
- **Script runs**. One run per script per worktree, with the config read from
  the _project root_ — a child worktree's checkout may predate the script. The
  contract itself lives in `pragma_core::scripts`, shared with the desktop.

## Remote access tunnel

`tunnel.rs` owns ngrok/cloudflared process lifetime. Desktop controls it through
`ProtocolRpcMethod::Tunnel`; enable/disable writes `tunnel.enabled` in
`~/.pragma/config.json` while preserving command overrides and unrelated config. On server
startup, enabled tunnels restart against gateway discovery beside `daemon.sock`. Tunnel
process therefore follows persistent server lifetime, not Tauri client lifetime.
The gateway also asks this registry to expose a short-lived design proxy for a verified
terminal-owned port. Those forwards reuse the exact configured command and URL matcher;
starting the same forward again replaces its prior tunnel process.

## Plugin catalog host

`plugins_host.rs` supervises the `pragma-plugins` sidecar (`@pragma-sh/plugins-host`):
`plugins_host/sidecar.rs` owns the child, `load.rs` the load state machine, `snapshot.rs`
the persisted catalog. Public RPC domain `ProtocolRpcMethod::Plugins` actions: `catalog`,
`registerRoots` (project roots, sharing the same desktop RPC that registers automation
roots), `readAsset` (base64 + mime, validated lowercase-hex sha256), `usageLimits`
(correlated, optionally filtered by plugin id), and `reload` (the gateway calls it right
after writing its discovery file; the desktop after a config change or plugin install).
Registered roots are persisted to `plugin-roots.json` beside the socket, so a server
restarted while the desktop is closed still resolves project-contributed agents.

**The catalog is stale-while-revalidate, and a slow plugin never fails a launch.** Each
caller computes the load input it wants — live child generation, roots, gateway
`(url, token)` from the discovery file — and `LoadTracker` decides: settled (serve),
in flight (share it — never send a second load for the same input), or start one. Callers
then wait only as much as they need: `catalog` and the internal `watcher` action return the
cached catalog at once whenever one exists; `registerRoots`/`ensure_root`/`reload` wait up
to 30s for the load of the new input but **fall back to the cached catalog on timeout**
instead of erroring; correlated requests (`accounts`, `usageLimits`, `agentResume`) need
only a load _sent_ to the live child, because the sidecar holds them until plugins import.
Only a caller with nothing cached ever gets `timed out waiting for plugin catalog`. Gotchas
that produced the old timeout storm, all now covered by tests in `plugins_host/tests.rs`:

- A load that outlives a caller's wait is **not** abandoned: its late `catalog` (matched by
  the `loadId` echoed from `load`) settles the state. Resetting to "not loaded" on timeout
  made every later caller send another full `load` and queue another 30s wait behind a lock.
- Failures (send error, child exit, `loadFailed`, a load silent for `LOAD_STALL` → child
  killed) retry with backoff (`sidecar::supervise::Backoff`), not once per caller. A child
  that dies fails its pending requests and in-flight load immediately; a child that keeps
  dying young is respawned with backoff.
- A publish with `failures > 0` (some agent fell back or was skipped) is served and
  re-loaded in the background a bounded number of times.
- A load without gateway credentials still counts once the discovery file vanishes (a
  gateway restart); credentials appearing or **changing** trigger a reload.
- Every publish is persisted owner-only to `plugin-catalog.json` beside the socket
  (watcher configs may hold secrets). A restarted server serves it immediately — dropping
  project agents whose root is no longer registered — and passes its path in `load` so the
  sidecar uses it as the last-good fallback for providers that fail on a cold start.
- Locks recover from poisoning (`sidecar::supervise::lock`); repeated sidecar log lines are
  de-duplicated through `LogGate`.

`accounts.rs` serves the `accounts` RPC domain (host-owned account providers). The
durable record and binding rules are `pragma_core::accounts`; plugin callbacks (login
command, env, `identify`, usage) go to the sidecar as correlated `accounts` requests. A
sign-in runs the plugin's login command in a **hidden PTY session**
(`account-login-<id>`, no worktree) with the new login's env, typed as `<cmd>; exit` so the
session ends with the command; `loginStatus` returns the ANSI-stripped tail plus every
printed http(s) URL (OSC 8 targets included). `launch_env` is the one resolver every launch
path uses: `launch_agent_session` (CLI, fanouts, headless mobile) passes it to
`spawn_with_env`, and the desktop asks for it through `launchEnv` before its own spawn. It
never fails a launch — any error falls back to the harness's default login. Usage is
loaded once per **account** (not per harness), because Anthropic's usage endpoint 429s.

Each server process also generates a boot id passed with the server state directory to
`pragma-plugins`. The sidecar persists plugin lifecycle markers there: `onInstall` once per
plugin id and `onPragmaLoad` once per server boot, including across catalog reloads or a
sidecar respawn. Server startup proactively loads plugins after briefly waiting for gateway
discovery, so `onPragmaLoad` does not depend on a later catalog request. That startup
load is only _sent_; nothing waits on it.

Watcher metadata stays server-internal because plugin config may contain secrets. Internal
action `watcher` accepts an agent id and returns matching plugin id, bundle path, config,
and local watcher agent. Headless launch ensures its mirrored project root is registered
before catalog/watcher lookup, then starts `pragma-watch` from that metadata. Registration
is idempotent and parallel launches for one project share one load instead of flooding
sidecar and gateway with duplicate model-provider work.
Catalog ids select the watcher; its plugin-local `watcherAgent` is the runtime stream id
passed as `--agentId`, matching status reports and mobile interjections.

## Workspace mirror store

Computer-use dispatch checks OS permissions before native target resolution when a
desktop is connected. Missing macOS grants raise a pending caller approval even for
an already allowed caller; the desktop collects OS grants before showing Pragma's
approval buttons. Denied callers never trigger setup; diagnostics remain available.

Verify this against the running host's Hello `buildId`, not just a rebuilt desktop:
dev relaunches preserve a compatible older daemon. Compare the id with the SHA-256
of the new server binary. Restarting the host closes terminal sessions; get user
approval if any are live, and target only the affected worktree's dev channel.

Desktop controller connections are tracked by socket identity in `registry.rs`.
The newest connection handles brokered controls; older connected desktops remain
standbys. Disconnecting a standby must not clear the active controller or fail its
pending requests. Disconnecting the active one fails its pending requests and
resumes the newest surviving connection. `RegisterController` is acknowledged before
reading replies, so the desktop can republish its workspace after reconnecting.
Computer use's `desktopConnected` is based on this registry, never on process names.

`registry.rs` caches the latest `WorkspaceSnapshot` (projects/worktrees/tabs) the
desktop app publishes via `RequestKind::PublishWorkspace`. The desktop routes each
project's snapshot to its owning host. `publish_workspace` preserves daemon-owned
agent tab metadata, **persists it to `workspace.json` beside the socket** (so
headless launches survive server restarts while the app stays closed), and fans a
`Delta` carrying the full replacement snapshot to `workspace` subscribers (v1
keeps deltas trivial — every delta is a full replacement; row-level deltas are a
later optimization). `subscribe_workspace` returns the cached snapshot (or an
empty payload before the first publish) plus the delta receiver. A remote client
(e.g. a paired phone) subscribes to render the session launcher without
registering as the controller. The gateway exposes this as
`GET /v1/subscriptions/workspace`.

The mirror also enables controller-free (headless) agent launch. `agentSessionLaunch`
still brokers to desktop when connected — unless the payload sets `headless: true`,
which forces the server-side path even with a controller attached (used by
`pragma-cli agent verify` so scenario sessions never open desktop tabs). Otherwise the
server resolves agent launch metadata from the plugin catalog, spawns the PTY, and
schedules startup/prefill input. `agent_options.rs` applies the payload's `modeId` /
`permissionModeId` from the catalog's `launch.modeArgs` / `permissionModeArgs` (an omitted
id means the agent's first, default entry; an unknown one is an error) and prefixes the
prompt with the `slashCommand`'s catalog `invocation` — the same rules `agentLaunchArgs` /
`applySlashCommand` in `@pragma-sh/plugin` apply on the desktop. The mirrored tab is tagged with the catalog `agentId`
and display name so paired phones render an agent tab (icon) immediately. Bracketed (TUI)
prefills do not trust `prefillDelayMs`
alone: after the configured delay the launcher also waits (bounded, +15s) for the
session output to show an alternate-screen enter sequence before typing, because a
prompt typed before the TUI takes the screen is silently swallowed — concurrent cold
starts (parallel `agent verify` sessions) routinely push TUI startup past the fixed
delay. Plain-mode prefills keep the fixed-delay behavior.
A `newWorktree` spec is honored headlessly too: the server creates the git checkout at
`<project>/.pragma/worktrees/<uuid>` through the same `pragma-core` git operations the
desktop uses, then merges the new worktree + terminal tab into the mirrored snapshot
(persisted + broadcast) so the phone renders them immediately. The desktop remains the
source of truth: on its next publish it **adopts** headless-created worktrees from disk
(see `adopt_headless_worktrees` in `apps/pragma/src-tauri/src/workspace_mirror.rs`);
headless tab rows stay ephemeral until then.

`ProtocolRpcMethod::Tabs` owns terminal agent metadata and the durable
agent-session lifecycle. `setAgent` records the agent id and default title in the host
snapshot; `listAgents` lets the desktop overlay that durable metadata over legacy local
tab rows after restart; `prepareAgentLaunch`, `restoreAgentSession`, and the CLI-internal
`startRun`/`finishRun` drive crash/update resume (see below). Do not add tab persistence
back to the Tauri SQLite shell.

## Durable agent invocations (`invocations.rs`, `agent_resume.rs`)

The `tabs` RPC's read-only `sessionRestoreStatus` returns a boot-scoped progress snapshot
from `RestoreCoordinator`: attempts, running/completed state, errors, and whether the
startup pass finished. Outcomes survive subscription races and desktop relaunches for the
host boot, but are not persisted as recovery identity. Both proactive and on-demand
restores update it; reading it never starts a restore.

A resume-capable agent launch is **prepared by the owning host before its command is
written**: `prepareAgentLaunch` records the invocation in SQLite beside the socket
(`agent-invocations.db`, WAL, owner-only) and returns the argv wrapped in
`pragma-cli agent run --run-id …` plus `commandLine`, that argv quoted for the shell the
tab actually runs. A crash or native-update quit resumes the harness conversation the
agent last reported; the headless launch path uses the same primitive. A pre-versioning
database is migrated in one transaction, preserving every record's conversation context.

- **One invocation, many executions, ordered by insertion.** The record keeps a stable
  `invocation_id` and a rotating `run_id`. `latest_for_tab` orders by a monotonic `seq`
  column, never `updated_at` (second precision would let a random run id decide which
  launch is current). Every resume rotates to a fresh execution id, so a stale wrapper's
  report names an id no row carries and is rejected; the record stays `interrupted` until
  the resumed wrapper's `startRun` acknowledges the child, so a restore whose command
  never ran is eligible again after the next start.
- **Only an interrupted, still-open session is restored.** It must have been `active`
  when its server stopped, carry a harness session id, and its tab must still be mirrored
  and not tombstoned; `prepared`, `ended`, `superseded`, and closed tabs never restore.
- **The plugin callback owns the argv.** The sidecar's `launch.resume` result is used
  verbatim — no model args, startup input, or prompt is appended — and only the wrapped
  resume command is typed. A missing callback or resume error marks the record `failed`
  (keeping its harness id and selection for an explicit retry); nothing launches a fresh
  or latest conversation in its place.
- **References, never secrets.** The record stores the launch selection (with the
  effective default mode and permission mode filled in) and the effective account
  references (provider + account key). Resolution is strict: a failure at prepare,
  restore, or start is an error, never a fallback to another login; empty references are
  the explicit default provenance and never re-resolve the current binding.
- **Session identity is per execution.** A report naming a different run begins with no
  known conversation. `clearHarnessSessionId: true` (CLI `session-id --clear`; Pi's new
  session, OpenCode's deleted conversation) wins over an id in the same report, clears
  only the current execution (or, without a run id, the tab's newest record), is relayed
  once in the live event, and is never stored as state — later status reports cannot
  resurrect the cleared id. A status-less report keeps a pending attention payload and
  does not reapply fanout statuses or notifications.
- **`startRun` authorizes the execution and hands over the account env.** Before the
  child exists the wrapper asks the host to authorize: the run id must be current, the
  tab not tombstoned, and the tab's session still live (the mirror lags desktop tab
  creation, so the live session is the open evidence; a delayed spawn after close must
  not launch). The reply is `{ ok, env, serverBootId }`; the env is resolved now from the
  saved references and the wrapper applies it to the child, so execution matches the
  prepared account even if the shell's spawn-time env timed out or a binding moved.
- **Lifecycle reports are bound to the authorizing boot.** `finishRun` carries the
  boot id from the start reply; a mismatched (previous-boot) report is rejected as stale
  before the record is touched. That closes the rapid-restart race where a SIGKILLed
  host's signal-death wrapper keeps retrying `finishRun` under the still-current run id
  and would otherwise end the record the new boot is about to resume. A legacy report
  without a token keeps the old semantics.
- **`ended` only from the supervised child's real exit.** A cleared status or a watcher
  exiting never closes a record. `kill`, `close_tab`, `kill_for_cwd`, and a session
  exiting on its own end every live record for the tab before teardown. An ordinary
  (code) exit is journaled to `agent-completions/<run-id>` (temp+rename, synced)
  **before** the finish retries, so a host that dies mid-retry still sees it; a signal
  death is never journaled (SIGHUP is a killed host's hangup, and journaling it would
  suppress recovery). Startup replays the journal before marking active records
  interrupted, and a restore replays it again under the gate immediately before
  rotating; a completion for the current execution aborts the restore.
- **Restores are serialized per tab and reattach-first.** A live session always wins; a
  per-tab coordinator makes a second caller wait for the winner's outcome (never a
  `{restored:false}` that would make the desktop spawn a fresh shell), and a per-tab gate
  makes revalidate → rotate → spawn → write atomic against a close, kill, session exit,
  or new launch. Under the gate the record is revalidated and a live session re-checked
  before rotating, so a delayed follower cannot rotate a live wrapper. `restoreAgentSession`
  returns `{restored:false}` when nothing is eligible and an RPC error when an eligible
  record could not resume.
- **An unopenable store keeps the host up but never lies.** Preparation and restoration
  fail with the storage cause (`invocation store unavailable: …`); there is no in-memory
  stand-in that pretends the run is tracked.

## Automations are project-scoped (`automations.rs`)

`discover` scans `$HOME/.pragma/automations` (global, implicitly trusted) and each
registered project's own `.pragma/automations` — **never a worktree's**. Those files
are tracked in git, so every worktree checkout holds a copy of them; scanning
worktrees gave each copy its own id (the id is a hash of the path) and so re-asked
for approval of source the user had already approved, once per worktree created. It
also multiplied the 5s scan and the loaded-automation set by the worktree count.
`AutomationInfo.worktreeId` / `worktreeLabel` are therefore always `null`.

## Fanout orchestration (`fanouts.rs`, `fanout_host.rs`)

A fanout runs one prompt in N isolated attempt worktrees under a single parent,
then merges one of them back. The record is **host-owned and persisted**, so it
behaves identically whether the desktop is open, closed, or restarting — the
desktop subscribes and controls, it never owns the process.

The module is split so the rules can be tested without git or PTYs:

- `fanouts.rs` holds `FanoutStore` (durable record, state machine,
  subscriptions, ordering, and the destructive pick transaction), generic over
  the `FanoutHost` seam. `fanouts/tests.rs` exercises every rule against an
  in-memory fake host.
- `fanout_host.rs` implements `FanoutHost` for `Registry`: git through
  `pragma-core`, sessions through the shared launch primitive, the plugin
  catalog, and the `pragma-ai` commit-message sidecar.

Invariants worth keeping:

- **One parent, at most one active fanout.** A completed, cancelled, or failed
  fanout releases its parent; anything else — including one parked mid-finalize
  — still owns it.
- **Every attempt branches from one captured commit.** `baseCommit` is read at
  creation and used by `CreateWorktreeAt` for every attempt and by every
  comparison diff, so the columns stay comparable after the parent moves on.
  A dirty parent is refused: git worktrees inherit commits, not uncommitted
  bytes.
- **Preflight before side effects.** Selectors, models, and reasoning ids all
  resolve against the _target project's_ catalog before a single worktree
  exists. A partly-provisioned fanout keeps its healthy attempts, goes
  `partial`, and exposes per-member `retry`.
- **The state file is owner-only and atomic.** `fanouts.json` beside the socket:
  temp file via `pragma_platform::perms::create_private_file`, flush, rename,
  restrict. Prompts can carry sensitive context and are never logged.
- **Pre-launch `!!` commands run per attempt, on the host.** `provision_member`
  runs the prompt's `` !!`command` `` chips (split by `pragma_core::prelaunch`)
  in each attempt's own worktree before `launch_agent`; the agent reads each
  chip as a plain code span, followed by the commands' output. The record keeps the prompt verbatim, so a `retry`
  runs them again. A create's `commandRunId` names those `exec` runs: the
  desktop's **Skip** cancels the one in flight, and `CommandRun` makes that
  sticky so attempts still waiting skip theirs instead of starting over.
- **A restart never replays a prompt.** Live members become `interrupted`; the
  attempt worktree may already hold work, so only an explicit `retry` relaunches
  it (into the same worktree, with the old tab id moved into history).
- **Pick is ordered so nothing is destroyed before the work is safe:** commit
  the winner (AI message, never a fabricated fallback) → merge → promote
  scratchpads → stop sessions → delete every attempt, winner included. Each
  completed step is persisted as a `FanoutFinalizeStage`, so a retry resumes at
  the first incomplete one instead of repeating a destructive step. A merge
  conflict parks at `needsResolution` with everything intact; a partial cleanup
  reports `cleanupFailed` and the exact survivors, never `completed`.

**Follow-up delivery has no harness-level acknowledgement yet.** `deliver_message`
reports `delivered` when the input reached the live watcher for that exact
`(worktreeId, tabId, agent)` triple — not that the TUI typed and submitted it.
Message ids make a retry idempotent on this side. A real ACK needs the watcher
protocol to report back.

## Socket And Access Control

- The socket filename comes from `@pragma-sh/constants` (`daemon.socketFile`, still
  `daemon.sock`) so SSH `direct-streamlocal` forwards
  the same path.
- The socket is restricted to its owner by `pragma_platform::ipc::bind` — `0600` on
  Unix, an owner-only ACL on Windows. Filesystem permissions are the access control
  boundary on every platform; there is no in-band auth.
- Do not add TCP, TLS, pairing, tokens, or a custom auth layer.
- The HTTP gateway is deliberately separate (`crates/pragma-gateway`): SDKs talk HTTP
  to the gateway, and the gateway talks to this server over the existing Unix socket.
  Server invariants stay unchanged.
- SSH is client-side only. The server must not know SSH exists.
- `--relay` is the one exception to "the server only listens": it makes the process a
  stdio pipe to an already-running server's socket instead of starting one. A Windows
  client runs it _inside_ a WSL distribution through `wsl.exe` to reach the Linux server
  there, because WSL2 and Windows cannot share a socket or a pipe. It interprets nothing
  — framing stays in `pragma-protocol` — and the socket keeps its owner-only permissions
  and remains the only entry point, so agent plugins inside the distribution connect to
  it exactly as they do on a native Linux host. Covered by `tests/relay.rs`.

- **The listening socket is supervised, not just opened** (`listener.rs`). On macOS a
  listener can lose its receive side mid-run (#221, #225). XNU then fails `accept` on
  an empty queue with `ECONNABORTED`, and `sonewconn` copies the listener's state into
  every connection it accepts: the server writes its hello, reads EOF at once, and hangs
  up, so new terminals fail with `Broken pipe` while attached ones keep working. The
  in-process cause was never found (no unsafe or raw-fd code touches it, it is
  `CLOEXEC`, only the server holds it, and a 15-minute churn stress run never broke
  it), so the server recovers instead of preventing it. A `listener-watchdog` thread
  runs `probe_listener` (connect, hello, a no-op `ControlResult`, response) every 5 s
  and at once on the first `ECONNABORTED`; only the broken signature — lost after the
  hello, closed before it while accepts abort, or `daemon.sock` deleted — asks the
  accept thread to bind a fresh socket beside the old one and rename it over
  `daemon.sock` (about 25 ms in the test). Timeouts and refusals are logged, never
  acted on, so a busy healthy listener is never replaced; verdicts carry a generation
  so one about an already-replaced socket is dropped. The watchdog wakes a blocked
  `accept` through a connection, using a hard link `.w` beside the socket when the
  path itself is gone (best effort: Windows may refuse the link). Aborts persisting
  5 s replace regardless. That keeps every live session; a server restart would end
  them. Rename, never unlink-then-bind: a missing path reads as "no server" to
  clients, and they start a second one. Other accept errors (`EMFILE`) are logged at
  most every 10 s with the open-descriptor count, backed off, never fatal.

## One Server Per Channel

Startup enforces this with two checks that cover each other's blind spot. Do not
weaken either, and in particular **do not add code that deletes the lock file** —
that is precisely what caused the bug this replaced.

1. **`flock` on `server.lock`** (`acquire_lock`). An advisory lock, not the mere
   existence of the file: the kernel releases it when the holder exits, so a crashed
   server never leaves a lock needing cleanup, and a second server starting
   concurrently is refused.
2. **A liveness probe of `daemon.sock`** (`take_socket_path`). An `flock` guards a
   file, not a path, so anything that unlinks the lock lets the next process create
   and lock a fresh one. A server that is genuinely serving still answers on its
   socket regardless — that is the evidence that survives. A socket file nobody
   answers on is debris from a killed server and is unlinked.

The previous existence-based lock (`create_new`) had to treat a leftover file as a
running server, which meant it needed stale-file cleanup, which deleted the lock of a
winner that had not yet bound its socket. Both processes then bound, and the loser
kept running forever with PTYs, watchers, and sidecars attached — burning its own
`RLIMIT_NOFILE` budget and re-running every automation. Three such servers were found
alive at once.

Deliberate replacement still works because the app kills the old server before
spawning a new one (the `supervisor` module in `pragma-client`), so nothing answers the
probe by then. The app replaces a server whose hello shows a different protocol, or —
for a bundled release — a different `buildId`, the hash of its own executable taken at
start-up (`record_build_id`; it must not be deferred, see `crates/pragma-protocol`). Replacement kills the server's complete descendant tree, not only its
pid: Bun plugin/automation hosts, per-agent watchers, PTYs, and tunnel processes must
not be reparented as orphans. As a second line of defense, long-lived Bun hosts treat
supervisor stdin EOF as a cleanup-and-exit signal. The client never unlinks `server.lock`;
the kernel releasing its advisory lock is what makes replacement safe.

## Session environment

A session inherits the server's environment with `PATH` prefixed by the directory
holding `pragma-cli`, and `PRAGMA_CLI` naming that helper. Agents and terminal users
resolve `pragma-cli` from it, so losing it silently breaks every plugin's status
reporting.

- The desktop hands us the helper's absolute path as **`PRAGMA_CLI_PATH`** when it
  spawns the server — it installed the file, so it is the only authority. Prefer
  that; `pragma_cli_path()` falls back to `PRAGMA_SERVER_CHANNEL` +
  `PRAGMA_APP_DATA_DIR` / home for hosts that spawn the server another way (relay,
  SSH).
- Derive home through `pragma_core::process_env::home_dir()`, never a literal
  `std::env::var("HOME")`: a GUI-launched Windows process has `USERPROFILE` and no
  `HOME`, so the literal lookup dropped `~/.local/bin` from every Windows session
  and `pragma-cli` was "not recognized".
- Name the helper with `sidecar::executable_name("pragma-cli")`; the suffix-less
  path does not exist on Windows.

## Wire Protocol

Terminal output is raw bytes end-to-end. Every frame is:

```text
[4-byte BE length][1-byte tag][body]
```

- Tag `0` = JSON control/RPC/event frame.
- Tag `1` = binary output frame:
  `[2-byte BE session-id length][session id][raw output bytes]`.
- Tag `2` = binary input frame:
  `[2-byte BE session-id length][session id][raw input bytes]`.

`FRAME_TAG_OUTPUT`, `FRAME_TAG_INPUT`, `write_output_frame`, and `write_input_frame`
are load-bearing. Never route PTY input/output through JSON, and never decode UTF-8 on
the hot path. Input remains fire-and-forget, but `Registry::write_bytes` failures must be
logged with session context instead of discarded; do not add per-keystroke responses.

## Supervisors and periodic jobs (`sidecar/supervise.rs`)

Every supervisor and timer loop (automations, watchers, account token sync, tunnel,
plugins host) shares three helpers; reuse them instead of hand-rolling retries:

- **`Backoff`** — exponential respawn/retry delay with a cap. A failure that will not fix
  itself (spawn `NotFound`/`PermissionDenied`: a missing sidecar binary or bundle) calls
  `tripped`, which opens the circuit and re-checks only at the cap. A child that exits
  within its healthy-uptime window counts as a failure, so a crash loop backs off too.
- **`LogGate`** — decides _whether_ a failure line is emitted: once when it starts or its
  message changes, at most once per repeat window while it persists (with a suppressed
  count), and once on recovery. Keep variable detail (elapsed times) out of the message.
  It returns the line (`should_log`) or `eprintln!`s it (`failure`/`recovered`), so it
  composes with whatever logger `main.rs` installs. A permanent failure logged every tick
  is how the server log reached tens of megabytes of one sentence.
- **`lock`** recovers a poisoned mutex, and **`spawn_thread`** returns thread-creation
  errors instead of panicking (`std::thread::spawn` panics, and release builds abort).
  Never answer "lock poisoned" forever from a subsystem whose state is still valid.

Rules for every child the server starts: drain each piped stream on its own thread (or
pipe to null/inherit), reap it (`wait` after `kill`; reap self-exited children), kill its
tree (`pragma_platform::process::kill_tree`) on replacement, and bound every blocking
wait. One-shot sidecars go through `sidecar::run_oneshot`, which runs on
`pragma_core::bounded_child` (deadline + tree kill, capped output, stdin on its own
thread — writing stdin first deadlocks against a child that fills stdout).

## Logging, crashes, and termination (`diagnostics.rs`, `panic_guard.rs`)

- **Log through `server_log!`, never `eprintln!`.** It prefixes a local RFC 3339
  timestamp and the thread name, in one write. Not yet rolled out to every module;
  sidecar output inherited into `server.log` stays untimestamped.
- **Name every thread** (`sidecar::supervise::spawn_thread` / `thread::Builder`); a
  refused thread is logged, never a `thread::spawn` panic. The accept loop closes the
  connection it cannot serve and backs off.
- Each boot logs a banner (pid, version, build id, channel, panic strategy,
  open-file limit) after it wins the lock; a losing duplicate start logs `stopped:`.
  The lock holder rotates `server.log` past 16 MiB to `server.log.1` by
  **copy-then-truncate** (`pragma_protocol::logfile`) — the client's append handle is
  the server's stdout/stderr, so a rename would strand it.
- The panic hook logs thread, location, message, and backtrace before
  `panic = "abort"` ends the process. `SIGTERM`/`SIGINT`/`SIGHUP` are logged with the
  live session count, then the server exits 128+n (`pragma_platform::signals`).
- `panic_guard` runs client connections, event forwarders, and periodic loops under
  `catch_unwind` with restart backoff. **That only contains panics in an unwinding
  build**: release is still `panic = "abort"` workspace-wide (Cargo cannot set it per
  package). Making the server unwind needs a dedicated profile (e.g.
  `release-server` inheriting `release` with `panic = "unwind"`) plus the matching
  `target/<profile>/pragma-server` paths in `stage-daemon-sidecar.sh`,
  `release.yml`, and `ci.yml`, and lock sites that recover poison (`supervise::lock`)
  instead of answering "lock poisoned" forever. A poisoned per-connection writer
  hangs that connection up (`lock_writer`): its framing may be mid-frame.

## Lifecycle

The server is persistent. Do not reintroduce empty-idle self-exit behavior.
Lifecycle is owned by a host service manager or client-side bootstrap.

## Stability invariants

The release profile builds with `panic = "abort"`, so a panic on **any** thread
kills every session at once (logged first; see _Logging, crashes, and termination_).
These invariants exist so long-running servers
neither balloon in memory nor wedge on a dead client — keep them when touching
session/connection code:

- **All per-session memory is byte-bounded.** Scrollback is capped by frame
  count _and_ total output bytes (`SCROLLBACK_MAX_BYTES`); a frame-count cap
  alone is not a bound because coalesced frames are up to 256 KiB each.
- **Filesystem deltas are advisory and bounded.** Each file subscriber has a small bounded
  queue; a full queue drops redundant invalidations rather than blocking the OS watcher or
  growing memory. Last-listener teardown drops the recursive watcher.
- **Every write to a client socket is timeout-bounded** (`CLIENT_WRITE_TIMEOUT`
  via `SO_SNDTIMEO`). A client that stops draining must never pin a thread (or
  the writer mutex it holds) forever, and must not let its unbounded subscriber
  channel grow while the session keeps producing output.
- **Terminal reconnects are cursor-based.** Each attach begins with a `Replay` event carrying
  the absolute output-byte cursor. A valid cursor replays only missing bytes; a cursor older than
  retained scrollback sets `reset`, making full bounded replay exceptional rather than a loop.
  Keep cursor snapshot and subscriber registration under the scrollback lock.
- **Input never queues through output coalescing.** PTY input writes directly to the PTY writer;
  do not enqueue a flush marker first. The coalescer already flushes isolated echo immediately and
  within 8ms during a burst, while a bounded output queue must never delay keyboard or wheel input.
- **Never keep writing after a failed write.** A timed-out write may have left
  a partial frame on the wire; the connection's framing is untrustworthy and it
  must be shut down (`write_or_hang_up` / `write_frame_or_hang_up`).
- **Exited sessions remove themselves through a weak registry callback** after
  recording their final `Exit` frame, including when no client is attached.
  Live event forwarding and scrollback replay also call
  `Registry::remove_exited` defensively; all paths are idempotent.

## Agent Status

The server keeps runtime-only agent status keyed by `(worktreeId, tabId, agent)`.
Shell sessions export both `PRAGMA_SERVER_SOCKET` and the legacy
`PRAGMA_DAEMON_SOCKET` so existing plugins keep working while clients migrate to
`pragma-cli`. Production exports `PRAGMA_CLI=$HOME/.local/bin/pragma-cli`; dev channels
use isolated `<PRAGMA_APP_DATA_DIR>/bin/pragma-cli` so concurrent worktrees never share
stale helper binaries. The matching directory is prepended to `PATH`.

Command-approval decisions are broadcast on the same agent stream and kept only in a
short bounded replay window, so a watcher that starts/subscribes just after the toast
click still sees the verdict without making approvals durable state.

Free-form `AgentInput` always uses watcher delivery because each agent owns its TUI-specific
submit keys and timing.

An agent report may carry `harnessSessionId` (the harness's own conversation id) and
`agentRunId` (`PRAGMA_AGENT_RUN_ID`, set by `pragma-cli agent run`); the server relays
both on the `Agent` event and writes them onto the durable invocation record before
anything is broadcast. A report with no status is a metadata update, never a fresh
status: it does not reapply fanout member statuses or notifications.

## Watcher supervision (`watchers.rs`)

This server owns one `pragma-watch` sidecar per live agent session, because it owns the
sessions. `WatcherSupervisor::reconcile` re-derives the desired set — every live session
whose mirrored tab records an `agentId`, plus plain terminal tabs with one unambiguous
runtime agent report — and starts what is missing, stops what is no longer wanted, and
replaces what is stale. Runtime matching uses plugin-local `watcherAgent` only when unique;
otherwise no watcher starts. It runs on a timer (`RECONCILE_INTERVAL`, 5s), directly after
a headless launch or workspace publish, and after a manually started agent's first report.

A timer rather than a spawn hook, because the three ways a watcher goes bad are all
invisible as events:

- **The desktop restarted or reloaded plugins.** Watchers used to be desktop children
  torn down on every plugin-contribution refresh, orphaning every running agent.
- **The gateway restarted.** It binds an **ephemeral** port, so every already-running
  watcher holds a dead `--gatewayUrl` and reconnects to nothing, forever. The
  supervisor stores each watcher's credentials and replaces any that no longer match
  the discovery file.
- **The watcher itself exited** (bad bundle, crash). Short-lived exits are logged once
  and retried with exponential backoff (5s → 5m) so a broken plugin cannot hot-loop. A
  missing bundle or `pragma-watch` binary opens the session's circuit (re-checked every
  5m, logged once on entry and once when it comes back).
- **The previous server died without stopping them.** Watcher pids are recorded in
  `watchers.pids`; a release server reaps any that still run `pragma-watch` at boot, so a
  restored session never has two watchers typing every reply twice.

Nothing else may spawn `pragma-watch`: two watchers on one session type every
interjection twice.

**A watcher started with a launch is handed that launch's selection** (`--selection`,
`WatcherContext.selection`), for a harness that takes its model through the TUI because
it has no launch flag (OpenCode 2). Only then: the tab's newest invocation must be
`prepared` or `active` and at most `LAUNCH_SELECTION_WINDOW_SECS` (3s) old
(`InvocationRecord::fresh_launch_selection`). A watcher that starts later — replaced
after a crash or a gateway restart, attached to a resume or a hand-typed agent — gets
none, so a plugin applying it can never type a picker into a running turn.
`prepare_invocation` therefore restarts the tab's watcher: the desktop publishes a tab
before it prepares the launch, and a watcher already running would never see the
selection. This handoff exists for one workaround; see _OpenCode v2 selection — a
sticking point_ in `packages/opencode-plugin/AGENTS.md` for why, and for the launch hook
that should replace it.

## Port Inventory

`ProtocolRpcMethod::Ports` returns TCP listeners attributable to requested worktrees. Each
session records its root shell PID; `ports.rs` walks current process ancestry and accepts only
that shell or descendants before joining listener PIDs to tab/worktree ids. This ancestry
filter is the security and UX boundary: never return unattributed host listeners, Pragma
internals, or daemonized processes reparented outside the tab's process tree.

The same ancestry walk decides which processes are **inspected** at all, through
`pragma_platform::listeners`. On macOS, reading the sockets of the server's own child
before it finishes `exec` can fail the server's blocked `read`/`accept` on the sockets
that child inherited — the cause of the `termination-signals` crash and of the dead
listener the watchdog replaces. `inspectable_pids` therefore drops a direct child still
running the server's image. Never go back to a scan of every process.

## Computer tasks

`computer/helper.rs` remembers reported OS permissions. A permission recheck after a missing macOS grant restarts the helper only when no native requests are pending, because AX trust denial is cached per process. Join the old stdout reader before registering replacement requests; stale replies and timeouts must not update or kill a replacement process. Granted helpers stay running. The helper's stderr is drained always: its last line is attached to the `helperUnavailable` failure every waiting caller receives, because a release helper aborts without leaving a WER report. `timeout_for` budgets an `open` for both the Start-menu catalog lookup and the window wait; budgeting only the wait killed a helper that was still working.

`computer/tasks.rs` persists owner-only task metadata and keeps all input values in memory; `tasks/runner.rs` runs the bounded observe/decide/validate/act/verify loop. Native actions go back through the same pipeline as direct CLI operations. A task generation is checked before actions and again after approvals, so cancelled/replaced decisions cannot execute. Model waits poll cancellation and respect the remaining wall-clock budget. Unfinished records reload as resumable `interrupted` failures; variables must be supplied again. `requestId` deduplicates starts per owner. `end`, tab close, and emergency stop cancel owned work.

Browser navigation without a full supplied HTTP(S) URL asks for `url`; missing text
asks for `text`. Input handoffs carry a summary/question and `requestedInputs`, and
resume clears that stale handoff text. A `request_text` decision is a non-native
handoff even at low confidence; uncertainty must not turn that question into failure.

`computer/decide.rs` keeps one NDJSON `pragma-ai computer-decide` child per active task. Keys go only over stdin and provider errors are redacted. Terminal sessions inherit the discovery file's optional local gateway token via `constants.computer.localGatewayTokenEnv`; it is separate from the pairing token and never returned by pairing APIs.

The desktop-only `focusSession` computer control resolves the same session lease as `frame` and calls the native focus helper. It preserves session ownership, leases, pause state, and action counts; agent/script callers are refused.

Desktop pause/takeover invalidates task generations and persists `paused` (resumable); CLI/SDK waits return instead of parking a worker. Only desktop unpause unlocks the caller, then CLI `resume` restarts its worker. Per-session Stop cancels tasks and releases leases but retains a paused session with reason `stopped` for the panel's Restart control; paused sessions never idle-expire. Check caller/session and generation again after cursor lead and approvals. Poll physical takeover between actions/model waits; all actions, including AX, participate. Native helper `inSession`/`setSessionPaused` interrupt only that session between events.

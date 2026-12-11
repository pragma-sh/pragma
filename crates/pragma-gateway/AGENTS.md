# crates/pragma-gateway - Local HTTP Gateway

`pragma-gateway` exposes a localhost-only HTTP/JSON API in front of the existing
`pragma-server` Unix-socket frame protocol.

## Responsibilities

- Bind only to `127.0.0.1`, normally on an ephemeral port — except that a gateway
  replacing a stale or crashed one first tries its predecessor's port (read from the old
  `gateway.json`, retried for ~1s while the killed process lets go), falling back to an
  ephemeral port only if something else holds it (`bind.rs`). The remote-access tunnel
  captures the port once at start, and the gateway is replaced under it after every
  update; a new port would strand the tunnel (the phone sees "couldn't reach the
  desktop") and, for anonymous tunnels, force a new URL and a re-pair. Same reasoning as
  the persisted token below. Never make the port a constant.
- Write `gateway.json` beside `daemon.sock` with `{ port, token, pid, protocolVersion,
instanceId }` using mode `0600`. `instanceId` is random per process and is also in
  the `/v1/health` body; whoever kills a stale gateway (a successor here, the desktop
  supervisor) first checks that the process answering on `port` reports that id, so a
  recycled pid is never signalled. Files from older gateways lack it and fall back to
  the process-name check.
- Begin serving HTTP immediately after writing `gateway.json`. Post-discovery work such
  as plugin catalog refresh must run in background; model providers may take seconds and
  must not leave an advertised gateway unable to accept requests.
- Persist the bearer token in an owner-only `gateway-token` file beside `daemon.sock`
  (`0600` on Unix, an owner-only ACL on Windows — always via `pragma_platform::perms`)
  when `--token` is absent: read it if present, otherwise generate and write it. This
  keeps the token stable across gateway restarts so paired remote devices are not
  disconnected on every respawn. The desktop `regenerate_gateway_token` command deletes
  this file (and kills the gateway) to force a fresh token. `--token` still overrides.
- Persist authenticated mobile installation metadata in `gateway-devices.json` beside
  `daemon.sock`. Mobile sends installation-scoped identity headers on every request;
  gateway updates first/last-seen timestamps only after bearer authentication.
- On startup, refuse if a live gateway with the **same** protocol version already serves
  the discovery file; a live gateway with a **different** protocol version (leftover from
  a previous app build) is killed and replaced — otherwise a protocol bump deadlocks
  every future gateway start (the app rejects the mismatched `gateway.json`, spawns a new
  gateway, and the new gateway refuses because the old one still answers `/v1/health`).
- **Exit when orphaned** (`watchdog.rs`). Every 10s the gateway checks that
  `gateway.json` still names its pid and that the server still speaks its protocol; two
  consecutive "superseded" checks or ~1 minute of protocol mismatch exit the process.
  A server that is merely unreachable never does. The gateway never spawns, signals,
  or replaces a server (`PragmaClient::new_socket` has no bootstrap); only the desktop
  starts gateways, and it starts a matching one.
- **Server outages are a fast `503`, logged on state change.** `GatewayError::Transport`
  (socket unreachable / connection broke) answers `503` with code `serverUnavailable`
  so clients retry; a protocol mismatch is `503` too. `GatewayClient` logs "unavailable"
  once when an outage starts and "reachable again" once when it ends — never per request
  (`is_worth_logging`). A stale gateway once wrote ~200 MB this way. The desktop caps
  `gateway.log` (it opens the file); keep any new log output state-change-only.
- Require `Authorization: Bearer <token>` for every route except `GET /v1/health`.
- Translate HTTP requests to existing `pragma-client` calls over the Unix socket.
- Stream session, agent, and subscription events as NDJSON. Do not use SSE or WebSockets.
- NDJSON streams begin with a `{"type":"ready"}` heartbeat so fetch clients resolve the
  response and install readers before the first real daemon event arrives.

## Route Table

- `GET /v1/health` - no auth, gateway-local status.
- `GET /v1/version` - gateway/protocol version.
- `POST /v1/rpc/{method}` - pass-through RPC for known `ProtocolRpcMethod` names.
- `POST /v1/sessions` - spawn a PTY session.
- `GET /v1/sessions/{id}/events` - attach and stream session events.
- `POST /v1/sessions/{id}/input` - raw octet-stream PTY input.
- `POST /v1/sessions/{id}/resize` - resize a PTY.
- `DELETE /v1/sessions/{id}` - kill a PTY.
- `DELETE /v1/sessions?cwd=...` - kill PTYs rooted at a cwd.
- `POST /v1/agents/reports` - agent status report.
- `POST /v1/agents/{messages,decisions,answers,inputs,interrupts}` - publish an agent
  message / a command-approval verdict / a question reply / a free-form interjection / a
  transient interrupt; all fanned out to agent-event subscribers. Interrupts carry no
  replay buffer (best-effort to live watchers).
- `GET /v1/agents/events` - stream agent status events.
- `POST /v1/tabs/{tabId}/agents/seen` - mark done agents seen.
- `GET /v1/subscriptions/{event}` - stream protocol snapshots and deltas.
- `POST /v1/push/tokens` - register (or refresh) a phone's Expo push token.
- `DELETE /v1/push/tokens` - stop pushing to that installation (unpair).
- `GET /v1/push/tokens` - list phones registered for push.
- `POST /v1/push/test` - send a test notification to every registered phone.
- `POST /v1/push/presence` - desktop focus heartbeat; suppresses pushes while focused.
- `POST /v1/ports/forward` - revalidate one terminal-owned listener, start a loopback
  design-injection proxy, expose it with the configured tunnel command, and return its
  public browser URL.
- `GET /v1/theme?root=...` - the user's merged `.pragma/theme.json` color overrides.
- `GET /v1/scratchpads?root=...` - every managed scratchpad in that worktree, MDX
  source and attached agent included. `root` is required and must be absolute;
  listing and frontmatter parsing belong to `pragma_core::scratchpads`, so this
  route only validates and forwards.
- `POST /v1/control/boardDraftCreate` - create an agent-board draft for an existing
  worktree through the running desktop controller.

- `GET /web/{*path}` - no auth, the staged Pragma Go web bundle. See _Web app_ below.

## Web app

The gateway doubles as the static host for the browser build of `apps/pragma-go`,
so a user with the tunnel URL can open the client with nothing installed.

- **Off unless enabled and staged.** Global `.pragma/config.json` must set
  `gateway.webEnabled` to `true`; `--web-root` (or `PRAGMA_WEB_ROOT`) must point at a
  directory written by `scripts/stage-web-bundle.ts`. Without the setting, `/web`
  answers 404; without a bundle it answers 503. Every other route is unaffected. A
  malformed bundle logs and disables the app rather than refusing to start — phone
  clients must keep working on a host with no web bundle.
- **Manifest, not directory walk.** `web.rs` loads `manifest.json` into a map keyed by
  URL path. A request path is a **map key**, never a path join, so traversal is not
  expressible — the same property `routes/assets.rs` gets from content hashes. Do not
  "improve" this by resolving paths against the root.
- **Unauthenticated on purpose.** A browser cannot put a bearer token on a
  `<script src>`. The bundle is public client code; every `/v1` route stays behind the
  token. `is_public` in `http/mod.rs` is the whole allowlist — keep it that short.
- **SPA fallback.** An unmatched path that has no file extension gets `index.html`, so
  deep links like `/web/worktree/wt-1` survive a reload. A path that _looks_ like a
  file still 404s, so a mistyped asset URL fails loudly rather than returning HTML a
  browser cannot parse as JavaScript.
- **Compression and caching.** Text assets are stored gzip-only and served that way;
  the rare client that refuses gzip gets an in-memory decompress. Content-hashed files
  are `immutable`, `index.html` is `no-cache` — it names the hashed bundles, so
  caching it would pin an old app forever.
- **CSP allows `'unsafe-eval'`,** because the scratchpad viewer compiles MDX in the
  browser. That content is confined to a sandboxed, opaque-origin `<iframe>`; the
  isolation is the sandbox, not the CSP.

## Theme

`routes/theme.rs` serves the same layering the desktop applies: global
(`~/.pragma/theme.json`) then, when `root` names an absolute project path, that
project's file. Three rules keep it honest:

- **Only user overrides go over the wire, never shipped defaults.** The desktop's
  defaults are parsed from `apps/pragma/src/index.css` and are not another client's
  defaults — a mobile client layers what it gets on top of its own palette.
- **Reads go through the host `filesystem` RPC** (`Client::read_text_file`), not
  gateway-local `std::fs`. Containment stays in `pragma-core`, and a remote host's
  files are not on the gateway's disk. The global scope's home directory is also
  resolved on the host (`FsRequest::HomeDir` via `Client::home_dir`), never on the
  gateway: reached through an SSH streamlocal bridge, the gateway machine's home
  is a different user's, so a locally resolved path would drop the remote user's
  theme or read an unrelated coincidentally matching file.
- **Unknown shapes are dropped, not rejected.** Modes come from
  `CONSTANTS.theme.modes` and only string entries under `colors.<mode>` survive, so a
  hand-edited or newer theme file still themes what the client understands.

## Push notifications

The gateway is the process a phone talks to, so it is also the process that pushes
to it (`src/push/`). Two background threads start with the gateway and reconnect
forever: one mirrors the desktop's `workspace` snapshot (to turn ids into project /
worktree / tab names), one reads the agent status stream and delivers.

- **Reconnects back off.** Both threads use `backoff.rs`: exponential from 1s to 1min
  with ±25% jitter, reset only after a stream stayed up 30s, and a failure streak is
  logged once when it starts and once on reconnect (`TransitionLog`).
- **Expo batch rejections are split, not dropped.** Expo answers a whole batch `400`
  when one message is refused — e.g. `PUSH_TOO_MANY_EXPERIENCE_IDS` when a phone runs a
  dev build beside a store build (tokens from two Expo projects). `push/expo.rs` logs the
  `errors[]` body and resends that batch one message at a time. Only a
  `DeviceNotRegistered` ticket removes a token; each distinct delivery error is logged
  once (`log_once`).
- **Registration lives on the device record.** A push token is one more field on the
  `gateway-devices.json` entry keyed by `x-pragma-device-id`, so it inherits the
  owner-only file and the existing identity. `record()` must copy the push fields
  forward — headers do not carry them, and rewriting the record from headers alone
  would silently unsubscribe the phone on the next request.
- **The latch mirrors the desktop's.** The host replays its whole status snapshot on
  every reconnect, so a report is pushed only when its status differs from the last one
  pushed for that worktree+tab+agent (+`requestId` for a command approval). `running`
  and `cleared` release it.
- **Desktop focus suppresses.** While a heartbeat newer than `gateway.push.presenceTtlMs`
  says a desktop window is focused, nothing is pushed — the user is already reading the
  toast. The TTL is what stops a crashed desktop from muting a phone forever.
- **Wording is not written here.** `push/text.rs` renders the templates in
  `agentStatus.notificationText`; it is a deliberate twin of
  `apps/pragma/src/lib/agent-notification-text.ts`. Change the templates, not the code,
  and keep both renderers in step.
- **Expo answers per message.** A `DeviceNotRegistered` ticket drops that token from the
  registry; other errors are left alone (they are transient).

## Error responses

Non-streaming route failures must always answer with the JSON `ErrorBody`
(`{ code, message }`) at the error's HTTP status — `respond_json` in `http/mod.rs`
enforces this. Never let a handler error drop the `tiny_http` request: a dropped
request becomes an empty 500 the SDK cannot explain to the user. The brokered
"Pragma is not running" control reply maps to `409 conflict` so a phone can render
"Open Pragma on your computer".

## Rules

- No dependency on `pragma-core` or anything under `apps/pragma`.
- No business logic: validation here is limited to HTTP shape, auth, route matching,
  protocol method/event names, and protocol-version compatibility.
- Do not add TCP, auth, or gateway concerns directly to `pragma-server`.
- Keep the router hand-rolled and small; `tiny_http` is the only HTTP server layer.

## Forwarded ports

Port forwards are explicit, public browser sessions. `port_forward.rs` first asks the
host for current `ports` inventory and requires the exact worktree/tab/PID/port tuple;
proxied requests revalidate it before connecting to `127.0.0.1`, at most once per
`PORT_VERIFY_TTL` (5s) and single-flight. A check scans the whole process and socket
table, so re-checking every request of a page load queued them behind the server.
Only page navigations (`Accept` includes `text/html`) are fetched with
`accept-encoding: identity`, because the design runtime is injected into that HTML;
every other request carries the browser's own `accept-encoding` and its
`content-encoding` passes through untouched. Never copy the client's `accept-encoding`
and then add another — reqwest's `header` appends, the upstream picks gzip, and the page
arrives as compressed bytes. A compressed HTML response is passed through uninjected
rather than edited. The proxy never
receives or forwards the gateway bearer token. A random capability reaches only the
browser URL fragment, is stripped before application scripts run, and protects injected
catalog/apply calls without entering HTTP logs or proxied HTML. Agent launch is always
headless through the existing control path. HTML receives the draggable design brush before page scripts;
ordinary assets and redirects remain on the generated tunnel origin. WebSocket/HMR
upgrades are not proxied by the current `tiny_http` transport.

## Local computer-use scope

The owner-only discovery file also carries `localToken`, persisted separately in `constants.gateway.localTokenFile`. Only that token reaches `POST /v1/rpc/computer` or `GET /v1/subscriptions/computerActivity`. Both ordinary and local tokens serve ordinary routes; paired clients never receive the local token. Scope applies before dispatch, including the low-level RPC/subscription escape hatches. Computer payloads retain terminal-tab attribution but discard claimed user/plugin authority and supplied agent ids; the host resolves the agent. Never infer local trust from loopback: tunnels also arrive there.

# packages/plugins-host — @pragma-sh/plugins-host

Bun-compiled `pragma-plugins` host sidecar: resolves the agent catalog from plugin
contributions and serves icon assets to `pragma-server`. Mirrors the `pragma-automations`
sidecar pattern ( supervised child, NDJSON stdin/stdout, lazy respawn-on-send, cached
last publish so a crash never blanks the catalog).

## What it does

Spawns under `pragma-server` (`crates/pragma-server/src/plugins_host.rs`), reads NDJSON
commands on stdin, and emits NDJSON events on stdout:

- **Commands** (stdin): `load` (`loadId` + roots + gateway credentials + stateDir +
  serverBootId + `catalogSnapshotPath`), correlated `usageLimits` (`requestId` + optional
  `pluginId`; each account provider's default login, for `agent verify`), correlated
  `accounts` (`requestId` + `op`: `providers`, `launch`, `identify`, `usage`), and correlated
  `agentResume` (`requestId` + `agentId` + `projectRoot` + `request`:
  `{ harnessSessionId, selection, cwd }`). There is no separate `reload` command — host
  re-sends full `load` with fresh gateway credentials.
- **Events** (stdout): `ready`, `catalog` (the `AgentCatalog` + hash → asset map + watchers,
  echoing its `loadId`, with `failures` = agents/plugins that did not resolve), `loadFailed`
  (`loadId` + `error`: the load died before it could publish), correlated `usageLimits`,
  `accountsResult`, and `agentResumeResult` (`value` argv or `error`), `error`, `log`.

**A load always answers, and never blocks anything else.** The command loop lives in
`host.ts` (`PluginsHost`; `cli.ts` is only process wiring), and the server waits on loads,
so every one of these rules exists because breaking it once stalled terminal starts:

- Each plugin `import()` runs under `IMPORT_BUDGET_MS`, each async model provider under
  `MODELS_BUDGET_MS`, each agent's options under `OPTIONS_BUDGET_MS`. A plugin that throws
  or hangs (top-level await, a host CLI that never exits — the gateway's `exec` RPC has no
  timeout) is logged and left out; the catalog still publishes. An overrun provider falls
  back to a late result from an earlier load or its last-good entry, keeps running, and is
  **joined** (not re-invoked) by later loads, so one hung CLI costs one stuck process.
  Overrun work triggers a single follow-up publish under the same `loadId` when it settles.
- Loads run one at a time; a queued or running load superseded by a newer `load` does not
  publish. A burst of reloads costs one assembly, not one each.
- `accounts`, `agentResume`, and `usageLimits` run **beside** the load queue and wait only
  for the current load's plugin _imports_ (never providers); if the import itself failed,
  they answer with that error instead of hanging.
- If no load can publish (manifests unreadable), emit `loadFailed` — the server then retries
  with backoff instead of waiting out its timeout.
- `unhandledRejection` / `uncaughtException` are reported with their stack and the process
  keeps serving: a dead sidecar fails every catalog consumer.

**Resume resolves through the plugin, not the catalog.** An `agentResume` command names the
qualified catalog `agentId` and the project root; the sidecar picks the winning plugin for
that root (project override beats global, the same rule catalog assembly applies), builds
the plugin context (`pluginId`, `pluginDir`, `config`, `project`), and calls the agent's
`launch.resume` callback. The returned argv is validated before it can reach a shell: it
must be a non-empty string array whose executable is non-empty and whose tokens carry no
NUL/CR/LF. An unknown agent, an agent without `resume`, a rejecting callback, and a
malformed argv all answer the correlated request with `error`; the supervisor's own
timeout bounds a callback that never settles. A resume callback gets the plain plugin
context today — no account env — because a full resume argv must not embed credentials.

**Re-importing rebuilt bundles.** Each `load` re-imports every bundle through
`freshImportSpecifier(mainPath, mtime)` (`@pragma-sh/sidecar-kit`). Do not go back to a
`file:` URL with a `?mtime=` query: Bun ignores the query on `file:` URLs, so the sidecar kept
serving the first-imported bundle and a `reload` silently returned stale definitions.

**Launch options have a time budget.** An agent's modes, permission modes, and slash
commands may start the tool itself (an ACP probe), so `assembleCatalog` waits at most
`OPTIONS_BUDGET_MS` for them and otherwise uses, in order, a late result from an earlier
load (the work is not cancelled), the agent's last-good catalog options, or its static lists.
The ACP probes themselves are cached per project for `ACP_COMMANDS_TTL_MS` and limited to two
at a time in `@pragma-sh/plugin`, so only the first load after a sidecar start waits on them.

Supervisor stdin is the ownership boundary: EOF must terminate the Bun process so imported plugin timers cannot outlive `pragma-server`.

On `load` it resolves plugin manifests in TypeScript: global `~/.pragma/config.json` plus
each project root's `.pragma/config.json` (`manifest.ts`, mirroring the Rust
`plugins.rs` `resolve_local_dir` semantics — accepted duplication, flagged as debt until
resolution moves into `pragma-core`). **Relative specifiers resolve against the config
file's own directory (`<root>/.pragma`), never the scope root, for the global and project
files alike**: `../packages/x` in `<project>/.pragma/config.json` is
`<project>/packages/x`, and in `~/.pragma/config.json` it is `<home>/packages/x`. `./`,
`../` (and `.\` / `..\` where the platform treats backslash as a separator), absolute
paths, and `~/` follow the Rust resolver; npm specifiers are skipped here. It imports those
user-configured local-path plugins
via Bun `import()` (the `pragma-watch` precedent), resolves async model providers through a
`PragmaClient` pointed at the local gateway, hashes icon files (`sha256`, 256 KB cap), and
assembles the `AgentCatalog`. A flaky model provider (exec throwing, or returning no
models) must not drop the agent from the catalog: `assembleCatalog` takes the previous
successful `CatalogResult` and reuses the agent's last-good entry (icon asset included),
logging the failure; an agent is skipped only when it has never resolved successfully.
"Last-good" survives a server restart: on its first load the sidecar reads the server's
persisted catalog from `catalogSnapshotPath` (assets keyed by hash, without a `hash` field).

Plugin lifecycle hooks run asynchronously after catalog publication, so slow setup cannot block
agent discovery. `onInstall` is persisted once per plugin id in `plugin-lifecycle.json` under the
server state directory; `onPragmaLoad` is persisted against the Rust server's boot id. Each
successful callback is persisted before the next starts. Hooks must still be idempotent across
the unavoidable process-crash boundary between external effects and marker write.

## File map

```
packages/plugins-host/
├── src/
│   ├── cli.ts        # Sidecar entry: process wiring (stdin lines, uncaught-error reporting)
│   ├── host.ts       # PluginsHost: load queue, budgeted imports, correlated requests, snapshot read
│   ├── catalog.ts    # assembleCatalog, resolveModels, hashIcon, mimeForIcon, ICON_MAX_BYTES
│   ├── manifest.ts   # resolveManifests: global + project .pragma/config.json plugins
│   ├── accounts.ts     # Account ops: provider metadata, login env, identify, usage (env applied to sdk.exec)
│   ├── resume.ts       # agentResume: winning plugin lookup + launch.resume + argv validation
│   ├── usage-limits.ts # Default-login usage per account provider (the `usageLimits` command)
│   ├── lifecycle.ts # Executes onInstall/onPragmaLoad with durable dedupe markers
│   ├── index.ts      # Re-exports for tests/consumers
│   ├── catalog.test.ts
│   ├── host.test.ts
│   ├── resume.test.ts
│   └── manifest.test.ts
└── package.json      # bin: pragma-plugins -> src/cli.ts; build:sidecar compiles dist/pragma-plugins
```

## Agent integrations live in plugin packages

Official agent definitions live in each integration package's `src/pragma-plugin.ts`.
Pragma does not bundle or activate them. Onboarding installs only integrations selected by
the user, globally registers their package paths, then desktop and catalog sidecar discover
those configured bundles. When plugin ids collide, project overrides global; only the winner
contributes agents, watchers, and account providers. Do not statically import agent packages or
duplicate their metadata here.

## Catalog wire types

`AgentModelEntry` / `AgentReasoning` / `CatalogAgent` / `AgentCatalog` / `AgentIcon` are
promoted into `@pragma-sh/constants` (`schema.json`) so the wire type has one source of
truth, shared with `@pragma-sh/sdk`'s `AgentsClient.catalog()` and `AssetsClient`. Catalog
agents include resolved launch commands for each model/reasoning selection plus terminal
input timing, allowing `pragma-server` to launch agents without desktop webview.

## Assets

Icons are hashed (`sha256`, 256 KB cap) and reported as `{ hash, mime, path }`. The
gateway serves them at `GET /v1/assets/{hash}` (raw bytes, `ETag` = hash,
`Cache-Control: public, max-age=31536000, immutable`). The hash is validated as lowercase
hex sha256 and only ever used as a map key — never a path — so there is no traversal
surface. The SDK fetches assets through the authenticated transport (`AssetsClient`), not
bare `<img>` URLs, so the bearer token rides the header.

## Staging

`build:sidecar` (`bun build src/cli.ts --compile --outfile dist/pragma-plugins`) is run by
`apps/pragma/src-tauri/scripts/stage-daemon-sidecar.sh`, which copies it to
`binaries/pragma-plugins-$triple`. `tauri.conf.json` lists it under `externalBin`.

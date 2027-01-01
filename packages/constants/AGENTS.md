# packages/constants — Shared Source of Truth

`@pragma-sh/constants` is consumed by **both** the React frontend and the Rust backend.
It is the single authoritative location for any value that crosses the TS/Rust boundary.

## File map

```
packages/constants/
├── schema.json          # JSON Schema — the contract. EDIT THIS to change shape.
├── values.json          # The actual values. EDIT THIS to change values.
├── src/index.ts         # Typed TS export
├── src/lib.rs           # Rust export (typify-generated types + parsed values)
└── src/generated/       # Generated TS types (git-ignored; never edit directly)
```

## Workflow: adding or changing a shared value

1. Edit `schema.json` (the shape/contract).
2. Edit `values.json` (the value — must satisfy the schema).
3. Run `bun run generate` from the repo root (regenerates TS types; Rust regenerates on
   next `cargo build`).
4. Use it:
   - **TS:** `import { constants } from "@pragma-sh/constants"` → `constants.app.name`
   - **Rust:** `pragma_constants::CONSTANTS.app.name`

The Rust side parses `values.json` against the schema-generated types at startup and
**panics loudly** if they ever drift apart — that's intentional.

## Publishing

This package is published to npm as **TypeScript source** (`exports` points at
`src/index.ts`), so consumers need a bundler or Bun — which every real consumer
has, since they reach it through `@pragma-sh/plugin`, `@pragma-sh/automations` or a
scratchpad frame.

Two things that break the tarball if changed carelessly:

- **`src/generated/constants.ts` is gitignored but must ship.** The `files`
  allowlist in `package.json` is what overrides `.gitignore` at pack time. Verify
  with `npm pack --dry-run` after touching `files` — a tarball without the
  generated module imports a path that does not exist.
- **`files` deliberately excludes `src/lib.rs` and the tests.** `lib.rs` is the
  Rust half of this package and has no business in an npm tarball.

## Key values

- `app.name` / `app.identifier` — mirror in `src-tauri/tauri.conf.json` (Tauri reads
  its config statically; keep the two in sync if you change window defaults here).
- `daemon.protocolVersion` — the **internal** daemon wire protocol. SemVer string
  mirrored from `crates/pragma-protocol`'s Cargo version by `bun run generate`.
  Exact equality on Hello, `gateway.json`, and `/v1/health`. Do not edit it by hand.
  Because `pragma-protocol` is in the linked desktop release group, this moves on
  every desktop release — which is deliberate: every peer that compares it ships in
  one bundle, so a mismatch is a stale process to evict, not a peer to negotiate with.
- `gateway.apiVersion` — the **client-facing** gateway HTTP contract, advertised in the
  pairing payload. **Hand-owned**: no release-please extra-file writes it and
  `bun run generate` does not sync it, and `scripts/release-config.test.ts` fails if
  either ever starts to. It must not be conflated with `daemon.protocolVersion`: Pragma
  Go and the web build embed their copy at build time and reach users on their own
  cadence, so a per-release bump would refuse every installed client the moment the
  desktop shipped a patch. Bump it only on a breaking `/v1` change, and only in the same
  release as a client build that embeds the new value.
- `updates.*` — shipped desktop auto-update defaults (production/dev check URLs,
  poll interval, apply-mode labels, installer platform ids). User overrides live in
  global `.pragma/config.json` `other` block (`OtherSettings`).
- `gateway.discoveryFile` / `gateway.tokenHeader` — local HTTP gateway discovery file
  name and bearer auth header. The gateway port is intentionally runtime-assigned and
  must not be added as a constant.
- `welcome.located` / `welcome.generic` — heading copy for the no-tabs welcome surfaces,
  with the pure formatter in `src/welcome.ts`. Two authored lists, not one list with the
  location clause cut out: the desktop workspace knows which worktree is selected, the
  mobile all-projects home does not.
- `UsageLimit*` — the wire shapes of a usage reading (`AccountUsageEntry.result` carries
  one). `@pragma-sh/plugin` re-exports these types rather than defining its own, and
  `src/usage-limits.ts` holds the pure presentation helpers (percentage, severity, reset
  countdown) shared by desktop and mobile. Refresh cadence is the host's, under
  `accounts.*`.
- `onboarding.*` — first-run flow values: `mediaBaseUrl` for the streamed preview clips,
  and `skill.id` / `skill.targets[]` (`id`, home-relative `directory`, button `label`) for
  the global skill directories the skills step installs into. Rust resolves `directory`
  against the home directory; the frontend only ever sends `id` over IPC.
- `agentTray.*` — the menu bar / tray icon: popover window label and size, its two Tauri
  events, and `sections` (status + title, top to bottom), which both the popover and the
  Linux native menu render. `AgentTraySnapshot` is what the main window publishes.
- `storage.*` — Settings → Storage: large-file threshold/limit, the smallest ignored
  folder offered for deletion, the host scan entry cap, page scan concurrency,
  `protectedFolders` the host never deletes, and reminder interval default/presets.
  The user's reminder lives in global `.pragma/config.json` `storage.reminder`
  (`StorageSettings`); `WorktreeStorage` is the host scan's response shape.
- `theme.fileName` / `theme.modes` — location and color-scheme blocks of the optional
  `.pragma/theme.json` color overrides (see `apps/pragma/AGENTS.md`). Only the file
  contract is shared; the token catalog is derived from `apps/pragma/src/index.css`.
- `scripts.migrationSources` / `scripts.migrationCommitMessage` — the other orchestrators
  whose checked-in lifecycle scripts Pragma can import into `.pragma/scripts.json` (in
  detection priority order), and the commit subject used when the import prompt's commit
  toggle is on. See _Importing another tool's project scripts_ in `apps/pragma/AGENTS.md`.
- `protocol.*` — RPC method, event, and error names shared by Rust and TypeScript.
- `github.*` — OAuth client id, scopes, endpoint URLs.
- Keybindings schema — default key bindings registered in both TS (`useShortcuts`) and
  Rust (`keybindings::default_config`). `keybindings.configFileName` is the editable
  overrides file, resolved against the home directory (global) or the project root.
- `agentStatus.notificationText` — templates for agent alert wording (`{agent}`,
  `{project}`, `{worktree}`, `{tab}`), rendered by the desktop toast/banner
  (`apps/pragma/src/lib/agent-notification-text.ts`) and by the gateway's Expo push
  (`crates/pragma-gateway/src/push/text.rs`). `tabs.defaultTitles` is shared for the same
  reason: both languages must agree on when a tab is still unnamed.
- `gateway.push.*` — Expo push endpoint, batch size, accepted token prefixes, and how
  long a desktop focus heartbeat suppresses phone pushes.
- `agentStatus.*` — shipped defaults and limits for agent alerts: sounds directory,
  clip duration/byte caps, allowed extensions, and whether notifications are on. Users
  override them through the `agentStatus` block of a `.pragma/config.json`
  (`AgentStatusSettings`).
- `files.chunkBytes` / `files.maxBinaryBytes` — chunked binary reads. The host clamps a
  `ReadBytesRange` request to `chunkBytes` (keep it well under the 16 MB protocol frame:
  base64 adds a third) and the frontend refuses to assemble anything past
  `maxBinaryBytes` in the webview's heap.
- `scratchpads.*` — managed local MDX directory, extension, frontmatter key, and metadata
  version shared by CLI, Rust host, and desktop editor; `exportsDirectory` is the
  worktree-relative destination for standalone HTML exports.
  `exportHomepageUrl` is the homepage linked from their watermark.
- `fanout.*` — the durable fanout state file, attempt branch prefix, the member
  floor (there is no ceiling), launch concurrency, follow-up delivery timeout, and the
  `PRAGMA_FANOUT_ID` / `PRAGMA_FANOUT_MEMBER_ID` environment variables every
  attempt session exports. The whole fanout wire contract (`Fanout`,
  `FanoutMember`, statuses, finalize stages, request/result types) lives in
  `schema.json` so the host, the CLI, the SDK, and the desktop share one shape.
- `system1.*` — System 1 (Jev) defaults: `defaultBaseUrl`, `defaultModel`,
  `evaluatePath` (skipped when the configured URL already ends in `/systemone` or
  `/decisions`, e.g. OpenRouter's `/api/alpha/decisions`), `hostModels` (the model a
  blank `system1.model` resolves to per API host — OpenRouter names Jev
  `~typesafe/jev-latest`; read by both `system1.rs` and `lib/system1-settings.ts`),
  the owner-only `credentialFileName` under the app data dir,
  `autoModeFileName` (`.pragma/automode.md`, home- or project-relative), the request
  timeout, and the prompt / `automode.md` character caps. User overrides for the URL and
  model live in the global `config.json` `system1` block (`System1Settings`);
  `System1Status` is what the backend reports to the UI (never the key).
- `AgentModelEntry.canonicalId` — optional provider-qualified id for an aliased model,
  used only by auto mode's benchmark matching.
- `AgentLaunchSelection` / `AgentResumeRequest` — the launch-time selection plugin
  callbacks receive, and what a resume needs (`harnessSessionId`, `selection`, `cwd`).
  `AgentReportPayload.harnessSessionId` / `agentRunId` carry the harness's own session id
  and the Pragma run that reported it; `clearHarnessSessionId: true` forgets the stored id
  (clear wins over a combined `harnessSessionId`, absent/`false` makes no statement) when
  the harness started a new conversation; `CatalogAgent.supportsResume` marks an agent
  whose plugin declared a `launch.resume` callback. `@pragma-sh/plugin` re-exports both
  types.
- `brandIcon` entries — when you add one to `values.json`, add the icon body to
  `apps/pragma/src/lib/brand-icons.json` too (the app never fetches icons over the
  network).

## Rules

- **Never copy a value by hand across the boundary.** If it's needed in both TS and
  Rust, it belongs here.
- **Unreferenced schema definitions still generate TS types** (`bun run generate` uses
  `json-schema-to-typescript` with `--unreachable-definitions`). Define types here even
  if currently only one side uses them — the other side will eventually need them.
- **Re-export new Rust types explicitly.** `typify` generates every definition, but Rust
  consumers only see what `src/lib.rs` lists in its `pub use generated::{…}` block; add
  your type there or the crate won't compile against it.
- The Rust types are generated by `typify` during `cargo build` (build script in
  `src/`). If you change the schema, the Rust types update automatically on next build.

`computer.*` owns task budgets, confidence thresholds, the safe chord catalog, preview cadence/dimensions and the local credential env name; `gateway.localTokenFile` names the separate computer-use credential. Task/snapshot/decision/request types live in this schema so the host, native helper, CLI, SDK, sidecar and desktop share one contract. New optional snapshot/task fields remain wire-optional for older callers.

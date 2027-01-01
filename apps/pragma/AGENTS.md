# apps/pragma — Tauri Desktop App

The Pragma desktop app: React frontend + Rust (Tauri) backend. It is being shrunk into
a thin native client: presentation, native windows/menus/deep links, and client-side
PTY channel forwarding live here; host-owned state moves behind `pragma-server`.

## File map

```
apps/pragma/
├── src/                         # React frontend (TypeScript)
│   ├── components/              # Workspace shell, sidebar, tab strip, dialogs, terminal host
│   ├── components/ui/           # shadcn/ui primitives (generated; avoid hand-edits)
│   ├── lib/
│   │   ├── tauri.ts             # Typed bridge to Rust — the ONLY place invoke() is called
│   │   ├── github.ts            # GitHub client — the ONLY place new Octokit() happens
│   │   ├── pr-signature.ts      # "Created with Pragma" PR footer: build, strip, opt-out
│   │   ├── terminal-manager.ts  # Non-React xterm registry; output bypasses React state
│   │   ├── native-editing.ts    # OS text-editing chords → readline sequences
│   │   ├── agent-alert.ts       # Alert latch (chime + notification, fires at most once)
│   │   ├── native-overlay.ts    # Ref-counted suppression store for native webview overlays
│   │   ├── theme.ts             # `.pragma/theme.json` parse/merge/apply (CSS var overrides)
│   │   ├── theme-tokens.ts      # Themeable color catalog + defaults parsed from index.css
│   │   ├── theme-presets.ts     # Sourced built-in palettes adapted to light/dark theme files
│   │   ├── theme-color.ts       # The only oklch ⇄ sRGB boundary (culori)
│   │   ├── brand-icons.ts/json  # Curated offline icon subset (lucide + simple-icons)
│   │   ├── file-icons.ts        # vscode-icons rendered offline via @iconify/react
│   │   └── utils.ts             # cn() + small utilities
│   ├── generated/               # Git-ignored codegen output (emoji-catalog.ts; `bun run generate`)
│   ├── hooks/                   # use-shortcuts (keybindings), use-escape-to-close
│   ├── components/mini/         # Pragma Mini window root (MiniApp), tab model, project/worktree menu
│   ├── components/tray/         # Tray popover root (TrayApp) and its agent list
│   ├── components/kanban/       # Project agent board (ProjectKanbanWorkspace, cards, draft/completion modals)
    │   ├── state/
    │   │   ├── updates-context.tsx     # Polls GET /api/updates, Install Update, restart confirm
    │   │   ├── workspace-context.tsx   # Projects / worktrees / tabs reducer + context
│   │   ├── kanban-context.tsx      # Project agent board: cards, shell-mode switch, background launch, completion
│   │   ├── github-context.tsx      # GitHub auth state (useGitHub)
│   │   ├── theme-context.tsx       # Loads/merges global + project theme.json, applies on project switch
│   │   ├── agent-status-store.ts   # Runtime agent dots (useSyncExternalStore)
│   │   ├── agent-progress-store.ts # System 1 progress/activity per agent (sidebar)
│   │   ├── worktree-activity-store.ts # Commit/push/PR actions in flight per worktree
│   │   ├── sidebar-preferences.ts  # Compact worktree rows (localStorage)
│   │   ├── agent-pins.ts           # Cosmetic localStorage agent pins
│   │   ├── worktree-pins.ts        # Cosmetic localStorage worktree pins (timestamped)
│   │   ├── right-sidebar-context.tsx
│   │   ├── left-sidebar-context.tsx   # Left project sidebar collapse/width (localStorage)
│   │   ├── editor-dirty-store.ts   # Ephemeral editor dirty state (never in reducer)
│   │   ├── review-done-store.ts    # Ephemeral per-file PR review done-toggle
│   │   ├── review-focus-store.ts   # Ephemeral "scroll this review file into view" request
│   │   └── fix-it-store.ts         # Ephemeral per-PR "fix it list" of flagged review comments
│   ├── App.tsx
│   └── main.tsx
└── src-tauri/                   # Rust backend
    ├── src/lib.rs               # App wiring, managed state, plugins, command registration
    ├── src/db.rs                # Legacy client-local SQLite migrations + typed CRUD
    ├── src/kanban.rs            # Tauri commands for the agent board (CRUD + move)
    ├── src/agent_sessions.rs    # Host-routed launch preparation + interrupted-session restore
    ├── src/mini_window.rs       # Pragma Mini windows: create, route menu actions, `--mini` argv, dock menu
    ├── src/agent_tray.rs        # Menu bar / tray icon + dock badge; `agent_tray/{panel,menu}.rs` present it
    ├── linux/pragma.desktop     # Bundler .desktop template (default + "New Pragma Mini Window" action)
    ├── src/updates.rs           # Desktop auto-update check/download/apply (reload overlay vs OS installer)
    ├── src/pty.rs               # Thin pragma-client adapter + PTY channel forwarding
    ├── src/git.rs               # Git CLI helpers
    ├── src/github.rs            # GitHub auth (0600 token file, OAuth device flow, gh CLI)
    ├── src/fs.rs                # Worktree-scoped, path-safe filesystem commands
    ├── src/main.rs              # Thin entrypoint
    ├── tauri.conf.json          # Window/bundle config; bundles server via externalBin
    ├── tauri.macos.conf.json    # macOS-only window flags (transparency + overlay titlebar)
    ├── tauri.dev.conf.json      # Dev overrides (icons-dev/; "Pragma Dev" titles the window)
    ├── installer-hooks.nsh      # NSIS hooks: stop the detached sidecars before install/uninstall
    ├── installer-hooks.test.ts  # Guards NSIS sidecar coverage and safe MSI process handling
    ├── scripts/stage-daemon-sidecar.sh  # Builds + stages server, pragma-cli, and sidecars
    ├── binaries/                # Staged sidecars (git-ignored; built, never committed)
    ├── icons/                   # Production app icons
    └── icons-dev/               # Dev icons
```

## Adding a Tauri command (frontend ⇄ backend)

1. **Rust** (`src-tauri/src/lib.rs`): write `#[tauri::command] fn my_command(...) -> T`
   and register it in `tauri::generate_handler![...]`. Prefer payload/return types from
   `@pragma-sh/constants` so the contract is shared.
2. **TS** (`src/lib/tauri.ts`): add a typed wrapper
   `export function myCommand(...): Promise<T> { return invoke<T>("my_command", ...) }`.
3. **Components** import the wrapper — never call `invoke()` directly.
4. Add a Vitest that mocks `@tauri-apps/api/core` and a `cargo test` for the Rust logic.
5. **Never block the main thread.** A plain sync `#[tauri::command]` executes inline in
   the webview IPC handler on the macOS main thread; while it runs, painting and every
   queued IPC call (terminal keystrokes included) stall — this was the cause of
   app-wide typing lag. Any command doing a daemon RPC (`host_rpc`), subprocess,
   network, or file I/O must be `async fn` (+ `spawn_blocking` for blocking work, see
   `run_pty_task`) or at least `#[tauri::command(async)]`. Only trivially fast work
   (in-memory state, one SQLite row, native window calls) may stay plain sync.
   `pty_write` is deliberately sync: it only resolves in-memory host state and performs a
   bounded `try_send`; all socket work remains on `pragma-client`'s writer thread. Keeping
   this enqueue command sync preserves invoke order for terminal bytes.

## Pragma Mini windows

A mini window is a second webview running **the same bundle**; `main.tsx` renders
`components/mini/MiniApp` instead of `App` when the window label starts with
`constants.miniWindow.labelPrefix`. It is deliberately lean — no workspace reducer,
onboarding, or board — and reuses the workspace's pieces rather than copying them:
`TabChip` (the tab chrome both strips render), `AgentLauncher` (the presentational half
of `AgentsMenu`), `useTabRenameState`, `TerminalView`/`terminalManager`, `useShortcuts`,
`PluginRuntimeProvider` and `ThemeScopeProvider` (the scope-driven halves of
`PluginProvider`/`ThemeProvider`, keyed on the active tab's project). Rules that keep it
working:

- **Mini chrome uses the shared macOS vibrancy surface.** Its root carries
  `app-content` so the translucent `bg-sidebar` tab strip reveals the native effect;
  the terminal section paints `bg-canvas`. Keep opaque backgrounds off the strip's
  ancestors. Fullscreen and non-macOS windows retain solid surfaces.
  `window_chrome::apply_titled` dispatches native effect installation to the main
  thread: Mini's async window builder runs on a worker, where `window-vibrancy`
  rejects the call and leaves the strip see-through without blur.
- **Mini tabs are never persisted** and are synthetic `Tab`s. A home-directory tab's
  `worktreeId` is `constants.miniWindow.homeWorktreeId`, which `Hosts::host_id_for_worktree`
  routes to the local host. Re-homing a tab ("Open in Project" in its context menu)
  kills its session and spawns a **new** one in the worktree under a fresh id — a remote
  worktree's shell then runs on its own host, which a `cd` could never do.
- **Session ids start with `constants.miniWindow.sessionIdPrefix`.** The main window
  drops agent reports/messages for those ids (`isMiniSessionId`); the mini window applies,
  alerts, and marks seen for its own (`use-mini-agent-status.ts`). Without the filter a
  mini tab's `done` would stick on the main sidebar forever.
- **Notification clicks stay in the originating window.** The native notification
  command captures its calling webview, raises it on click, and emits only there.
  Mini's status hook selects the reported tab; its toast offers **Go to tab**.
  Home-directory tabs have a null notification `projectId`.
- **Menu events go to one window.** `emit_menu_action` in `lib.rs` sends a native menu
  action to the focused mini window when it implements it (`MINI_MENU_ACTIONS`: new tab,
  close tab), otherwise to the main window, raising it. `onMenuAction` therefore listens on
  the **current webview window**, not globally — a global listener would act in every
  window. Anything else that the Rust side `emit`s globally reaches mini windows too.
- **Capabilities** cover `mini-*` (`capabilities/default.json`); a new window label scheme
  needs adding there.
- **Entry points**: File → New Pragma Mini Window (⌘⇧N / Ctrl+Shift+N, handled entirely in
  Rust), the dock/taskbar menu (`pragma_platform::dock`), and relaunching with
  `constants.miniWindow.launchArg`, which the single-instance plugin forwards
  (`on_second_instance`). Windows dev builds run without the single-instance guard, so
  there the jump list starts a second dev instance instead.

## UI: Tailwind v4 + shadcn/ui

- Add primitives with `bunx shadcn@latest add <component>` (writes to
  `src/components/ui/`). Don't hand-roll what shadcn provides.
- Compose primitives into feature components elsewhere in `src/`; keep `components/ui`
  for unmodified primitives.
- Use the `cn()` helper (`src/lib/utils.ts`) for conditional classes. Theme tokens live
  in `src/index.css` (`@theme`/CSS variables) — use semantic tokens (`bg-background`,
  `text-muted-foreground`), not raw colors.

### Icon buttons always carry a tooltip

Every icon-only control goes through `components/ui/icon-button.tsx`:

- **`<IconButton label="New tab">`** is a `Button` that renders its tooltip and its
  `aria-label` from one `label` prop, so the two cannot drift. Keep labels to one or
  two words; pass an explicit `aria-label` when the accessible name has to be longer
  or more specific than the tooltip (`aria-label={`Delete worktree ${name}`}`).
  It composes like a `Button`, so a Radix `*Trigger asChild` can wrap it. Set
  `tooltipDisabled` when the control's own open surface already explains it.
- **`<IconTooltip label="Close tab">`** adds the same tooltip to an icon control that
  cannot be a `Button` (a bare `<button>` with its own layout, a third-party handle).
  That child keeps its own `aria-label`.
- **`TOOLBAR_BUTTON_CLASS`** is the shared muted-until-hover treatment for toolbar and
  header icons — pair it with `variant="ghost"` instead of retyping the classes.
- Never use the native `title` attribute as a tooltip: it is unstyled, slow, and
  invisible to touch. `Tooltip` carries its own provider, so a tooltip works in a test
  that renders one component, and the hover delay is set once in `components/ui/tooltip.tsx`.
- Disclosure carets (tree expanders, collapsible section headers) are deliberately
  left bare — a tooltip on every row's caret is noise, not help.

### Motion (`src/lib/motion.ts`)

Animation uses **Motion** (`motion/react`). Timings, easings, and the shared
variant sets live in `src/lib/motion.ts` — never inline a raw `{ duration }`; add a
named entry there instead, the same rule as colors and shared constants.

- **Animate at the component level.** Tab indicators live with their tab
  components: generic tabs in `components/ui/tabs.tsx`, terminal tabs in
  `components/tabs/TerminalTabs.tsx`. The terminal indicator's shared layout id
  includes the current tab ids, so it slides on selection changes but not when
  closing a tab changes the selection. Modal shrink lives in `components/ui/dialog.tsx` /
  `alert-dialog.tsx` / `modal-shell.tsx`, the +→× rotation in
  `components/ui/plus-close-icon.tsx`. Feature code gets the animation by using
  the primitive, not by re-implementing it.
- **OS "reduce motion" is honoured in three places, and all three are needed.**
  `<MotionConfig reducedMotion="user">` in `App.tsx` covers transform and layout
  animations; `useMotionTransition` covers what MotionConfig deliberately leaves
  alone (`width` on the sidebars); the `prefers-reduced-motion` block in
  `index.css` covers everything CSS drives. Spinners and the agent status pulses
  are exempt there on purpose — they report live state.
- **Enter and exit need opposite easing, and the exit needs longer.** `standard`
  decelerates hard — about 80% of the change lands in the first quarter of the
  duration. On the way out that drops opacity to nearly nothing before a shrink
  has visibly started, so the dialog reads as blinking rather than receding. Exits
  use `motionEase.exit` (accelerating) over a longer duration. Each modal variant
  carries its own `transition` for this reason, and a variant's transition beats
  the component's `transition` prop — do not set both.
- **Disclosure animates `height`, so Radix has to force-mount.** `ui/collapsible.tsx`
  mirrors the root's open state, force-mounts the content, and animates its height;
  the caller's `className` lands on an inner element, because padding on the
  animated box would keep it taller than zero when collapsed. `ui/accordion.tsx`
  gets the same effect from tw-animate-css keyframes and the Radix height var.
- **Motion owns `transform`, so Tailwind `-translate-*` centring cannot survive
  a `scale` animation.** Both dialog families centre with a click-through
  `fixed inset-0 flex items-center justify-center` wrapper instead. Anything
  positioned relative to that (the command palette rides above centre) uses
  `self-start` + a margin, not `top-*`.
- **Radix + `AnimatePresence`:** Radix unmounts content synchronously, which
  leaves no frames for an exit. `Dialog`/`AlertDialog` therefore mirror the root's
  open state in a context and drive presence themselves with `forceMount`.
  Consequence for tests: while a modal animates out, Radix still `aria-hidden`s
  the page behind it, so assert on what's underneath with `findBy*`, not `getBy*`.
- **Bespoke `ModalShell` dialogs** must be toggled with a conditional child inside
  `<AnimatePresence>`, never an early `return null` — the early return is what
  eats the close animation.
- **HTML5 drag and Motion don't mix on one element:** a motion component replaces
  `onDragStart`/`onDragEnd` with its own pan-gesture signatures. Keep native drag
  handlers on a plain wrapper (see `TerminalTabItem`).
- **Sidebar width animates on a single element**, with the collapsed rail rendered
  inside it, rather than swapping in a separate collapsed component — a swap makes
  the centre pane (and the terminal's `ResizeObserver`) jump in one frame. The
  spring is suppressed while the resize handle is being dragged so the edge tracks
  the pointer exactly.
- **Both sidebars share one hook** — `hooks/use-collapsible-panel.ts` owns the
  persisted collapsed flag, the persisted width, and the automatic collapse; the two
  contexts are thin wrappers over it. The automatic collapse is an **overlay** on the
  stored preference, never a write to it: below `layoutBreakpoints` (`lib/responsive.ts`)
  the panel shows its rail, and a manual toggle while the window is narrow wins until
  the width crosses the breakpoint again. Both breakpoints sit under the 1024px default
  window width, so a fresh window still opens with both sidebars showing. Measure the
  window with `useViewportNarrowerThan` (`window.innerWidth` + a `ResizeObserver`),
  never a CSS viewport unit — WKWebView does not recompute those on a live resize.
- **The toolbar row scrolls sideways rather than colliding.** Every control in the
  `h-9` row is `shrink-0` inside an `overflow-x-auto` scroller, with the right group
  pushed by `ml-auto` (an auto margin collapses to 0 on overflow; `justify-between`
  would strand it past the scroll origin). The macOS traffic-light padding stays on the
  non-scrolling row outside the scroller, so panning can't slide a control under the
  window buttons. Horizontal scrollbars are globally 0px high, so the pan is invisible.

### User themes (`.pragma/theme.json`)

`src/index.css` stays the **single source of truth for the shipped defaults**. The
themeable catalog is not mirrored in TypeScript: `src/lib/theme-tokens.ts` imports
`index.css` with `?raw` and parses the `:root` (light) and `.dark` (dark) blocks, so a
new color variable is picked up automatically — `theme-tokens.test.ts` fails until it is
also placed in a `THEME_TOKEN_GROUPS` section. Because Vitest stubs CSS imports to `""`,
`vitest.config.ts` sets `css: true`; don't remove it.

- Overrides live in an optional `.pragma/theme.json` at two scopes (path from
  `constants.theme.fileName`), read/written by `read_theme`/`write_theme`. Layers merge
  per token: `index.css` <- global <- project, so switching projects re-applies instantly.
- `applyThemeOverrides` injects one `<style id="pragma-theme-overrides">` at the end of
  `<head>`, under **doubled selectors** (`:root:root`, `.dark.dark`). A themed dark
  `sidebar` also gets a higher-specificity `.dark.dark.vibrancy` rule that mixes its
  selected tint to 40% opacity, preserving macOS desktop blur.
- Values are persisted as `oklch(...)` to match the defaults. `src/lib/theme-color.ts` is
  the only place that converts; the shadcn color picker speaks sRGB, so colors outside the
  sRGB gamut clamp when edited through it.
- Built-in palettes live in `src/lib/theme-presets.ts`, include sourced light and dark
  ramps, and replace only the selected scope's `colors` block when applied. Selecting
  Pragma removes that block so the stylesheet defaults, including macOS vibrancy, stay
  authoritative; merged values equal to a stylesheet default are also omitted.
- Plugins may contribute selectable palettes with `defineTheme` and `definePlugin({ themes })`.
  Theme Settings shows global contributions at global scope and adds active-project
  contributions at project scope. Applying one copies its light/dark token values into
  `.pragma/theme.json`; runtime theme resolution never depends on plugin remaining installed.
- The app renders dark-only (`<html class="dark">`). The Theme settings page previews the
  light ramp by temporarily removing the `dark` (and `vibrancy`) classes.

## GitHub integration

`apps/pragma/src/lib/github.ts` is the **only** place `new Octokit()` happens — the
same discipline as the `invoke()` rule. Components import typed helpers
(`findPullRequestForBranch`, `createPullRequest`, `getChecksStatus`,
`listReviewThreads`/`resolveReviewThread`/`unresolveReviewThread`, …); they never build
a client. The client is lazily built from the stored token (`githubToken()`) and cached
by token, so sign-in/out rebuilds it (`resetGitHubClient`).

**Response cache.** `lib/github-cache.ts` is a stale-while-revalidate store over every
read helper (PR summary, comments, commits, files, reviews, threads, checks, branches).
Fresh hits return immediately; stale hits return the cached value and kick a background
revalidate so the next tick / subscriber sees fresher data without blocking paint.
`force: true` bypasses. Mutations (`createIssueComment`, `createPullRequest`,
`mergePullRequest`) seed or invalidate the relevant keys. The Pull Request tab, the
PR review tab (metadata + local file diffs), and the worktree-sidebar PR lifecycle
poll all ride this cache at a 10s cadence.

**"Created with Pragma" footer.** `lib/pr-signature.ts` owns the marketing block Pragma
appends to every PR it opens: a heading linking to `github.homepageUrl`, a small "Open
worktree" link under it, and the opt-out line. `createPullRequest` appends it and
`toSummary` strips it, so the block exists only on GitHub — inside Pragma every consumer
of `PullRequestSummary.body` sees what the author wrote. Three constraints drove the
shape, and each is easy to undo by accident:

- **It is text, not an image.** The footer used to carry a hosted SVG button
  (`assets/pr/open-worktree.svg` on `raw.githubusercontent.com`), because GitHub's
  markdown sanitizer drops `data:` URIs. That made a raw URL on `main` a published
  contract baked into PR bodies in other people's repositories. It is now a plain
  `<sub>`-wrapped markdown link — do not reintroduce a hosted asset.
- **The href must be `https`.** The sanitizer keeps only `http`/`https`/`mailto`, so a
  raw `pragma://open?worktree=…` would render as inert text. The link points at
  `github.prSignature.openUrl` (`https://pragma-app.sh/open`), which forwards its query
  string to the deep link. The worktree id resolves only on the machine that owns it;
  elsewhere the deep link falls back to the current selection.
- **The block is delimited by markers,** so `stripPrSignature` is idempotent, tolerates a
  body GitHub truncated before the end marker, and never stacks two footers when a draft
  is regenerated.

The opt-out is `github.prSignature` in the **global** `.pragma/config.json` only (Settings
→ GitHub → Pull requests); there is no project layer, matching the rest of the GitHub
section. The setting is cached until a Settings save fires `pragma:config-changed`.

**Review threads.** `listReviewThreads` paginates GraphQL, requests `originalLine` as a
fallback when `line` is null (outdated anchors), and reads author avatars via
`... on User/Bot/Mannequin` fragments — `Actor.avatarUrl` is **not** on the GraphQL
interface and a bare `author { avatarUrl }` 400s the whole call (zero comments).

**PR lifecycle colors.** `pullRequestLifecycle` maps a summary to
`open | draft | merged | closed | none`. Sidebar merge glyph: green = open, purple
(`text-skill`) = merged, red = closed. Header chip adds a yellow `merging` state while
the merge mutation is in flight. Conversation comments post **optimistically**.

Everything **secret/OS/git** stays in Rust (`src-tauri/src/github.rs`): the token is
stored in a **`0600` plaintext file** (`github-token`, owned by `TokenStore`) — the
same model the `gh` CLI uses, and **never SQLite**. The OS keychain is deliberately
**not** used: keychain items are scoped to the app's code signature, so unsigned dev
builds re-prompt on every launch. The plaintext file has no signature check.

Also in Rust: OAuth **Device Flow** polling (`reqwest` blocking, no client
secret/PKCE), `gh` CLI detection/adoption, `origin`→`owner/repo`, fetch+ahead/behind,
conflict-aborting pull/sync, push, the local `base...HEAD` PR file diff, and remote-branch delete. Worktree-scoped
GitHub git operations must run through the owning host's `git` RPC so remote project
paths are evaluated on the remote host, not the desktop client. The
`oauthClientId`, scopes, and endpoint URLs are in `@pragma-sh/constants` (`github` block);
the setup-skip flag persists in the `settings` table (`github.setupDismissed`).

Auth state is held by `state/github-context.tsx` (`useGitHub`) and gates both the
GitHub step of the first-run onboarding flow and the **Pull Request** right-sidebar
subtab. The PR
subtab (`right-sidebar/PullRequestTab`) resolves logged-out → create
(`CreatePullRequestView`, TipTap markdown editor) → view (`ViewPullRequestView`). A PR
view keeps each check-run/status name and state; its merge card shows passed/failed/pending
counts and expands to a per-check dropdown. The card shows exactly one merge control: conflict
resolution when GitHub reports a conflict, otherwise **Watch, fix and merge** while CI is
failing or running (`isCiWatchOffered` in `state/ci-watch-store.ts`), otherwise the plain
**Merge pull request** button. The watch split button (`github/CiWatchControls`, standard
harness picker) _replaces_ the plain button, so its menu carries **Watch and fix** and the plain
merge too; both merges share `useMergeActionState` (`github/MergeActionControls`) and are
disabled without write access (`hooks/use-merge-permission`, `canMergePullRequests` in
`lib/github.ts`). An armed or stopped watch stays visible either way. The watch **record** is host-owned
(`pragma-core::ci_watches`, the `ciWatches` RPC, `ci_watch_rpc` in `src-tauri/src/ci_watches.rs`)
so `pragma-cli ci` arms, reads, and disarms the same watch. The desktop _drives_ it:
`github/CiWatchMonitor`, mounted once in `App`, lists every registered project's records (worktrees from the client DB, never the loaded snapshots) each
`startRefreshLoop` tick (`whileHidden`) and `state/ci-watch-store.ts` advances the live
ones, writing every transition (`fixing`, attempts, `merging`, `merged`, `failed`) to the
host first — the host rejects writes to a stopped record, which is how a CLI disarm racing
a poll wins. Each arm has its own `id` that `update` must name, so an outliving poll cannot touch a re-arm; the attempt's check snapshot is on the record (`fixChecks`). `merging` is written immediately before the merge is sent and is the point of no return (the host refuses arm, disarm, and clear); the merge is pinned to the checked head SHA. The fix agent is resolved from the watched worktree's project (`loadProjectAgent` in `plugins/agents.ts`), not the selected one. Failure prompts include check summaries and best-effort GitHub annotations
through `lib/github.ts`, the attempt count, and the `pragma-cli ci disarm --reason`
escape hatch. A fresh head with checks or an existing check rerun closes only that fix tab
and rearms the watch; pending jobs from the original run do not count as a restart. After
`github.ciWatchMaxFixAttempts` (3) launches that still fail, the watch stops as `failed`
and never merges; it merges only when every check on the head passed. Stopped watches
show in the PR pane (full reason, Dismiss) and as a sidebar row line
(`WorktreeRowDetails`). Watches stop on PR close or cancellation; cancelling leaves an
already running agent tab open. When GitHub reports a PR as unmergeable, the
merge card becomes a conflict alert. Its **Sync with Base Branch** action syncs the head,
fetches the actual base repository (including cross-fork upstreams), and merges its latest
base branch into the current worktree; clean merges push immediately, while conflicts
remain for local editing. While Git reports an active merge, the card prompts the user to
resolve and commit the conflict, and offers a confirmed **Abort Merge** action that discards
conflict-resolution changes. A PR review opens a `pr-review` `TabKind`
(v7 `pr_number` column) rendered through
`SplitHost` (`github/ReviewTab`): per-file done-toggle (ephemeral
`state/review-done-store.ts`), side-by-side diff via the shared `editor/MergeDiff`
(fed lazily near the viewport by `github_pr_file_diff`), and inline thread resolve/unresolve.
Each diff pane (`github/ReviewFileDiff`) is drag-resizable (`hooks/use-vertical-resize.ts`),
and polls git only while near the viewport. A pane is `overflow: hidden` until the user clicks
into it, so the wheel reaches the page natively. Don't go back to a JS wheel redirect: a
non-passive wheel listener pushes every scroll through the main thread. Refreshes keep
unchanged file/thread references (`github/review-data.ts`) so the memoized file sections
don't all re-render. Comment navigation goes through `settleCommentIntoView`
(`github/review-scroll.ts`), which re-centers the comment in its pane and the pane on screen
each frame until it holds still. Don't use `scrollIntoView` (smooth or `EditorView`'s)
here: the diff is virtualized, so it aims at estimated line heights and overshoots, and
CodeMirror's version also scrolls every ancestor.

Each `ReviewThreadCard` also offers two fix affordances: **Fix** (opens
`github/FixCommentDialog` to launch an agent on that one comment) and **Add to fix it
list** (flags it into the ephemeral `state/fix-it-store.ts`); the tab header's **Address
fix it list** button opens `github/FixItListDialog` to fix the whole batch at once. Both
dialogs share `hooks/use-fix-launcher.ts` (agent pick via `hooks/use-agent-selection.ts`,
an optional new-worktree to fix on, then `startSession`) and build prompts with
`lib/fix-it-prompt.ts`.

**Stacked pull requests.** `PullRequestStackCard` reads GitHub's explicit stack object
through the versioned `2026-03-10` REST stack API; never infer membership only from
base/head branch relationships. It appears in both PR surfaces, maps stack branches to
exact project-worktree branches, links eligible local ancestor chains, and creates
missing tracking worktrees bottom-to-top. GitHub exposes no public cascading-rebase
mutation, so **Sync stack** runs the official `gh stack sync` in a terminal; do not call
private web endpoints. **Merge stack** requests GitHub's public asynchronous merge endpoint
for the top PR, polls through completion, then offers to delete every uniquely matched local
stack worktree and branch. Post-merge cleanup closes before I/O and delegates local cleanup
to the shared optimistic workspace delete action; remote-branch failure is reported separately
and must never prevent local worktree/branch deletion.

The resolve/unresolve toggle is **optimistic**: `ReviewThreadCard` flips the thread in
place and fires the GraphQL mutation in the background, reverting + toasting **only on
failure** — it never refetches the whole tab. `MergeDiff` gives both panes a
**line-number gutter** and **syntax highlighting** (custom dark `pragmaHighlightStyle`
in `editor/codemirror-theme.ts`; grammar detected from filename via
`@codemirror/language-data` into a `Compartment`). It takes optional
`comments: DiffComment[]` and mounts each as a block widget via React portal. Markdown
is rendered read-only via `react-markdown` + `remark-gfm` (`github/GitHubMarkdown`).
The `simple-icons:github` glyph is bundled offline through `brand-icons.json`.

## Agent connector (frontend side)

The frontend stores runtime agent status in `state/agent-status-store.ts` via
`useSyncExternalStore`. Status dots: `done` = green, `running` = yellow, `attention` =
red, precedence **red > yellow > green** when aggregating a tab's agents or a
worktree's tabs. Project-switcher icons aggregate every loaded worktree using the same
precedence. Green is a "finished, go look" notification. Right-clicking a project icon
removes its client registration and cascaded metadata without deleting checkout files.

The Rust event bridge subscribes once per connected host (`agent_events::start_for`):
the local managed server at startup, and each SSH remote when it registers or
agent-auth reconnects. All hosts emit the same `pragma:agent-report` /
`pragma:agent-status-reset` Tauri event names so the frontend store is host-agnostic.

`running`/`attention` persist through a focus; viewing a tab clears its `done` entries
from the store (`clearDoneStatusForTab`) **and tells the daemon to drop the stored
`done`** (`markAgentsSeen`, `MarkAgentsSeen` request) — both when the tab becomes
on-screen and when a `done` report arrives for an already-visible tab. Closing a tab
drops all its status (`removeAgentStatusForTab`).

**Detailed sidebar rows.** Agents are listed only inside their worktree's row — there is no
separate flat agents list. Worktree rows are **detailed** by default (`WorktreeRowFrame`'s
`details` slot: a GitHub mark + open-PR number + its CI rollup glyph
(`components/github/ChecksStateIcon.tsx`, one GraphQL `getPullRequestChecksState` per
poll), git action, one line per agent with an
always-drawn progress bar floored at 10%) and fold back to the one-line layout with the
**Compact rows** switch in Settings → Sidebar (`components/settings/SidebarSection.tsx` over
`state/sidebar-preferences.ts`, a persisted per-device `createToggleSetStore` — deliberately
not `config.json`). The title line never changes shape between the two. Status colors and labels live once in
`lib/agent-status-style.ts`, shared by `AgentStatusDot` and the progress bars.

**Worktree sections.** Ports, Whiteboards, and Scratchpads are not bottom-of-sidebar cards:
they are sections in each row's `details` slot (`components/sidebar/worktree-sections/`),
one chip per section with a nonzero count, expanding its body inline. Built-ins and plugin
`ui.worktreeSections` share one renderer (`WorktreeSections.tsx`), so they get the same
chips, ordering, persisted expand state (`pragma.worktreeSections`), and error boundary.
Plugin `sidebarCards` still render at the bottom. Three rules hold it together:

- **Counts run in probes, not in the chip.** Every section's `useCount` hook mounts in its
  own `CountProbe` (`lib/count-probe.tsx`) inside `WorktreeRow`'s outer `<div>`, which
  renders on every row whether or not it shows details. A hook per component keeps the
  rules of hooks intact as plugins come and go. A probe that moves in the tree remounts,
  resets its count to `null`, and hides what it was counting, so keep each probe in one
  place (see `PluginSidebarCards.tsx`).
- **One fetch per worktree.** A chip's count and the body it expands read the same
  `createWorktreeListStore` cache (`state/worktree-list-store.ts`). Refresh by
  `invalidate`, triggered by a worktree's own tab signature (`use-section-refresh.ts`), not
  by `projectTabs` identity, which churns on every tab in the project.
- **Opening from a row targets that row.** `openScratchpadFile` / `openWhiteboard` take an
  optional `worktreeId` and select it. Without it they open in the _selected_ worktree,
  which is wrong for a row the user is not on.

**System 1 agent progress is owned by Pragma, not the plugins.** `state/agent-progress-store.ts`
listens to every rich message (`subscribeAgentMessageEvents` — the same stream Pragma Go renders) and,
per agent, debounces (`system1.agentProgress.debounceMs`), keeps one request in flight (a
message landing meanwhile re-runs it once), and pauses for `errorBackoffMs` after a failure.
It sends the first user prompt, a differing latest follow-up, the last assistant reply, and
recent tool names through `system1_agent_progress` (Rust adds the key, the activity verbs,
and the progress levels from `CONSTANTS.system1.agentProgress`) to the `pragma-ai
agent-progress` sidecar. An agent whose status disappears is forgotten, so its next prompt
is a new task. The tracker is mounted once, in `WorkspaceShell` (not the sidebar, which the
agent board and Settings replace), and only runs while a System 1 key is configured.

**Git actions report like agents.** Wrap commit / push / PR / merge work in
`trackWorktreeActivity(worktreeId, kind, work)` (`state/worktree-activity-store.ts`); the
sidebar shows it while it runs and briefly after it settles. Its wording per kind and
state is the table in that file. New call sites that commit, push, or open a PR should be wrapped
too. Between actions, a row says **Ready for PR** while an AI-drafted PR waits to be
opened: the PR form is persisted per worktree by `state/pull-request-draft-store.ts`, whose
`drafted` mark is set only by an AI draft (Commit & PR or Shift+Tab), survives edits, and
clears when the PR opens or the form is emptied. Write PR form state through that store.

**The menu bar / tray icon and the dock badge show what the main window publishes.**
`hooks/use-agent-tray.ts` (mounted once through `AgentTrayPublisher` in `App.tsx`) resolves
the status snapshot to an `AgentTraySnapshot` (`lib/agent-tray.ts`) and sends it through
`setAgentTray`; `src-tauri/src/agent_tray.rs` holds no agent logic of its own. Rules:

- **Two presentations, chosen with `cfg!`, not `#[cfg]`,** so both compile and test
  everywhere: a popover window on macOS/Windows (`agent_tray/panel.rs`), and a native menu on
  Linux (`agent_tray/menu.rs`), where AppIndicator reports neither clicks nor a position.
- **The popover reuses the sidebar's rows** (`WorktreeRowFrame`, `AgentLineButton`,
  `AgentStatusLine`, `describeAgentActivity`). Change those, not a copy in `components/tray`.
- **The badge counts `attention` only**, and holds until the agent moves on, like the red
  dot. `done` agents are listed under "Waiting for review" but not counted.
- **The popover is hidden, not closed**, so `on_window_destroyed` destroys it with the last
  real window. Otherwise closing Pragma's window would leave the app running.
- **It shows itself only after the page reports a height** (`set_agent_tray_height`). The page
  measures in a layout effect because `ResizeObserver` does not fire in a hidden window.
- **Its window label must stay in `capabilities/default.json`** (a Rust test checks it).
- On Linux, creating a tray without an AppIndicator library **aborts the app**; `install`
  asks `pragma_platform::tray::supported()` first. The packages depend on the library
  because the build image has `libayatana-appindicator3-dev`; with the non-Ayatana package
  Tauri would name a dependency current Debian no longer ships.
- jev cannot click a menu bar icon. `POST /menu` with id `agent-tray.click` on the dev bridge
  toggles the popover at the icon's real position; `/eval` with `window: "agent-tray"` reads it.
- The macOS icon is a template image rendered from `@pragma-sh/brand` by
  `bun run --filter pragma tray-icon`.

**Alerts (chime + system notification) are gated by a latch separate from the dot
store.** `lib/agent-alert.ts` keeps an `alertedStatusByKey` latch keyed by
worktree+tab+agent. Store the latest status, attention kind and request id on arrival,
including when already viewed. A new question or command can arrive without an
intervening running report. Release on running, cleared or tab close. A replay of the
same report restores the dot silently. Only tabs in a focused, visible window count
as seen, including split panes and Mini. `lib/window-focus.ts` supplies this state to
the UI and gateway presence. Returning to a tab clears green dots and active toasts
without overwriting the latched request id.

**Alert wording is templated in `@pragma-sh/constants`, not written inline.**
`lib/agent-notification-text.ts` renders `agentStatus.notificationText` into a title
(agent name + what it wants) and a body naming the project, worktree, and tab the report
came from — `workspace-context` resolves those names with `describeAgentLocation` and
passes them as `AgentAlertOptions.location`. The same templates are rendered in Rust by
`crates/pragma-gateway/src/push/text.rs` for phone pushes, so a toast, an OS banner, and
a push read identically. Change the templates, and keep the two renderers in step.

`lib/gateway-presence.ts` reports this window's focus to the gateway
(`POST /v1/push/presence`, re-reported on a heartbeat) so a paired phone is not pushed an
alert the user is already reading here. "Focused" is OS focus **and** document
visibility, tracked as two independent inputs: an occluded or minimised window can still
hold OS focus, and it can be hidden and restored without Tauri ever emitting a focus
change, so reacting only to hiding would strand the window in the unfocused state and
buzz the phone for alerts the user can see. Only a change in the conjunction is reported,
so the heartbeat is not restarted on every visibility flip.

macOS agent system notifications are clickable: the frontend calls the macOS-only
`show_agent_notification` Tauri command instead of the generic notification plugin, and
Rust emits `pragma:agent-notification-clicked` with `{ projectId, worktreeId, tabId }`;
the event is scoped to the originating webview. `workspace-context` routes that through
`navigateToAgentLocation`, while Mini selects its own tab. Non-macOS falls back
to the regular plugin notification.

Launchable agents are plugin contributions, not Tauri-loaded JSON files. Pure Pragma
plugins use `@pragma-sh/plugin` `defineAgent`; Claude Code, opencode, Cursor, and GitHub
Copilot CLI agent definitions live in their host-tool plugin packages as the single source
of truth. None ships as an active Pragma plugin: onboarding offers integrations for agent
CLIs found on the machine, and only user-approved installs register global plugin paths.
Desktop and `pragma-plugins` discover global/project plugins through `.pragma/config.json`.
Agent definitions with the same plugin id obey scope precedence (`project > global`), so a
project plugin replaces its global copy instead of contributing duplicate agents.
Agent definitions carry `id`, `name`, optional `iconPath`, `launch.command`, optional model
providers, optional
`prefillDelayMs`, optional `startupInput` (`[{ delayMs, data }]`, sent after `start` and
before prompt prefill), and optional prefill controls (`prefillMode: "bracketed" |
"plain"`, `prefillSubmit`, `prefillSubmitDelayMs`). The prompt body and its submit key
are always sent as two separate PTY writes (`prefillSubmitDelayMs` apart, default 200ms)
so a paste-aware TUI commits the text before the submit keypress lands — this is why
Agent-board background launches and foreground launches both submit reliably across agents.
Use these only for generic pre-TUI gates / input semantics owned by that agent
definition; core must not hard-code per-agent keystrokes. `pragma-cli` is
installed/updated to `~/.local/bin` on production startup. Dev builds install it under
their isolated instance data directory (`<data-dir>/bin`) so concurrent worktrees cannot
overwrite each other's helper with an older binary. Daemon terminal sessions export the
matching `PRAGMA_CLI` and prepend its directory to `PATH`; production still warns when
`~/.local/bin` is absent from app startup `$PATH`.

Agent definitions may also declare typed `excludeFeatures`; this metadata crosses the
shared catalog so `agent verify` skips unsupported optional capability groups.

Model providers may be static arrays or async plugin functions. The shared selector is one
nested dropdown (`NestedDropdown`): hovering an agent reveals a searchable model submenu,
and hovering a model that has reasoning reveals a regular effort submenu. It resolves
model lists lazily when an agent submenu is hovered and caches the last result.
Host-specific CLI parsing belongs in the plugin agent's model provider, not Rust/Tauri
IPC. There is no provider-level Auto model; when a model has reasoning entries, the
model-only choice is shown as Auto reasoning. Agent plugins use the plugin SDK exec service,
which runs in the active project/worktree context.

Agent icons live in each agent plugin package's `assets/` directory and are
referenced as Vite asset URLs passed through `iconPath`; do not store these host-tool
brand assets in `apps/pragma`. External plugin agents may pass a browser URL, an
absolute filesystem path, or a plugin-dir-relative icon path; relative paths resolve
against the plugin manifest directory and are converted to Tauri asset URLs.

Agent pins are cosmetic localStorage state in `state/agent-pins.ts`.

First-run agent plugin recommendations use the reviewed lock bundled with the app, then
check agent names against the same GUI-augmented `PATH` used to launch children. Startup
must not wait for GitHub or execute every candidate CLI with `--version`: either can delay
the final onboarding step indefinitely. The published-lock fetch is therefore bounded (and
falls back to the bundled copy), and the probe only resolves names. On Windows that `PATH`
also carries `%APPDATA%\npm` plus the winget and Scoop shim directories, because a
GUI-launched app never inherits the `PATH` an interactive shell builds.

Manual terminal launches get a second chance after onboarding: when the submitted command
matches an official agent without a loaded integration, the desktop offers to install its
reviewed integration while letting the command continue. A loaded global/project plugin
that contributes the same agent executable suppresses the prompt. The user can dismiss one
run or persist `plugins.agentCommandPromptDismissed` in the settings table with **Don't show
again**.

Both agent-plugin install dialogs close before installation starts. Installation continues
in the background; success or failure is reported later through a toast, so npm/network or
host-configuration work never traps the user behind a modal. On Windows the installer runs
`npm` through its resolved `npm.cmd` batched by `cmd.exe /C`, and the package's
`sh scripts/install.sh` step through Git for Windows' `bash.exe` when there is no `sh` on
`PATH` — a bare `Command::new("npm")` cannot start a batch shim, and `sh` does not exist.

Worktree pins are cosmetic localStorage state in `state/worktree-pins.ts`
(worktree id → pin timestamp). The sidebar promotes pinned worktrees to roots
at the top (newest pin first); each row exposes a hover pin button, a
context-menu Pin/Unpin item, and a filled pin glyph that unpins when clicked.

**The desktop does not own plugin watchers — `pragma-server` does** (see
`crates/pragma-server/AGENTS.md`). It used to: the frontend started a `pragma-watch`
child per launched agent session and stopped them all whenever plugin contributions
were replaced. That tied a watcher's life to a frontend that restarts, switches
projects, and reloads plugins far more often than a session ends, so every such event
silently orphaned every running agent — mobile interjections and answers reached the
server and went nowhere, while the desktop noticed nothing because typing into the
terminal bypasses watchers entirely. Sessions outlive the app; watchers must too. Do
not reintroduce a watcher spawn here.

## Remote access (tunnel + pair modal)

`pragma-server/src/tunnel.rs` supervises remote-access tunnel exposing local HTTP
gateway to paired mobile device. It reads `tunnel` key of `~/.pragma/config.json`
(`{ command, urlPattern }`), falling back to `CONSTANTS.tunnel.default{Command,UrlPattern}`
so Rust and TS agree; `{port}` is the only template variable and is filled with the live
gateway port. The child is spawned with `std::process::Command` (never the shell plugin);
reader threads scan **stdout and stderr** against the regex (cloudflared prints to stderr).
Server-owned state holds child + status (`idle | starting | active(url) | error(msg)`).
`tunnel.enabled` persists toggle and restores tunnel on server startup. Tauri commands
`tunnel_start` / `tunnel_stop` / `tunnel_status` are thin RPC adapters (+ typed wrappers
in `src/lib/tauri.ts`), so desktop exit does not kill mobile forwarding.

The full-frame Settings workspace (native **Settings…**, `⌘,` on macOS) owns Pragma Go
pairing; the project sidebar has no phone shortcut. `PragmaGoSettings` toggles the tunnel
and renders a `PairingPayload` QR (via `uqr`, offline). Its separate browser-pairing card
persists `gateway.webEnabled` in global `.pragma/config.json`; the gateway serves `/web`
only while this explicit setting is true. The **Keep awake** switch persists
`gateway.keepAwake` (default `constants.gateway.keepAwake`, on); the tunnel supervisor
holds a `pragma_platform::power::SleepInhibitor` while the tunnel runs and the setting is
on, and `tunnel_sync_keep_awake` makes it re-read the setting without a restart. Encode/validate helpers live in
`src/lib/pairing.ts`. The tunnel deliberately survives leaving Settings.
"Regenerate token" calls `regenerate_gateway_token` (kills gateway, deletes the
`gateway-token` file, respawns) — paired devices must reconnect. The gateway's lifecycle is
`src-tauri/src/gateway_process.rs` (`GatewaySupervisor`): one start at a time, a watcher
thread that restarts a dead gateway with backoff (1s→5min, reset after a minute up), a
fast error while starting or backing off so no command blocks on it, `gateway.log`
rotated to `.log.1` past 10 MiB, and a kill only after `/v1/health` reports the
discovery file's `instanceId` and the pid is a `pragma-gateway`. The gateway commands run
on `spawn_blocking` (`run_blocking` in `lib.rs`). Settings also reads
`gateway-devices.json`, which the gateway updates from authenticated mobile identity
headers, and exposes supported global/project `.pragma/config.json` values through forms.

## First-run onboarding

One flow, not a stack of modals. `components/onboarding/OnboardingModal.tsx` is the
single first-run surface: a non-dismissible dialog with a progress bar whose steps are
welcome → GitHub → AI provider → agent plugins → the Pragma skill → theme → add a
project. It replaced the separate `GitHubSetupModal`, `AiSetupModal`, and
`AgentPluginSetupModal` — **do not reintroduce a second first-run modal**; add a step.

- **Every step is skippable**, and skipping still records that step's own flag
  (`github.setupDismissed`, `ai.setupDismissed`), so a skipped step does not come back
  through another door.
- **Steps reuse the real surfaces** — `GitHubAuthOptions`, `AiAuthOptions`, the theme
  `ThemePresetGrid` that Settings → Theme also renders, and
  `useRecommendedAgentPlugins` (the agent-CLI probe the old modal owned). A step is
  copy plus layout, never a second implementation of the thing it configures.
- **The agent-plugin step points unsupported-agent users to the Pragma skill.** Keep that
  self-service route visible even when no supported CLI is detected.
- **Preview clips stream** from `constants.onboarding.mediaBaseUrl` (the marketing
  site's `public/media`) instead of being bundled: the two clips are ~12 MB and play
  once. `PreviewVideo` falls back to a placeholder when the site is unreachable.
- **The skill step writes to disk.** `install_pragma_skill` (Rust, `onboarding.rs`)
  extracts the `skills/pragma` tree — compiled in with `include_dir!`, so dev and every
  installer behave the same — into `~/.agents/skills/pragma` and/or
  `~/.claude/skills/pragma`, per `constants.onboarding.skill.targets`.
- **The AI step's OAuth login must survive re-renders and StrictMode.** `ai_login`
  spawns one `pragma-ai login` sidecar that binds a fixed loopback callback port. An
  effect that restarts on a fresh `onSuccess` identity, or StrictMode's mount →
  cleanup → mount, then races a second spawn against the first: the orphan keeps the
  port and every later attempt dies with `Failed to start server. Is port <n> in use?`
  and never opens a browser. `AiAuthOptions` therefore reads its callbacks through a
  ref (effect deps are the provider alone), and `ai_login` spawns **while holding the
  registry lock**, replacing any live session for the same id, so a cancel can never
  land between spawn and insert.
- **Completion lives in the settings table** (`onboarding.completed`,
  `onboarding.tourCompleted`) behind `state/onboarding-context.tsx`. An unreachable
  backend degrades to "already onboarded" rather than gating the app.

Afterwards `components/onboarding/WorkspaceTour.tsx` runs a four-stop guided tour on the
generic `components/ui/tour.tsx` primitive (spotlight cutout + card, Escape skips). Its
anchors are `data-tour` attributes named by `TOUR_ANCHOR`, so restyling or rewording a
control cannot break the tour; a step whose anchor is missing is skipped rather than
stranding the tour. The tour waits for a project, because three of its four anchors only
exist then. Settings → Other has a **Replay the tutorial** button that clears both flags.

## Settings sections

`components/settings/SettingsWorkspace.tsx` is the shell: a scope toggle (Global /
Project), a nav list, and one section component per panel (`SettingsCard` is shared).
Sections listed in `PROJECT_SECTIONS` support both scopes; everything else is
app-global and falls back to Plugins when the user switches to Project scope. The
**Automations** section (global scope) embeds `AutomationsWorkspace` and reads the
automations context rather than `config.json`, so like Theme it renders past the
config load state. `openSettings(section?)` deep-links a section (the command
palette's "Open automations" uses it).

**Storage** (`components/settings/storage/`) also renders past the config load state:
it scans disk, not `config.json`. Global scope boxes every project, project scope the
current project's worktrees. `useStorageScan` runs `constants.storage.scanConcurrency`
host scans at a time **only while mounted** — unmounting cancels the running ones on
the host — and `storage-model.ts` turns the results into treemap boxes without counting
a byte twice (a large file inside an ignored folder is inside that folder's box).
`StorageReminderWatcher` (mounted in `App.tsx`) raises the global `storage.reminder`
toast; which occurrence was dismissed is a cosmetic per-install localStorage value.
The treemap is drawn on a `<canvas>` in GrandPerspective's style — its fixed palette
deliberately ignores the theme — from the host's per-worktree `tree` (every top-level folder's total, plus the root's
loose files). `storage-model.ts` draws only folders of `TREEMAP_MIN_FOLDER_BYTES`
(15 MB) or more, whole, and never individual files.

Plugins add React settings sections with `defineSettingsPage` and
`definePlugin({ ui: { settingsPages: [...] } })`. Pages follow plugin scope precedence,
render under the standard plugin boundary, and use the same host hooks as sidebar tabs.
They are **not** top-level navigation items: `PluginsSection` nests each plugin's pages
under that plugin's row in the Plugins list (matched by `package.json` name, falling back
to the config specifier), and opening one swaps the Plugins pane for the page behind a
"Plugins" back button. Only the current scope's pages nest, since the list shows only that
scope's configured plugins; a page whose plugin has no row in this scope still gets a row
of its own so its settings stay reachable.

**`useSdk` throws until the gateway is up, and the gateway spawns lazily.** Any
contribution that calls it — a sidebar card or a worktree section's `useCount` is the
common case, since both render at startup — throws during that window, so `RenderPluginContribution` resets the plugin error
boundary on SDK connectivity as well as the caller's reset key. The reset clears the caught
error without remounting healthy child subtrees; only a contribution that actually crashed
renders afresh, so component-local state in working plugins survives the connectivity flip.
Without it the boundary latches a startup transient as a permanent "Plugin … crashed.
Pragma SDK is not connected yet" card, even though `useRuntimeSdk` retries every 2s and
connects seconds later. A crash card that _survives_ connection is a real failure: check the
console for `plugin SDK bridge: gateway unavailable, retrying`.

**AI** is in `PROJECT_SECTIONS` and holds both the AI providers and System 1
(`System1Section.tsx`). Global scope shows the connected providers, the System 1 connection (`components/ai/System1ConnectionForm.tsx`, shared with the
onboarding AI step's `System1OnboardingCard`) and the global `automode.md` editor;
project scope shows only that project's `automode.md`. The key is written through
`system1_set_api_key` and is never read back — the UI only sees `System1Status`, cached
in `state/system1.ts` so every picker shows or hides **Auto** together. `system1.baseUrl`
goes through the page's queued `persist`; onboarding (no Settings page mounted) patches
the global file with `saveGlobalSystem1Settings`.

**Other** (`OtherSection.tsx`) is global-only: override `other.serverUrl` and
`other.autoDownload` in `~/.pragma/config.json`. Reads migrate legacy
`updates.checkUrl` / `updates.autoDownload`; next save removes old block. Dev/`pragma-dev-*` instances default
to `http://localhost:3000/api/updates`; production uses `https://pragma-app.sh/api/updates`.
`InstallUpdateButton` sits above the project switcher when a shipped-into-the-app
component is behind. Reload writes a UI overlay version marker; restart installs the
verified native installer **in place and relaunches** (`install_restart_update` in
`updates.rs`, OS work in `pragma_platform::install`): macOS stages the `.app` out of the
read-only, Finder-less mounted DMG next to the bundle the app runs from, then a detached
helper swaps it in by rename after exit and `open`s it; Windows runs the NSIS setup `/S`
after exit and relaunches; Linux installs the `.deb`/`.rpm` through `pkexec` before
quitting and relaunches. **The successful in-place quit deliberately leaves the
workspace alone**: every project, worktree, tab row, and split layout stays, and
nothing is closed or killed. The relaunched desktop reattaches to sessions that
survived on the host, and the host restores an agent run the restart interrupted
from its durable record — the old `close_all_tabs` teardown deleted exactly those
rows and sessions. `updates.rs` carries a source-contract test
(`restart_update_never_closes_tabs`) guarding the no-teardown rule. Nothing is
touched when it falls back to the installer either. The app quits itself ~750ms after returning
`{ relaunching: true }`; the helper logs to `install.log` beside the downloaded
installers. When in place is impossible (not a bundle, read-only destination, no
`pkexec`, prompt cancelled, `.msi`) it falls back to opening the installer and returns
`fallbackReason`, which the toast shows. Bytes reach the installer only after the sha256
and minisign checks. The relaunched app replaces the old `pragma-server` only if its
hello `buildId` differs from the bundled binary's hash (see `crates/pragma-client`).
Under today's linked release train the protocol version — and so the server binary —
changes on every desktop release, so in practice every restart update restarts it. Release CI packages `dist/` as a tar archive for
React-only releases. Rust extracts it under the instance update directory and serves only
that tree through the private `pragma-ui` protocol; subsequent launches navigate back to
the installed overlay. A `.pending` marker is removed only after `UpdatesProvider` mounts;
an overlay that fails before that point is deleted on next launch so bundled UI recovers.
Do not broaden that protocol to arbitrary app-data paths.
Applying either kind records the target version under the `updates.pendingVersion`
setting; `take_completed_update` hands it back exactly once, on the first launch whose UI
or app version equals it, and `UpdateSuccessDialog` then shows the post-update screen
(share links from `lib/share-pragma.ts`, and a GitHub star row: hidden when already
starred, a one-click star through `lib/github.ts` when signed in, a repo link otherwise).
The setting lives in the client DB rather than `localStorage` because a reload update
moves the webview to the `pragma-ui` origin, which has its own storage. Every production asset and the
manifest binding its version/apply mode/URL are minisign-verified against
`PRAGMA_UPDATE_PUBLIC_KEY` compiled into release builds. **That key and every `.sig` are
base64-wrapped minisign boxes** — the form `tauri signer generate` and `tauri signer sign`
emit, starting `dW50cnVzdGVk…` — and `minisign` parses only the unwrapped
`untrusted comment:` text, so `minisign_box_text` unwraps both before parsing. 0.4.0
shipped without that step and rejected every update with `invalid update public key:
Missing encoded key in public key`; its tests had signed in raw minisign form and never
met a real key. `verifies_a_real_tauri_signed_release_manifest` pins the real format with
the 0.4.0 manifest and CI's signature under `src/testdata/updates/`. A local release build
needs the variable exported, or it compiles in an empty key and refuses every update:
`PRAGMA_UPDATE_PUBLIC_KEY="$(cat <the .key.pub tauri signer generate wrote>)"`. Linux selects `.deb` vs `.rpm`
from its package family; AppImage sessions are deliberately not offered a restart update
until replacement can be atomic. Any change outside `apps/pragma/src/` produces restart
metadata and platform installers.

**Keybindings** (`KeybindingsSection.tsx`) is a table of every action with the chord
that actually applies after the `default → global → project` merge, whether it differs
from the built-in default, and Record / Stop / Reset. While recording,
`setRecordingKeybinding(true)` mutes `useShortcuts` and `set_menu_accelerators_enabled(false)`
clears the native accelerators, so chords the app already owns (⌘T, ⌘W) can be
captured instead of firing. Writes patch only the recorded action+platform in the
selected scope's file through `read/writeKeybindingsFile`, then dispatch
`pragma:keybindings-changed` so live shortcuts reload. Rust validates every write with
`keybindings::validate_overrides`, so a bad patch can never break all shortcuts.
Number navigation is part of the same action table: Cmd/Ctrl+1–9 selects a visible
worktree, while Option/Alt+Shift+1–9 selects a tab in the current worktree. Holding a
configured action's modifiers reveals its key badge on the matching sidebar rows or tab
entries; remapping either family updates both behavior and hints without a reload.

**Terminal** (`TerminalSection.tsx`) edits the `terminal` block of the scope's
`config.json` (`{ backend, distro }`) — the shell a plain new tab opens in. The
distribution list comes from `useWslDistros(worktreeId)`, which probes `list_wsl_distros`
**once per worktree**: the probe shells out to `wsl.exe`, so a distribution installed
while the app is running only appears after a reload or a worktree switch. The same hook
and the same `lib/shell-profile.ts` helpers back the new-tab menu, so the two surfaces can
never disagree about what is installed or hidden.

**The probe is host-scoped, and the worktree is what picks the host.** `list_wsl_distros`
does not run `wsl.exe` on the desktop machine — it sends a `wsl` RPC to the daemon that
owns the worktree (`ssh_host::client_for_worktree`), which for a local project is the
managed local server. A project opened over SSH runs its terminals on the remote machine,
so probing locally would both hide that host's distributions and offer local ones it
cannot launch. Pass `null` only where no worktree applies (global settings), which probes
the local host. Anything that fails — an unreachable host, a daemon too old to know the
method, no `wsl.exe` — degrades to an empty list, which hides every WSL affordance.

In the new-tab menu, **Terminal** is a submenu (PowerShell, then the distributions) only
when distributions exist; with none it stays a plain one-click item, because a submenu of
one is just a hover the user cannot skip. A pick from that submenu is passed to
`createTerminalTab(worktreeId, shell)` and persisted on the tab, so it survives a server
restart. **⌘T/Ctrl+T deliberately passes no profile at all**: the session layer then
resolves the project's `terminal` block, then the global one, so the shortcut always
opens whatever Settings currently calls the default — copying the default onto the tab
instead would freeze it at the value it had when the tab was opened.

**The submenu's "Default" badge means the shell Settings selected, never
`WslDistro.default`.** Those are two unrelated defaults and conflating them is the bug
this note exists to prevent: WSL's flag names the distribution `wsl.exe` starts without
`-d`, which says nothing about what Pragma opens. `useTerminalSettings` resolves the
badge from both config scopes with the same project-first, same-scope-wins rule the
server applies, so the badge always names the shell ⌘T would actually launch. A bare
`{ backend: "wsl" }` with no `distro` is resolved onto the WSL-default distribution by
`effectiveDefaultProfile`, otherwise it would match no menu entry and draw no badge at
all. Settings dispatches `TERMINAL_SETTINGS_CHANGED_EVENT` after writing so the badge
moves without a remount.

**Agent Status** (`AgentStatusSection.tsx`) edits the `agentStatus` block of the
scope's `config.json` (`{ notificationsEnabled, soundName }`). Clips live in
`CONSTANTS.agentStatus.soundsDirName` (`.pragma/assets/sounds`) under the home
directory or the project's main worktree, listed/read/imported through
`list_agent_sounds` / `read_agent_sound` / `import_agent_sound`. Uploads are duration-checked
in the webview (only it can decode audio) and byte-capped on the host. `lib/agent-status-settings.ts`
resolves the effective settings (project over global over `CONSTANTS.agentStatus`),
caches them until `pragma:config-changed`, and `agent-alert.ts` plays the chosen clip —
falling back to the built-in chime — before deciding whether to raise a notification.

The clips a fresh install starts with are bundled, not synthesized:
`src-tauri/resources/sounds/*.wav` (CC0, provenance in that directory's `CREDITS.md`) are
copied into the home-directory sounds directory by `agent_sounds::seed_bundled_sounds` at
startup. It runs **only when that directory does not exist**, so an update never
resurrects a clip the user deleted or overwrites one they edited. They are 16-bit PCM WAV
rather than Ogg on purpose: `decodeAudioData` — the playback path — has no Ogg Vorbis
support in WKWebView.

## Workspace mirror publisher

`src-tauri/src/workspace_mirror.rs` mirrors the desktop's entire workspace state
(projects/worktrees/tabs) to `pragma-server` so a paired phone can render the session
launcher. `WorkspacePublisher` is managed Tauri state: a cheap cloneable handle whose
`trigger()` sends a non-blocking signal to a single worker thread. The worker drains
bursts with a ~250ms idle debounce, reads all rows from `Db` (`list_projects` +
`list_all_worktrees` + `list_all_tabs`), groups them by owning host, and sends each
host its `PublishWorkspace` snapshot. The work never runs on the macOS main thread.
Mutation commands (`create_tab`, `close_tab`, `rename_tab`, `set_tab_*`,
`create_plugin_webview_tab`, `create_worktree`, `rename_worktree`, `hide_worktree`,
`delete_worktree`, `add_project`, `remove_project`, `clone_project`) and brokered `control.rs` handlers
(`worktree_create`, `worktree_delete`, `worktree_rename`, `worktree_set_hidden`,
`tab_open`, `tab_close`, `tab_rename`, `agent_session_launch`) all call `trigger()` after
their DB write.

Before each publish the worker runs `adopt_headless_worktrees`: any git checkout under
`<project>/.pragma/worktrees/` the DB does not know (created by `pragma-server`'s
headless `agentSessionLaunch` while the app was closed) is inserted as a worktree row
parented to the project's main worktree, keeping the directory name as its id so remote
clients' ids stay stable. The one exception is fanout worktrees: their hierarchy is
host-owned and git carries no parentage, so adoption reads the durable fanout snapshot
(`fanout_parentage`) and parents the coordination parent under its source and each
attempt under that parent — otherwise the host's pick-time `validate_finalize` rejects
the merge because an attempt is no longer a direct child of its fanout parent. Coordination
parents are inserted before their attempts, and adoption repairs existing fallback-parented
rows rather than skipping them. Pick forces this reconciliation and publishes the repaired
snapshot before host validation, rather than racing the publisher's debounce. Adoption is
best-effort. Fanout snapshots are host-wide, so tab adoption filters each fanout by
`projectId`; it also enforces that a tab's project matches its worktree and repairs legacy
cross-project rows from older builds.

## Account providers

The toolbar's `components/accounts/AccountProvidersMenu.tsx` replaced the usage-limits
popover. All state is host-owned and read through `accounts_rpc` (routed to the project's
host) into `state/accounts-store.ts`, one shared store per project that polls usage once per
account while subscribed. The store itself (`ProjectAccounts`), the provider → account views,
and the usage-limit helpers live in `@pragma-sh/accounts-view`, shared with Pragma Go —
`state/accounts-store.ts` only keys stores by project and adapts them to React, and
`lib/usage-limits.ts` only maps severity onto Tailwind classes. Binding resolution stays on
the host (`effective`, `loginKeys`) — never re-derive it here. Every agent launch passes the bound accounts' env to its PTY spawn: `startAgentInTab`
through `terminalManager.setSpawnEnv`, background launches directly; `resolveAgentLaunchEnv`
never blocks a launch for more than 5 s. Settings → Account Providers
(`components/settings/AccountsSection.tsx`) renders the menu's own
`components/accounts/ProviderSection.tsx` with `wide` + `manage` — keep the two one UI, never
a second Settings-only layout. The page pins the chips' write scope via `rowActions(…, scope)`.

## Agent session preparation & resume

`components/dialogs/SessionRestoreDialog.tsx` (mounted once in `App`) presents the
host's read-only `sessionRestoreStatus` report through `session_restore_status` /
`sessionRestoreStatus` in the typed bridge. It polls all connected hosts, refreshes on
agent-stream reconnect, and includes proactive recovery of unmounted/background tabs.
The host retains attempted-restore outcomes for its boot, so a desktop launched after
recovery still sees the summary. Dismissal is cosmetic localStorage boot acknowledgements,
never cancellation or a second recovery authority; ordinary live-PTY reattachment stays silent.

An agent launch is prepared by the worktree's **owning host** before its command
is written, so a session can be restored after a crash or a native-update quit.
The desktop side is two thin host-routed adapters
(`src-tauri/src/agent_sessions.rs`, typed wrappers `prepareAgentLaunch` /
`restoreAgentSession` in `lib/tauri.ts`):

- **`prepareAgentLaunch(worktreeId, tabId, agentId, command, selection)`** sends
  the `tabs` RPC `prepareAgentLaunch` op (the `action`-tagged `TabsRequest`) and
  returns `{ command, runId?, commandLine? }`. For a supported agent the host
  wraps the argv in `pragma-cli agent run --run-id …` and tracks the child's
  exit; for an unsupported one the command comes back unchanged. `selection` is
  the shared `AgentLaunchSelection` from `@pragma-sh/constants` (re-exported by
  `lib/tauri.ts`), so the wire shape has one source of truth.
  **Before the op runs, the wrapper barriers the host**: it resolves (and
  reconnects) the worktree's client, publishes that host's workspace snapshot
  with `workspace_mirror::publish_snapshot_to` — a synchronous publish that
  waits for the host's acknowledgement, so a worktree or tab created moments ago
  is mirrored rather than lost to the publisher's debounce — and then registers
  every project root with the host's plugin catalog, so a brand-new project's
  agent resolves instead of failing as unknown. Both run inside
  `spawn_blocking`; the main thread never blocks.
  **`commandLine` is the literal line to type, rendered by the host** for a
  tracked launch from the live session's `shell_program()`: PowerShell/`cmd.exe`
  quoting on Windows, POSIX elsewhere, POSIX for a WSL profile, and whatever the
  remote host's own platform needs. The desktop **forwards it unchanged and
  never re-resolves the shell or re-quotes the argv** — only the host that owns
  the session knows the shell that will parse the typed line. A tracked result
  without a line is a host error the caller surfaces rather than joining the
  argv itself. The launch's PTY must exist before preparation for this to be
  possible: the foreground path prepares after its terminal connected, and the
  background path spawns before preparing.
- **`restoreAgentSession(worktreeId, tabId)`** sends `restoreAgentSession` and
  returns whether an interrupted session was restored. A host that still has a
  live PTY keeps it (no duplicate); `false` means no eligible record only — an
  eligible record whose resume fails is an error the desktop surfaces.

`startAgentInTab` keeps its sync/void signature. Internally it computes the
legacy argv, registers the account env as before, marks the tab as having a
launch in flight (`terminalManager.markLaunchPending`), then waits for the
terminal connection, resolves the worktree from the mounted tab, asks the host
for the prepared command, and only then schedules the delayed write. A tracked
launch types the host-rendered `commandLine`; an unsupported one keeps the
legacy `agentStartCommand` join (a single token stays raw). A preparation failure
is rendered into the tab with `terminalManager.writeNotice` — **never through
`writeWhenReady`**: that is PTY _input_, and an interpolated host error would be
executed by the shell. `writeNotice` writes to the xterm renderer (or a toast
when no terminal is live) and never reaches the shell. The failure is never
swallowed into the untracked command, which would start a fresh conversation.

`startBackgroundAgentSession` **spawns its detached PTY first, then prepares**
(the host needs the live session to render the line), and rejects on preparation
failure. Because the session may already exist by then, it kills the PTY only
when this launch actually spawned it — a racing mount's live session is never
destroyed — and callers that close the tab do so through the normal teardown.
The pending-launch marker is set before the spawn (so a racing mount cannot ask
the host to restore a session being created), cleared in a `finally`, and
cleared on `dispose`, so a closed tab can never keep a later mount from
restoring.

`TerminalManager.connect` treats the first attach of a mounted tab as a
three-way fork: a **definitive** `session not found` asks the host to restore the
session and attaches to it when `restored`; `restored: false` spawns the tab's
shell as before; a transport/auth failure (anything else) surfaces in the
terminal and **never** spawns a replacement. A restore RPC failure surfaces too —
errors must never fall back to a fresh conversation. A tab with a launch in
flight skips the restore round trip entirely and uses the legacy spawn path, so
a mount cannot race a brand-new launch; the connection generation still guards
every step, so a superseded attach never attaches or leaks a stream.

## Remote agent session launch

`control.rs` handles the brokered `agentSessionLaunch` control method: it resolves or
creates the target worktree + a new terminal tab via the existing Rust paths, tags the
tab as agent-owned on the daemon (`setAgent`), replies `{ worktreeId, tabId }`
immediately, then emits the `pragma:agent-session-launch` Tauri event. The tab change is
announced as `tabOpenedBackground` so the UI refreshes without selecting the tab —
selecting would mount a terminal and spawn an empty shell that races the background
agent `ptySpawn` (leaving a plain terminal with no agent command or prompt). A
`workspace-context.tsx` listener runs the proven agent-board background-launch sequence
(`startBackgroundAgentSession` → `startWatcherForAgentSession`) so board-invisible
launches from a phone work identically to an agent-board card start. The PTY spawns
directly — no mounted terminal needed. Bracketed prompt prefills wait for the PTY's
alternate-screen enter sequence (bounded by the same 15-second fallback used by
headless server launches) before typing, so slow agent startup cannot swallow the
phone's prompt; plain-mode agents retain their configured fixed delay.

## Server sidecar + instance channel

See `crates/pragma-server/AGENTS.md` and `crates/pragma-client/AGENTS.md` for the
server/client internals. App-side notes:

**The server ships as a Tauri sidecar.** A release app launches it from beside its own
executable (`pragma-client::sidecar_executable("pragma-server")`); a debug app spawns it via
`cargo run -p pragma-server`. The local HTTP gateway ships the same way: debug builds
run `cargo run -p pragma-gateway -- --socket <daemon.sock>`, release builds run the
`pragma-gateway` sidecar. The sidecars are staged by `scripts/stage-daemon-sidecar.sh`
(`cargo build -p pragma-server`, `cargo build -p pragma-gateway`, plus copy with host
triple), wired in three places: `tauri:build`'s `beforeBuildCommand` runs it
`--release`, `tauri:dev` runs it (debug) before `tauri dev`, and the pre-push hook runs
`bun run --filter pragma sidecar:server` before `cargo check` because Tauri validates
`externalBin` paths during compilation. Use the package script rather than bare `bash`
so Windows resolves Git Bash instead of WSL's launcher.
Release jobs run natively on each architecture, including `windows-11-arm`, so the host
triple names and builds matching Rust and Bun sidecars instead of cross-compiling only
the app shell.
`tauri:dev` also runs `web:stage` before Tauri starts so the gateway receives the latest
Pragma Go browser bundle in its copied debug resources. Staging after startup is too late
because the gateway loads that manifest once.
The server/gateway are spawned directly with `std::process::Command`, **not** the shell
plugin. `pragma-cli`, `pragma-ai`, `pragma-github`, and `pragma-automations` are staged
by the same script. Agent integration plugins are installed separately by users and are
never copied into app resources.

**The Windows installer must stop the sidecars, not just the app.** Windows locks a
running executable's image file, and Pragma's sidecars outlive the window on purpose —
`pragma-server` owns the terminal sessions, `pragma-gateway` serves paired phones. They
run from the install directory, which for the default `currentUser` NSIS mode is
`%LOCALAPPDATA%\Pragma`, so installing over a live instance aborts with
`Error opening file for writing: …\AppData\Local\Pragma\pragma-server.exe`. Tauri's
template only waits for `${MAINBINARYNAME}.exe`, so `installer-hooks.nsh` (wired in via
`bundle.windows.nsis.installerHooks`) stops the main binary first — the app respawns the
server and gateway when it sees them exit, so killing them under a live app just re-locks
the files — then every `externalBin` sidecar, from both `NSIS_HOOK_PREINSTALL` and
`NSIS_HOOK_PREUNINSTALL`. A locked file during uninstall is skipped _silently_ and leaves
`$INSTDIR` behind, so the uninstall hook is not optional. **Adding a sidecar to
`externalBin` means adding it to `PragmaForEachSidecar` in `installer-hooks.nsh`;**
`installer-hooks.test.ts` enforces that, because the failure is invisible until someone
installs over a running app.

**The per-machine MSI deliberately relies on Windows Installer Restart Manager.** Do not
add WiX `util:CloseApplication` entries for the app or sidecars. That custom action selects
processes only by executable basename and runs elevated, so an install, update, or
uninstall could terminate another user's Pragma instance or an unrelated same-named
process. Restart Manager discovers processes from locks on files owned by the MSI, which
keeps process selection tied to this installation. A headless sidecar that Restart Manager
cannot close may require a reboot; that is safer than force-terminating an unverified
process. `installer-hooks.test.ts` guards against restoring the removed basename-based WiX
fragment.

The NSIS hook warns before it kills, but only where nothing else would: with the window open
Tauri's own prompt covers it, so the extra dialog fires **only** when the app is closed
and a sidecar is still alive — the steady state after closing the window, where the
server is holding detached terminal sessions that replacing its binary will end. That
keeps the total at exactly one dialog either way. Silent (`/S`) and passive (updater)
runs never block on it. None of this touches runtime: the macros exist only inside
`setup.exe`/`uninstall.exe`, and `detach_spawned` still outlives the window as before.

**Anything the build writes into a watched directory will restart `tauri dev`.** The
watcher covers `src-tauri` _and_ every Cargo path dependency (`packages/constants`,
`crates/*`), and it reacts to the write itself, not to a content change. Because
`tauri:dev` stages sidecars and regenerates constants immediately before starting
`tauri dev`, each can kill the app and force a full
rebuild — on Windows the relink then collides with the still-running `pragma.exe`, which
holds a lock on its own binary.

The two halves are fixed differently, and the boundary was measured rather than assumed:

- **Inside `src-tauri`** — ignore it in `.taurignore` or `src-tauri/.gitignore`. The
  repo-root `.gitignore` does **not** work; the watcher never reads it. `binaries/` and
  `resources/web/` are ignored for exactly this reason.
- **Outside `src-tauri`** — ignoring is not available: a `**/src/generated/` pattern in
  `.taurignore` did not stop `packages/constants/src/generated/constants.ts`, and neither
  did a `.gitignore` placed inside that package. Such a generator must instead **not
  write when nothing changed** — see `packages/constants/scripts/generate-types.ts`, which
  compares before writing. This matters because `generate` runs from `pretest` and
  `pretypecheck`, so any `bun run test` alongside `bun run dev` used to restart the app.

**Dev, prod, and every dev worktree are fully isolated by an instance "channel".**
`instance_channel` in `src-tauri/src/pty.rs` returns `pragma` for a production build
("Pragma") and `pragma-dev-<hash>` for a dev build ("Pragma Dev") where `<hash>` is
`pragma_protocol::dev_channel(workspace_root)` — a deterministic hash of the absolute
workspace root. Two worktree checkouts → different channels; same worktree → stable
across rebuilds. Product identity (not `cfg!(debug_assertions)`) is deliberate so a
release-built dev app keeps its own per-worktree instance.

The frontend port is isolated too: `scripts/tauri-dev.ts` finds a free Vite/HMR port
pair starting at 1420, overrides Tauri's `build.devUrl`, and exports the same
`PRAGMA_DEV_PORT` to Vite. Do not reintroduce a fixed-port preflight; concurrent
worktrees are expected to run together.

- **Data dir:** `instance_data_dir` returns the legacy app-data root verbatim for prod
  (no relocation) and `app_data_dir/<channel>` for dev. `lib.rs` `setup_app` resolves
  the channel once, opens the DB and `TokenStore` under that dir.
- **Server dir:** same channel; on Linux it's `$XDG_RUNTIME_DIR/<channel>`, elsewhere
  `<app_data_dir>/<channel>`. The app hands the channel to the server via
  `PRAGMA_SERVER_CHANNEL` + `PRAGMA_APP_DATA_DIR` env vars. The socket file remains
  `daemon.sock` for SSH streamlocal compatibility.
- **The OS-level single-instance guard must key off the channel too, not the bare
  bundle identifier.** `tauri-plugin-single-instance` (Linux + Windows only, wired in
  `run()` in `lib.rs`) defaults to deduping on `Config::identifier` alone
  (`com.pragma.app`), which every dev worktree shares with production — a second dev
  checkout would redirect into the first instead of starting its own. On Linux,
  `Builder::dbus_id` lets us scope the D-Bus service name to
  `"{identifier}.{channel}"`. On Windows the plugin hardcodes its named mutex to
  `Config::identifier` with **no** override in its public API, so there the guard is
  only installed when the channel is `pragma_protocol::PROD_CHANNEL`; every dev
  worktree runs unguarded on Windows rather than colliding.

**Remote projects use the same host-server protocol through an SSH streamlocal
bridge.** `ssh_host::connect_remote_project` probes the remote project, ensures a
protocol-compatible `pragma-server` is running under the production channel, registers
the host in `Hosts`, records the project-path route in `router.db`, and inserts the
client-local project metadata. Route preferences persist only non-secret SSH metadata
(`host`, `port`, `user`, `authMethod`); agent-auth routes reconnect in the background
on app startup and terminal spawn reconnects them on demand if the UI wins the startup
race, while password/key-passphrase routes stay disconnected until the user reconnects.
Worktree lifecycle git operations and `.pragma/scripts.json` setup/teardown commands
route through the owning host via `pragma-core` RPC. So do global lifecycle scripts:
`scripts.rs::load_global_scripts_on_host` reads `~/.pragma/config.json` through the
host's `filesystem` RPC (`HomeDir` + `ReadFile`), so an SSH project uses the remote
machine's global scripts.

## Native menubar + Settings / Troubleshooting menus

Built once in `src-tauri/src/lib.rs` `install_menu` — `Menu::default(app)`, native
**Settings…** (`⌘,` on macOS) opening a full-frame workspace with a back button,
**Guided Tour** (replays the workspace tour only — never the first-run tutorial — via
`restartTour` on `onboarding-context`), plus a `Troubleshooting` submenu with **Restart Server** and **Open Server Logs**. Menu clicks
are forwarded as the `pragma:menu` Tauri event; `workspace-context` handles them via
`onMenuAction` in `lib/tauri.ts`. **Restart Server** calls `restart_daemon`
(`PtyClient::restart` = kill + respawn + confirm reachable) with a `sonner` toast.
**Open Server Logs** opens the `log` tab; logs load through `read_daemon_log`
(`PtyClient::read_log`, reading `log_path()` — beside the socket, not app data). Add a
menu action: id const + item in `install_menu`, `MenuAction` variant +
branch in `handleMenuAction`. Accelerators live in one `MENU_ACCELERATORS` table (they
mirror the default keybindings); the items are kept in `WorkspaceAccelerators` managed
state so `set_menu_accelerators_enabled` can suspend them while Settings records a chord.

Workspace accelerators (Settings, New Terminal Tab, Close Tab, Command Palette, Command
Mode) **must** be real menu items — the webview otherwise swallows chords like `⌘T`/`⌃T`.
`install_workspace_menu` builds them once into a `WorkspaceMenuItems` struct (one struct,
not a growing argument list — clippy's `too_many_arguments` caps it at seven), then hands
that to `install_macos_workspace_menu` or `install_non_macos_workspace_menu`; the latter covers **both Linux and Windows**, which
share Ctrl-based chords. The non-macOS arm builds its **own leading `Pragma` submenu**
rather than appending to `Menu::default`'s `window` one: `Menu::default` gives Linux no
File submenu at all and Windows' carries a generated id, and appending left "Settings…"
as the last entry of an unrelated menu — which on Linux reads as "there is no way to open
settings". Keep that arm gated
`#[cfg(not(target_os = "macos"))]`, never `#[cfg(target_os = "linux")]`: the latter
silently drops every accelerator on Windows _and_ trips `-D warnings` there, since all
five bindings then go unused.

**Linux's Window menu uses ordinary items, not predefined window items.** Tauri's
default Minimize / Maximize / Close Window items are unsupported by muda's GTK
backend and silently disappear, leaving a blank popup on Wayland and X11 (including
WSLg). `src-tauri/src/window_menu.rs` replaces that submenu on Linux and handles its
actions with native window APIs, targeting the focused window (Mini included), with
the main window as fallback. Close Window has no Ctrl+W accelerator: that belongs to
Close Tab. macOS and Windows retain their native predefined items.
`cargo test -p pragma --test linux_window_menu` exercises the replacement with real
native menu objects on the OS main thread, including macOS, without starting Pragma's
servers or webviews. It is **Unix-only**: a Tauri test binary imports comctl32 v6-only
symbols (`TaskDialogIndirect`), but `tauri-build` embeds the common-controls manifest
into the main executable alone, so on Windows the test exe would abort at load with
`STATUS_ENTRYPOINT_NOT_FOUND` (0xc0000139); Windows keeps its native predefined items
and needs no coverage here. On headless Linux use `xvfb-run -a` (otherwise it reports a
skip).

**Settings is opened through the native menu, command palette, or shortcut.** The
project-sidebar footer has no Settings button. Outside macOS the menu bar is drawn
inside the window and some Linux desktops hide it, so Settings also has an
"Open settings" command-palette entry and a real `openSettings` keybinding
(`⌘,`/`Ctrl+,`) handled in the webview. `menu_accelerator` therefore returns `None` for
`settings.open` off macOS, and `use-shortcuts.ts` only defers that chord to the native
menu when the platform is `mac` (`MAC_ONLY_NATIVE_MENU_ACTIONS`) — otherwise the two would
both claim it.

## Deep links (`pragma://open`)

`pragma://open` opens the app and starts the new-session flow. Optional query params:
`agent` (agent id; falls back to the default/first when missing or unknown),
`message` (the prompt, **base64-encoded** — decoded before display), `worktree`
(target worktree branch id), and `autoSubmit` (truthy → launch immediately, bypassing
the dialog). The scheme is registered in `tauri.conf.json` (`plugins.deep-link.desktop.schemes`)
via `tauri-plugin-deep-link`. `src-tauri/src/lib.rs` `install_deep_links` registers it at
runtime (Linux), stashes a cold-start URL in `PendingDeepLink` (drained once by the
`take_pending_deep_link` command), and emits every runtime URL as the `pragma:deep-link`
event. `workspace-context` parses it with `parseNewSessionDeepLink` (`lib/deep-link.ts`):
auto-submit launches via `startSession`; otherwise it dispatches the `pragma:new-session`
window event that `ProjectSidebar` opens the prefilled `NewAgentSessionDialog` with. Note:
deep links only reach a packaged/registered app — `tauri dev` on macOS won't receive them.

**On Linux and Windows a deep link only reaches a _running_ app through
`tauri-plugin-single-instance`.** macOS hands the URL to the app that already owns the
scheme; the other two just execute the binary again, so without that plugin every
`pragma://` link cold-starts a **second** Pragma — which shows an empty duplicate window,
loses the link, and collides with the running instance over the server lock
(`pragma-server is already running (lock held at ...)`). It is registered **first** in the
builder chain (it decides primacy before anything else initialises) and gated
`#[cfg(any(target_os = "linux", windows))]`, because on macOS a single-instance guard would
be the bug rather than the fix. Its `deep-link` feature re-emits the forwarded URL through
the deep-link plugin's own `on_open_url`, so all three platforms converge on one code path
— which is why the single-instance callback only raises the window and must **not** emit
`DEEP_LINK_EVENT` itself, or every link is handled twice.

`pragma://install-plugin?package=<npm-name>` opens install review. Package name is only a
selector: app resolves exact version, integrity, cached manifest, and command from official
GitHub lock. Native installer runs `npm pack` / `npm install --ignore-scripts` in private
staging, verifies tarball integrity plus manifest hash, runs reviewed manifest command, then
registers managed absolute path globally. Never put tarball URL or command in deep link.

## Terminal rendering (xterm + WebGL)

Terminal output → xterm in `src/lib/terminal-manager.ts`; never route through React
state or the workspace reducer. Terminals use `@xterm/addon-webgl`; DOM rendering is too
expensive for interactive TUIs and can stall the rest of the webview. WebGL contexts live in a
bounded least-recently-used cache (`WEBGL_RENDERER_CACHE_SIZE`). Normal tab switches retain the
renderer and glyph atlas, avoiding the visible top-to-bottom repaint caused by dispose/reload.
A hidden terminal evicted after the cache fills keeps its xterm buffer, parser, and output stream;
`TerminalView` restores WebGL in a layout effect before the revealed tab paints. This supports
more terminals than the GPU context budget without replay or a visible fallback-renderer flash.
Visible split panes may temporarily exceed the warm-context budget; excess contexts are shed as
soon as those panes become hidden again.
Context loss gets bounded consecutive retries, and a successful paint resets that retry budget.
Keep `@xterm/xterm` and `@xterm/addon-webgl` pinned to versions built from the same upstream
commit: their texture-atlas contracts change together. The current aligned beta includes atlas
merge, shared-renderer invalidation, and texture-capacity fixes absent from stable 6.0/0.19.

Frontend output writes are serialized through xterm's write callback
(`pendingOutput` / `writeInFlight`) to coalesce bursts behind the in-flight
parser/render pass. Scrollback is bounded to 5000 lines (`TERMINAL_SCROLLBACK_LINES`).
Queued renderer output is byte-capped (`TERMINAL_PENDING_OUTPUT_MAX_BYTES`). Each stream tracks
an absolute server output-byte cursor: ordinary disconnect preserves xterm state and reconnects
from that cursor, so only missing bytes arrive and existing output is never replayed. The server
requests a bounded reset only when retained scrollback no longer covers the cursor. Renderer
overflow still performs destructive bounded recovery rather than growing the webview heap.
Stream generations make late attach/detach completions harmless. Each xterm parser write is at most
`TERMINAL_WRITE_CHUNK_MAX_BYTES` (64 KiB). Recovery invalidates the old stream immediately,
then waits for its current xterm write callback before reset/replay; if that callback does not
drain within the bounded timeout, the widget is recreated instead. Every normal parser write has
the same watchdog, so a lost xterm callback cannot permanently stall scrolling and echo. Never reset an xterm with
an outstanding write callback or let a late callback mutate replacement state.

**Start recovery** (`src/lib/terminal-start-recovery.ts`). A failed attach/spawn/restore is
classified: transport failures (`io error`, unreachable server, `rpc error Internal` — e.g.
the plugin catalog timing out during an agent-tab restore) are transient and retried with
jittered exponential backoff (500ms→10s, 8 attempts), shown as one in-place
`[pragma: … retrying in Ns]` line; a reattach keeps its output cursor across retries.
Anything else, or an exhausted budget, writes `[failed to start terminal: …]` plus
`[pragma: press Enter to retry]` and swallows other input until Enter. A stream that drops
twice within 5s of connecting reconnects on backoff, never in a hot loop. Plain shells
never touch the plugin catalog; only agent launch/restore does, and a failed
`registerRoots` during prepare is a warning, not a launch failure.

**Host subscriptions** (`src-tauri/src/reconnect.rs`). Every long-lived desktop bridge
(agent events, fanouts, automations, controller, computer activity) runs under
`spawn_supervised`: exponential backoff with jitter (500ms→30s), reset only after a session
stayed up 10s, warnings only on the first failure / a changed error / the recovery. Call
`link.connected()` after `set_read_timeout(None)` once the subscribe handshake succeeds. Do
not add a bridge with its own fixed-interval retry loop — each retry may spawn a server.

Ordinary React unmount calls generation-tokenized `TerminalManager.park`: it marks the view
invisible but preserves the xterm instance, warm WebGL renderer, parser state, output stream, and
queued output. Remount reparents that same widget without detach, reset, replay, or forced
refresh unless its hidden renderer was LRU-evicted. A stale cleanup token cannot park a widget
already moved to a newer host. Closing the tab still calls `dispose`, which detaches, destroys
xterm, and kills the PTY.

**Keystroke input is ordered, fire-and-forget, and pipelined:** every xterm `onData` path uses
`writeWhenReady`. Input arriving before the current attach/spawn succeeds stays in a bounded
byte/message queue and flushes once, in order, only for the current connection generation.
Overflow is surfaced, never silently dropped. Once ready, sync `pty_write` invocations enqueue
in call order onto `pragma-client`'s dedicated bounded writer thread. That thread owns its daemon
connection, caps binary `write_input_frame` frames, and does not consume a frame or decrement
queue accounting until that exact frame is accepted. A socket failure retries the same bytes
with bounded exponential backoff before later bytes can advance. There is no per-keystroke JSON
request or daemon response. `resize`/`kill` use the separate pooled request connections.

Terminal focus is separate from fit and visibility. Only the active terminal in the focused
pane receives `TerminalManager.focus`, scheduled after React reveals/reparents its DOM. Hidden
tabs and active terminals in unfocused split panes must never receive focus; unrelated rerenders
must not steal focus from find/replace, rename fields, dialogs, or editors.

**Native OS text-editing chords** (macOS Cmd+Backspace/Left/Right,
Option+Left/Right/Backspace; Linux Ctrl+Left/Right/Backspace/Delete) are translated to
readline control characters by `nativeEditingSequence` in `lib/native-editing.ts` inside
xterm's `attachCustomKeyEventHandler`, checked **before** configured Pragma shortcuts.
Shift-modified variants are left alone so xterm's shift-selection keeps working.

**Shift+Enter is rewritten to ESC+CR** in the same handler so TUI REPLs (Claude Code,
opencode, Codex) insert a soft newline instead of submitting.

Terminal grids are capped at 240×90 cells (`MAX_TERMINAL_COLS` / `MAX_TERMINAL_ROWS`)
before both xterm and PTY resize — fullscreen TUIs redraw the entire grid per
interaction, so unbounded sizes regress latency.

**Wheel reports are renderer-response-paced** while a TUI has mouse tracking on. Every wheel
event reaches xterm, but xterm emits at most **one** report per event however far it scrolled,
so the manager sets xterm's sensitivity to `TUI_REPORT_SENSITIVITY` (every non-zero event emits)
and counts the distance itself with the same sensitivity/trackpad damping as local scrollback,
repeating the report once per whole line. Letting xterm count (sensitivity 1) made a TUI scroll
at roughly a third of the shell's speed. The first batch is sent immediately; later reports wait
until response bytes finish parsing and `terminal.onRender` confirms WebGL painted the next
frame, then leave as one write. The write callback alone is not backpressure: it fires before
rendering. The queue is capped at `TUI_WHEEL_PENDING_REPORTS` (about a screen) so macOS
trackpad momentum cannot outrun a TUI that redraws per report; a cap of 4 visibly threw away
most of a swipe. A 250ms watchdog applies only when the prior report produces no output; a
separate short render watchdog covers a missing `onRender`. Pacing applies **only when
`terminal.modes.mouseTrackingMode !== "none"`**. A new gesture after
`MOUSE_WHEEL_GESTURE_QUIET_MS` recovers from a prior report that produced no output.

**The scrollbar is hidden while a TUI owns the viewport** (alternate screen or mouse tracking),
checked on `onWriteParsed` since xterm has no mode-change event. The wheel already goes to the
program then, so the scrollbar only led into stale pre-TUI history that rendered as garbage under
a program redrawing in place. For the same reason Cmd+K (`clear`) writes ED3 (drop scrollback)
instead of calling `terminal.clear()`, which would blank the program's screen.

**Drops onto a terminal paste paths**, like Terminal.app. Listeners run in the capture phase so
WebKit's default drop into xterm's textarea never runs. The webview never exposes a dropped file's
real path (`dragDropEnabled` is off for tab dragging), and a remote PTY could not open it anyway,
so `src/lib/terminal-drop.ts` sends the bytes through `save_dropped_file` → `FsRequest::SaveDroppedFile`
to the PTY's host, which writes them to an owner-only `<temp>/pragma-dropped-files/<uuid>/` and
returns the absolute path; the path is shell-quoted (backslash-escaped POSIX, single-quoted
PowerShell, double-quoted `cmd.exe`) and pasted with bracketed paste. Native-Windows quoting is
resolved from the actual configured `terminal.shell` (`nativeShellQuoteStyle` in
`lib/shell-profile.ts`), not assumed to be PowerShell — `cmd.exe` cannot parse a PowerShell
single-quoted string, and would split a quoted path with a space apart. File-tree drags paste
absolute worktree paths; text drops paste verbatim. Size limit:
`terminalDefaults.maxDroppedFileBytes`. A WSL tab still gets a Windows path until host-level WSL
exists. Dropped-file directories are swept once at `pragma-server` startup and hourly after that
(`start_dropped_files_sweeper`), removing any older than `terminalDefaults.droppedFilesMaxAgeMs` —
otherwise repeated drops would retain copies, and disk space, indefinitely.

**Terminal font:** Nerd Font-first stack (`JetBrainsMonoNL Nerd Font`, …) at **fontSize
14 / lineHeight 1.0**. 14px is required — at 13px macOS WebKit rounds the cell to 15px
and half-block glyphs get a 1px seam. See `TERMINAL_FONT_FAMILY`, `TERMINAL_FONT_SIZE`,
`TERMINAL_LINE_HEIGHT` in `terminal-manager.ts`.

## Shell-driven tab titles

The daemon parses OSC 0/2 out of the raw PTY stream and emits a `Title` event. The
Tauri proxy forwards it as `PtyEvent::Title`; the non-React `TerminalManager` fans it
out via `onTitle(tabId, listener)`; workspace context dispatches `set-auto-title`.
`Tab.userRenamed` is the single guard: once set (via `rename-tab` action + `rename_tab`
Tauri command, which sets `user_renamed = 1` server-side), the title is permanently
locked against future shell pushes.

**Agent tabs:** launching an agent tags the tab through the owning daemon (`Tab.agentId`,
`set_tab_agent` RPC adapter, `set-tab-agent` action) — the tab shows the agent's icon, its title seeds
with the agent's display name, and shell OSC titles are ignored entirely. Agent
`session-name` reports arrive on the agent event bridge and dispatch
`set-session-title`, renaming the tab on session create/rename/switch;
`userRenamed` still wins over all of it.

**CLI-driven tab/worktree mutations:** brokered `pragma-cli` commands are executed by
`src-tauri/src/control.rs`, then emit `worktreeChanged` / `tabsChanged` Tauri events.
The host uses the newest desktop connection as controller and retains older live
connections as standbys. Closing either instance must leave a surviving desktop
registered; `desktopConnected` reflects this channel's connections, not running processes.
`workspace-context.tsx` listens for those events and refreshes the selected project's
SQLite snapshot; `tabOpened` also selects the target worktree/tab so CLI-opened tabs are
visible immediately. `tabOpenedBackground` (mobile agent launches) refreshes without
selecting, so a terminal mount cannot race the background agent spawn.

## Window chrome — transparency is macOS-only

`transparent`, `titleBarStyle: "Overlay"`, `hiddenTitle`, and `macOSPrivateApi` live in
`tauri.macos.conf.json`, **not** `tauri.conf.json`. A transparent window only makes sense
where there is something behind it: on macOS that is the `NSVisualEffectView` vibrancy
layer `src-tauri/src/window_chrome.rs` installs. On Windows and Linux there is nothing,
and the compositor's own chrome (the DWM title bar, a GTK client-side header bar) renders
see-through instead of solid — the bug that put these flags in a separate file.

Two rules follow:

- **Fullscreen is opaque.** `main.tsx` removes `.vibrancy` while the macOS window is
  fullscreen and restores it on exit. The native effect may remain installed behind the
  webview; opaque root surfaces prevent it from showing without rebuilding native chrome.

- **Tauri's config merge replaces arrays, it does not merge them** (`json_patch::merge`).
  `app.windows` is an array, so `tauri.macos.conf.json` carries the _whole_ window object,
  not just the macOS keys. Change one, change both.
- **Don't put an `app.windows` array in `tauri.dev.conf.json`.** It is applied via
  `--config` _after_ the platform file, so it would replace the array again and put
  transparency back on every platform. The dev build differs only by product name, and
  `window_chrome::apply` titles the window from `package_info().name` for exactly that
  reason.

## Drag-and-drop

**HTML5 drag-and-drop requires `"dragDropEnabled": false`** on the window in
`tauri.conf.json`. It defaults to `true`, which makes Tauri capture OS drag/drop at the
native level, preventing in-page drag events from firing. WebKit withholds `dataTransfer`
payloads until the `drop` event, so the dragged tab id is tracked in shared React state
(`components/tabs/tab-drag-context.tsx`).

## Native browser webviews (BrowserView)

Native browser webviews float **above** all HTML. The shared `isDragging` signal hides
native overlays for the duration of a drag so drop zones underneath become reachable;
drop-zone geometry lives in `components/tabs/tab-drag.ts`.

Address-bar text is normalized by `browser::parse_url`: schemeless public hosts default
to HTTPS, while localhost, `.localhost`, loopback IPs, and unspecified IPs default to HTTP
so ordinary local dev servers load without requiring users to type the scheme. Navigation
uses an evaluated, JSON-serialized `window.location.assign`, not `Webview::navigate`:
Tauri's runtime only queues the latter and swallows any subsequent `load_url` failure.
Wry exposes page-load start/finish but no cross-platform failure callback, so
`BrowserView` treats a load that never finishes within `BROWSER_LOAD_TIMEOUT_MS` as failed,
hides the native surface, and shows retry UI. An immediate IPC failure uses the same screen.
WKWebView can report a failed navigation as finished while rendering an empty white document;
the native finish hook probes for an empty title/body/DOM and reports that as failed too.

Any HTML overlay that opens over a browser pane (dropdown, popover) would be clipped by
the native webview, so shadcn `DropdownMenu`/`Popover` roots register with
`lib/native-overlay.ts` while open; `BrowserView` steps its webview aside whenever
`useNativeOverlaySuppressed()` is true. For a menu/popover, `BrowserView` first captures
a still (`browser_snapshot` → PNG data URL via `xcap`) and paints it in the placeholder
so the pane looks unchanged behind the overlay. New floating UI using those two
primitives gets this for free; anything else that must paint above a browser must wrap
its open window in `useSuppressNativeOverlayWhile(open)`. The file-tree context menu
also registers via `useSuppressNativeOverlayWhile(open)`.

### Design mode

The paintbrush toggle in the browser toolbar turns on an **in-page** element picker:
hovering animates a highlight box onto the element nearest the cursor, clicking it opens
a pill input, and "+" stages the typed prompt. Because the page is a native webview,
none of that can be React — it is `DESIGN_SCRIPT` in `browser.rs`, injected alongside
`focus_script()` into every browser page and inert until `browser_design_set` flips
`window.__pragmaDesign.setEnabled(...)`. The flag is mirrored into the page's
`sessionStorage` so design mode survives reloads and same-origin routing; `use-design-mode.ts`
re-asserts it on every `tab.url` change for the cross-origin case.

The overlay can't read Pragma's Tailwind variables (it lives in the user's page), so
`readDesignPalette` resolves `--primary`/`--popover`/`--ring`/… off the app document and
`browser_design_set` forwards them; the script re-declares them as `--pragma-*` on its
shadow host. `useDesignPalette` re-pushes on light/dark and theme-override changes, so
never hard-code overlay colors — add the token to `DesignPalette` instead.

Staged changes come back the same way focus/find pings do — a cancelled navigation to
`pragma-design://stage/<base64url>?token=<capability>` that `on_navigation` decodes and
re-emits as `browser-design-stage`. Rust generates a fresh per-tab capability whenever
design mode is enabled, keeps the expected value in native memory, injects it only into
the overlay closure, and rejects staging unless the presented token matches while that
native session remains active. Disable, full document navigation, and tab close clear the
capability; the existing URL-change re-assertion enables the new document with a fresh
one. Never reuse or expose the persistent gateway bearer token for this page-local flow.
The toolbar count badge (`DesignModePopover`) lists staged changes and
hands the lot to a **background** agent session (`createTab` + `startBackgroundAgentSession`,
the agent-board path) so launching an agent never steals focus from the page. The toggle is
promoted to the toolbar only for loopback URLs with an explicit port (`isLocalPortUrl` in
`lib/design-mode.ts`) and lives in the overflow menu otherwise; `buildDesignPrompt` in the
same file renders the origin/port, each element's HTML and route, and the user's own words.

## Split / tab-bar model

One `splitRootByWorktree` layout per worktree. Tabs inside a real split are "split
members"; all others are "normal" top-bar tabs. `TerminalTabs` shows normal tabs plus a
single **parent tab** for the whole split (named after its top-left pane). Splitting
pulls only the **active** tab into the new group. Dropping a tab on a pane's **content**
always splits (four quadrant zones via `dropTargetAt`); dropping on a pane's **tab bar**
stacks it into that pane. Each `PaneBar` has its own "+" that creates a tab inside that
pane; the top strip's "+" and `⌘T`/`⌘B` always add normal top-level tabs. That pane "+"
menu also carries **Open agent**, a submenu of the configured agents (`useAgentsList`),
each launched into a fresh terminal tab of that pane — which is why `createTabInPane`
returns the created `Tab`, not `void`.

**Renaming works the same everywhere a tab is shown**: double-click the title or
right-click → **Rename**, on a normal top-bar tab, on the split **parent** tab, and on
every `PaneBar` tab. The state lives in `components/tabs/use-tab-rename.ts` and the field
in `TabRenameInput` — one hook instance per strip, never a second implementation. Starting
a rename from a menu must use `startRenameFromMenu`: Radix keeps focus trapped inside the
open menu, so an input mounted straight from `onSelect` is blurred the moment it focuses
itself and the blur commits the unchanged title.

**Split layouts persist in SQLite** (`splits` table, v4 migration — one row per
worktree, cascade-deleted with the worktree). The layout is an opaque JSON blob
(`SplitLayoutNode`) stored/returned verbatim by Rust via `list_splits` /
`set_split_layout` / `clear_split_layout`. An effect in `workspace-context.tsx` persists
on every change: only real splits (`root.kind === "split"`) are written; single-pane
worktrees clear their row. `rootsForTabs` must **not** drop roots for worktrees outside
the loaded project's tab snapshot — that loses splits on project switch. Restored node
ids pass through `reserveSplitNodeIds` so the counter never collides.

## Files & Changes right sidebar + editor/diff tabs

Right sidebar lives in `components/right-sidebar/`; cosmetic state (collapsed / subtab
/ width) persists to **localStorage**, not SQLite. Two subtabs:

**Files** — lazy `FileTree`, inline create + inline rename. Right-click → **Rename**
replaces the row label with `<RenameEntryInput>` (pre-fills current name, selects
basename). `commitRename` calls `renameFile(worktreeId, from, to)` then bumps the
parent's nonce. On the backend, `fs::rename_file` resolves both paths through
`resolve_in_worktree`, refuses to overwrite an existing destination, uses
`std::fs::rename` (atomic on same FS, works for files and directories).

**Selection + delete:** single click selects (`selectedFile`, rendered with
`outline outline-1 outline-cyan-400/60`). Right-click → **Delete** (red), or press
**⌘+Backspace** (macOS) / **Ctrl+Delete** (Linux) — registered as `deleteFile` in
`packages/constants/schema.json` + the Rust `keybindings::default_config`. `deleteFile`
is skipped when focus is in a text-editing context (`isTextEditingContext` in
`lib/native-editing.ts`). The worktree is a git checkout so **delete has no
confirmation** — `git checkout -- <path>` / `git clean -fd` is the recovery path.
`fs::delete_file` refuses to recurse into non-empty directories.

**Changes** — three git lists (Staged / Unstaged / Committed). Changes polls
`worktree_changes` every 2s while mounted (and on window focus), updating in place
without re-flashing the loading state. **Clicking any file opens one unified diff**
(`DiffSide::Worktree` = base merge-base → working tree). `ChangeGroup` is generic over
per-row `fileActions` and per-header `headerActions`. Staging is reversible
(no confirmation); discard is irreversible (confirmation `AlertDialog`). Committed
changes use the Pragma parent branch as their baseline, falling back to the Git upstream
or matching remote branch for main/parentless worktrees.

Once a child worktree has no staged/unstaged changes, commit controls are replaced by
lifecycle actions: committed changes show compact remote sync with ahead/behind counts;
a no-change child shows `WorktreeDeleteDialog`. Sync pulls first, auto-aborts conflicts,
then pushes. The left sidebar loads `worktrees_merged_status` for the merge glyph, then uses a
30-second visible-only fallback poll for ref-only/external git changes. Standard child
file changes are parsed from the existing ref-counted main-root watch
(`.pragma/worktrees/<id>/…`) and refresh only the affected child, with burst debounce and
no overlapping request; never open one recursive watcher per worktree.

**Editor/diff tabs** — `editor` (CodeMirror 6, save on ⌘/Ctrl-S, **no autosave**) and
`diff` (read-only `@codemirror/merge`) as `TabKind`s, opened via `openFileTab` /
`openDiffTab` (deduplicated). Both views are syntax-highlighted via
`loadLanguageExtension` (`components/editor/codemirror-language.ts`) and the shared dark
`pragmaHighlightStyle` / `pragmaSyntaxHighlighting` in `codemirror-theme.ts`. Editor
dirty state is ephemeral in `state/editor-dirty-store.ts` (never in the reducer, never
persisted); closing a dirty editor routes through `ConfirmCloseProvider`. The shared
load/save/dirty/⌘-S lifecycle lives in `components/editor/use-editor-file.tsx`.
`vite.config.ts` must dedupe `@codemirror/state`: CodeMirror validates extensions with
`instanceof`, and separate direct / transitive copies crash optimized builds. Do not alias
the package to its physical `dist` file; that bypasses package-aware dynamic language loading.

**Inline AI edit** — ⌘/Ctrl+K in any CodeMirror surface (plain editor tabs and the
markdown Raw mode) opens a design-mode-style pill under the highlighted lines; the
answer lands in the buffer as a red/green diff with an accept/reject bar above each
hunk. Pieces:
`lib/inline-edit.ts` (pure: apply the model's exact-text replacements, build the preview
document and its hunk offsets from `@codemirror/merge`'s `Chunk`, resolve one hunk),
`components/editor/inline-edit-extension.ts` (session `StateField`, decorations, the
keymap), `use-inline-edit.tsx` (controller + portals), `InlineEditPrompt.tsx` /
`InlineEditHunkBar.tsx`. Rules that are easy to break:

- **The buffer is the source of truth, not the file.** The request carries the live
  (often unsaved) document and the model gets **read-only** tools (`read`, `grep`,
  `find`, `ls`) so it can search the repo but cannot write it — see
  `INLINE_EDIT_TOOLS` in `@pragma-sh/ai-helpers`. Nothing reaches disk until the user
  accepts a hunk and saves.
- **Local worktrees only (for now).** `ai_inline_edit` (and the other worktree-scoped
  AI commands) spawn `pragma-ai` on the desktop client with a local `--cwd`. Remote
  SSH paths must not be passed through — they would fail or inspect an unrelated local
  checkout. The Rust command refuses remote hosts; the editor also skips opening the
  pill when `remoteWorktrees[worktreeId]` is true. Host-routed AI is future work.
- **While reviewing, the document holds both sides**, so ⌘/Ctrl-S is intercepted and
  refuses with a toast until every hunk is resolved.
- **Hunk offsets are only valid against the document they were computed from.** Resolving
  one hunk shifts the rest; the `StateField` maps them through `tr.changes` — never cache
  them outside it.
- The keyboard scheme is the primary interface (buttons mirror it): Enter submits,
  Esc backs out (rejecting everything left in a review), Abort (while running) drops
  the in-flight request and restores the editable pill, ⌘/Ctrl+Enter and
  ⌘/Ctrl+Backspace accept/reject the focused hunk, adding Shift widens either to all
  hunks, and Alt+↑/↓ walks between them. The prompt UI mirrors the browser design-mode
  pill (rounded input + circular action button; pulse + stop while loading).
- Block widgets are React portals over the shared `components/editor/portal-widget.ts`
  (also used by `MergeDiff`'s review comments): identity is the widget `key`, so a
  redraw reuses the DOM and the prompt box keeps what the user typed.

**Markdown tabs** — `editor` tabs whose file is markdown (`isMarkdownPath`: `.md` /
`.markdown` / `.mdown`, **not** `.mdx` — JSX would be mangled) render
`components/editor/MarkdownView.tsx` instead of `EditorView` (dispatch in
`SplitHost`'s `PANE_CONTENT_RENDERERS`; the `TabKind` stays `editor`). A top-right
toggle switches WYSIWYG (TipTap + `tiptap-markdown` for GFM I/O, table kit, task
lists, `MarkdownToolbar.tsx`) and Raw (the standard CodeMirror surface). Both modes
share the same file lifecycle; unsaved edits survive the mode switch via
`currentDocRef`. ⌘/Ctrl+K in WYSIWYG switches to Raw, carries the selected text into
CodeMirror, and opens the shared inline AI edit prompt there so review hunks retain the
standard CodeMirror diff workflow. The `getMarkdown` TipTap helper is shared with the PR body editor
in `components/editor/tiptap-markdown.ts`.

**Scratchpad tabs** — agent-authored MDX lives under each worktree's local,
Git-excluded `.pragma/scratchpads/` directory and opens as dedicated `scratchpad`
`TabKind`. Only `pragma-cli scratchpad create --title <title> <file.mdx>` creates one:
broker validates current registered agent tab, adds required JSON-in-YAML frontmatter,
writes through owning host, and opens tab. Frontend rejects MDX without that frontmatter.
`ScratchpadView` has two modes: Editor rich-edits ordinary Markdown and renders MDX React
components as live, lossless TipTap atom node views; Raw reuses CodeMirror + inline AI.
A JSX flow element whose children can be edited is **not** atomized:
`preprocessMdxForTiptap` emits a `pragma-mdx-container` (`MdxJsxContainer`, a non-atom
`block+` node) carrying the open/close tags as attributes, and the children parse as
ordinary editable document content framed by tag chips (`nestedMarkdownRegion` in
`mdx-hybrid.tsx` decides; the children travel as pre-rendered HTML in `data-content`,
decoded by the node's `parse.updateDOM` hook). Serialization writes the tags back around
the children, so the source stays lossless. **Rewriting is recursive, and the depth rule
is the whole point:** a plain HTML tag renders nothing of its own and supplies no React
context, so it always becomes a container and each child is rewritten in turn — a
container, or its own atom — which is what keeps `<article><section><div>` markdown
editable three levels down instead of freezing the region into one iframe. A _component_
(capitalized name, or a member expression) only renders correctly as a whole, so it stays
an opaque live-preview atom unless its children are pure markdown. Rewriting also descends
through `blockquote`/`list`/`listItem`, so an `<aside>` inside one list item no longer
atomizes the entire list. Markdown that is inline JSX (`<div>text</div>` on one line,
`Before <Badge>x</Badge> after`) is a _text_-level element whose children MDX does not
parse as markdown; its enclosing block stays an atom, deliberately. Container children are
rendered to HTML with remark-rehype (`allowDangerousHtml`, so nested container/atom markup
survives) plus a task-list rewrite into `data-type="taskList"`/`"taskItem"` — without it a
nested `- [x]` loses its checkbox on the way in.
Rendered components compile with `@mdx-js/mdx` and `esbuild-wasm` into auto-sized,
opaque-origin `sandbox="allow-scripts"` iframes inside the editable document.
Local relative/package imports resolve before HTTPS/esm.sh fallback. Imported JSX
components and document root render under error boundaries. Range comments persist in
sibling JSON and submit as one prompt to attached agent; missing attachment opens
same-worktree agent-tab picker. Renderer bridge requests are token-scoped and can only
prompt same-worktree tabs or read same-worktree status. Public scratchpad APIs/components
live in `@pragma-sh/scratchpad`; heavy compiler/runtime code lazy-loads only when an Editor
document contains MDX regions.

Scratchpad tabs stay mounted when another tab in the same pane is selected. Built-in
question, diff decision, and uncontrolled text input state is persisted on this device via
the token-scoped frame bridge, keyed by worktree, file, and MDX block identity. Frames
remain opaque-origin and never access localStorage directly. Editing a component's source
changes its block identity; custom controlled state remains the author's responsibility.

**Scratchpad exports** use the toolbar's **Export HTML** action in either mode. The
live buffer is compiled with the existing `esbuild-wasm` pipeline (automatic JSX for
imported TSX/JSX), with static media
and literal whiteboard embeds inlined. `@pragma-sh/scratchpad-viewer` supplies the
prebundled standalone runtime and HTML builder; its shared `frame-runtime.tsx` is also
used by desktop previews. Exports have no host bridge, stub SDK host calls, and disable
only built-in send/decision buttons while keeping local controls active. Every export
carries a Created with Pragma watermark. `scratchpads::ExportHtml` writes a uniquely named file on the owning host to
`constants.scratchpads.exportsDirectory`, under the already git-excluded scratchpad
directory. The desktop opens the local exports folder; SSH exports remain on their host.

**A file-backed tab re-reads in place, never by remounting.** `useEditorFileLoader` owns
this for every editor surface (plain, Markdown, scratchpad). Its `load()` — initial mount
and the error-retry button — passes through `{ kind: "loading" }`, which tears the surface
down; a _refresh_ (worktree watch event for the open path, or the window regaining focus)
must not, because remounting a scratchpad discards TipTap state and rebuilds every MDX
iframe. Refreshes therefore patch the `ready` state in place, no-op when the bytes match
what is already loaded (so the tab's own save doesn't bounce off its own watch event), and
swallow read errors so an atomic replace caught mid-flight can't replace good content with
an error screen. A dirty tab is never overwritten: the loader raises `externalChange`
instead, and `ScratchpadView` renders a "Changed on disk — reload" button that calls
`reloadFromDisk()`. The window-focus re-read is deliberate redundancy — the watch is a
live subscription that a dropped socket, a sleeping machine, or an unmounted tab can miss,
and a buffer that only a tab close fixes is worse than one extra read. The sidebar's
Scratchpads section watches the same events for `.pragma/scratchpads/` so an agent creating
a scratchpad shows up in the sidebar without waiting on unrelated tab churn. It listens on
the **main** worktree's watch, matching `.pragma/worktrees/<child>/.pragma/scratchpads/`, so
every row shares one recursive OS watcher instead of opening one each.

Dirty documents and their exact saved baselines survive ordinary pane unmounts; only a
confirmed tab close disposes them. Scratchpad TipTap updates mark dirty only while focused,
because MDX extensions can emit doc-changing normalization transactions during initial mount.

**A scratchpad frame never restates a color.** The sandbox has its own document, so it
sees neither Tailwind nor `index.css`. `lib/scratchpad-theme.ts` reads the computed value
of every `THEME_TOKENS` variable (plus the radius/font/shadow support variables) off the
live `<html>` element and hands the frame one `:root` block in a
`<style id="pragma-scratchpad-theme">`, so `.pragma/theme.json` overrides apply inside
components for free. Theme edits (`THEME_CHANGED_EVENT`) and root class changes rewrite
that block through a `theme` bridge message rather than rebuilding the bundle — a rebuild
would discard the component state the scratchpad is holding. Never hard-code a hex value
in the preview document or in `@pragma-sh/scratchpad`.

Vite must allow CORS from the literal `null` origin in development: sandboxing removes
the iframe's origin, while `scratchpad-frame-runtime.tsx?worker&url` remains a Vite module
graph until production bundling. Keep that exception alongside Vite's restricted localhost
origin matcher; never replace it with unrestricted `cors: true` or weaken the iframe with
`allow-same-origin`. That runtime and its prebuilt `packages/scratchpad/dist` and
`packages/scratchpad-viewer/dist` dependencies
are also excluded from `@vitejs/plugin-react`: React Refresh expects the app's preamble
and crashes when its injected HMR code runs in the isolated frame; Vite's standard
TSX/JavaScript transforms are sufficient there. The frame bootstrap still defines
no-op `$RefreshReg$` / `$RefreshSig$` hooks because Vite's optimized development build of
`react-dom/client` contains signature calls even though the frame itself does not use HMR.

**Whiteboard tabs** — worktree-scoped Excalidraw scenes are host-owned, not files in the
checkout. `WhiteboardView` lazy-loads `@excalidraw/excalidraw`, serializes complete scene
JSON, and debounces optimistic writes through typed Tauri adapters. Sidebar and new-tab
menus create/open deduplicated `whiteboard` tabs. Scratchpad `<Whiteboard id="…" />` embeds
a host-rendered PNG through the token-scoped frame bridge and rejects cross-worktree ids;
unchanged version polls do not rerender, while theme changes request the matching Excalidraw
export palette. Clicking the preview opens the same board in its deduplicated interactive tab.
Native PNG output comes from `pragma-core`, never canvas APIs in the webview.
Three invariants are load-bearing: tab dedupe holds one `Db` lock across the lookup and
the insert, so concurrent opens of one board cannot both insert; a save that loses the
optimistic version race re-reads the head version and retries on top of it, because
resending the stale `expectedVersion` would stall every later save; and deleting a
worktree fails rather than logs when the `DeleteForWorktree` RPC fails, since nothing
garbage-collects host-side scenes and the checkout removal it follows is idempotent.

**The crate builds no `cdylib`, and cannot.** `pragma-core` reaches whiteboard rendering
through `excalidraw-image` -> `deno_core` -> `v8`, and v8's prebuilt objects carry TLS
relocations a Linux shared object may not have: linking one dies with
`relocation R_X86_64_TPOFF32 against v8::internal::g_current_isolate_ cannot be used with
-shared`. macOS links it happily, so this only ever shows up in Linux CI — as a
`cargo test --workspace` failure, since cargo builds every declared crate-type of the lib.
The `cdylib` in the Tauri template exists for Tauri's mobile targets, which Pragma does
not ship (the phone client is `apps/pragma-go`), so `crate-type` is `["staticlib",
"rlib"]` and `main.rs` links the rlib. Do not add `cdylib` back without first getting v8
out of this crate's dependency graph.

**PDF tabs** — `editor` tabs whose file is a `.pdf` (`isPdfPath`) render
`components/pdf/PdfView.tsx` instead of `EditorView` (same `PANE_CONTENT_RENDERERS`
dispatch; the `TabKind` stays `editor`). It is a **viewer**, not an editor: no dirty
state, no save, no `use-editor-file` lifecycle. Rendering is EmbedPDF's headless React
plugins (`@embedpdf/plugin-{viewport,scroll,render,zoom,selection,interaction-manager,
document-manager}`) styled with Tailwind here — `PdfDocument` wires the plugin stack,
`PdfPage` composes one page, `PdfToolbar` / `PdfZoomControls` / `PdfPageControls` are the
chrome, `use-pdf-zoom-shortcuts` binds ⌘/Ctrl `+` `-` `0` `9`. Two things are load-bearing:

- **The pdfium wasm is bundled, never fetched, and its URL must be absolute.**
  `pdf-engine.ts` imports it as `@embedpdf/pdfium/pdfium.wasm?url` and passes
  `fontFallback: null`; EmbedPDF's default is a jsDelivr URL plus CDN font packs, which a
  desktop app must not depend on. Vite hands back a **root-relative** path, and the engine
  runs in a worker created from a `blob:` URL where that path has no base — WebKit fails it
  with `TypeError: URL is not valid or contains user credentials.` EmbedPDF swallows the
  error, so the only symptom is a document stuck on "opening" forever. `absoluteWasmUrl()`
  resolves it against `location.href`; `pdf-engine.test.ts` pins that. That module also
  refcounts one shared engine across every open PDF tab — it is a worker plus a
  multi-megabyte module, so per-tab engines are not an option.
- **The bytes arrive in chunks.** `read_file` refuses binary content outright, so
  `use-pdf-file.ts` walks `readFileChunk` until the host reports `eof` (see
  `constants.files`). This is also why a remote SSH project's PDFs work unchanged.

**Media tabs** — `editor` tabs whose file is a raster image, video, or audio clip
(`isMediaPath` in `components/media/media-path.ts`) render `components/media/MediaView.tsx`
instead of `EditorView` (same `PANE_CONTENT_RENDERERS` dispatch; the `TabKind` stays
`editor`). **SVG stays in the code editor** so the source remains editable. The viewer is
read-only: images and videos fit the pane (capped at native size so small media stays
centered), with wheel / toolbar / ⌘± zoom and drag-to-pan; audio uses `AudioPlayer`
(themed play/seek/volume over a hidden `<audio>`, plus a file-type icon well). Bytes load
through the shared chunked reader in `lib/binary-file.ts` (`useBinaryFile` — also what PDF
uses) and are served to `<img>` / `<video>` / `<audio>` as a revoked-on-unmount blob URL.

A pane renders **only its active tab**, so switching tabs unmounts the viewer outright.
Both caches exist for that reason and neither is an optimization to "clean up": the engine
survives zero references for `ENGINE_IDLE_MS` and `lib/binary-file.ts` keeps the last few
files' bytes, or every switch back would re-start the wasm worker and re-read the whole
file. The byte cache hands out `buffer.slice(0)` because the engine may transfer the buffer
to its worker and detach it; a reload (retry, or the file changing on disk) drops the entry.

**Icons:** vscode-icons render offline via `lib/file-icons.ts` (`addCollection` once —
never let `@iconify/react` fetch over the network). Launcher brand icons come from a
curated subset (`lib/brand-icons.json`, registered by `lib/brand-icons.ts`, imported
once in `main.tsx`) — never add the full multi-MB `@iconify-json/{lucide,simple-icons}`
packages; when you add a `brandIcon` to `values.json`, add that icon's body to
`brand-icons.json` too.

**All filesystem + git work is worktree-scoped:** every `fs.rs` / `git.rs` command that
reads or writes a worktree entry takes a `worktreeId` + relative path; `resolve_in_worktree`
rejects `..`/absolute/symlink escapes — **no absolute path ever crosses IPC for a
worktree-relative operation.** Two `fs.rs` commands are deliberate, narrow exceptions to
that, not violations of it, because their whole job is to hand back a real host path:
`HomeDir` (a client anchoring user-scoped files like `~/.pragma/theme.json` cannot know a
remote host's home directory any other way) and `save_dropped_file` (see "Drops onto a
terminal paste paths" above — the path is meant to be visible, typed at the shell prompt,
so hiding it from the IPC response would not reduce what the renderer ends up displaying).
Neither accepts an absolute path as input, and `resolve_in_worktree` still rejects one if
either result were ever fed back into a worktree-scoped command.

**⌘+End** (mac) / **Ctrl+End** (linux) is registered as `scrollTerminalBottom` and
scrolls the active terminal to the live cursor row.

**Escape closes any open modal:** radix `Dialog`/`AlertDialog` dismiss on Escape
natively; hand-rolled dialogs use the `useEscapeToClose` hook.

## Fanout comparison

A fanout's attempts are shown in `components/fanout/FanoutComparison.tsx`, which
**replaces** the centre workspace and the right sidebar rather than overlaying
them — native browser webviews float above HTML, so an overlay would be clipped.

- **One shared column model.** `widths` in the comparison drives the sticky
  header and every section row. Independent `ResizablePanelGroup`s per row drift
  apart the moment a row collapses, so there is deliberately only one. Columns
  divide the viewport width evenly on mount (measured via a `ResizeObserver`),
  so every section spans the full tab; manual drags are preserved across
  resizes.
- **Sessions are real terminals.** Each cell mounts the ordinary `TerminalView`
  for the attempt's tab: input, scroll, resize, and status behave as anywhere
  else. Collapsing the section unmounts the host, which parks the terminal
  through `TerminalManager` and releases its renderer — it never kills the PTY.
- **Diffs are lazy, pinned to the base commit, and expanded by default.** A file
  row mounts its cells on mount; every diff is `fanout.baseCommit → attempt
working tree` (`base_file_diff`), so uncommitted attempt work shows and the
  comparison survives the parent advancing. Each cell renders a
  `UnifiedDiff` — a single-column, changed-lines-only view (deletions red,
  insertions green, no unchanged context) rather than a side-by-side old/new
  `MergeDiff`.
- **Scratchpads pair by exact path, then by normalized title** (`lib/fanout.ts`);
  an unmatched document keeps its own row with empty cells.

Fanout state itself is host-owned: `state/fanouts-context.tsx` reads
`list_fanouts` once and then follows the `pragma:fanouts` bridge. The sidebar
renders an explicit group row per fanout (`components/sidebar/FanoutGroup.tsx`)
and hides its attempts from the ordinary tree — `parentId` alone cannot tell an
attempt from a hand-made nested worktree. Clicking an attempt restores its
host-owned agent tab into the desktop database under the original session id
when that projection is missing, then activates it; creating a replacement tab
would open an empty shell beside the running agent. Child status dots use the
tab's runtime status, with durable fanout state only seeding active
`running`/`attention`; otherwise a viewed `done` dot could never clear because
the fanout member remains completed.

## Toasts

`sonner` (`@/components/ui/sonner.tsx` + `<Toaster />` mounted once in `main.tsx`).
Trigger via `toast.success(…)` from action handlers — never from inside the reducer.
Clipboard reads/writes go through `navigator.clipboard` with a try/catch surfacing
errors via `toast.error(…)`.

## Project icons

The project switcher paints one glyph per project, resolved in this order:

1. `project.iconEmoji` — the emoji the user picked from the project's context
   menu ("Set icon…"). It is a column on the `projects` row (v17 migration),
   written by the `set_project_icon` command; blank input clears it.
2. A favicon found in the checkout — `icons.rs` probes a fixed list of
   directories and names and returns the bytes, which the switcher paints as a
   `currentColor` CSS mask so it stays legible selected or not.
3. The project name's leading initial.

**The emoji list is Unicode's, not ours.**
`scripts/generate-emoji-catalog.ts` compiles `emojibase-data` (a devDependency)
into the git-ignored `src/generated/emoji-catalog.ts`: every emoji Unicode
defines, with its CLDR label and keyword tags, minus the component group
(skin-tone modifiers, regional indicators) that never stands alone. Run
`bun run generate` after bumping the dependency; `pretypecheck` / `pretest` /
`prebuild` run it for you. `src/lib/emoji-catalog.ts` only reshapes that data
and owns the search.

Two things to know before editing the generator:

- **Developer synonyms go in `EXTRA_TERMS`**, which layers words like "docker"
  onto 🐳 without inventing entries. Keys are matched with U+FE0F stripped,
  because emojibase fully-qualifies emoji-presentation glyphs (its "package" is
  `1f4e6 fe0f`); a key that resolves to nothing fails the build rather than
  silently adding no terms.
- **The catalog is a dynamic import** in `EmojiPicker`, so its ~105 KB lands in
  its own chunk instead of the startup bundle. Importing `emoji-catalog`
  statically from app code would undo that.

## Worktree lifecycle

`CreateWorktreeDialog` collects input and fetches the project main worktree's remote
status before single-worktree creation; when main is behind it offers cancel, create
without pulling, or pull then create. A single-worktree run hands off to
`worktree-creation-context` and closes. A fanout stays open and busy until the host has
provisioned its worktrees/tabs and the desktop has adopted and refreshed them, so every
attempt row can immediately attach to its live agent session.

Both it and `NewAgentSessionDialog` take agent launch options through
`hooks/use-agent-launch-options.ts` + `components/agents/AgentLaunchOptions.tsx`: `/` at
the start of the prompt opens the agent's slash-command picker — rendered through
`MarkdownEditor`'s `caretPopover`, positioned under the caret from TipTap's
`coordsAtPos` — Shift+Tab in the prompt cycles its modes, and the footer dropdown sets the
permission mode. A mode or permission control with fewer than two choices is not shown. The hook resolves the
lists through `resolvePluginAgentOptions` (plugins/agents.ts), whose cache also supplies
the default mode/permission mode when `pluginAgentLaunchArgs` runs for a launch that picked
none. The new-session dialog turns a leading known `/command` into
`AgentModelSelection.slashCommand`; the create-worktree dialog keeps the prompt verbatim
(a failed run restores it as a draft) and sends only the mode and permission mode.
Escape closes an open picker before the dialog (`useEscapeToClose` runs in the capture
phase, so `useEscapeClosesPickerFirst` takes the list of pickers and checks them first).

Every agent prompt has the `@` context picker — `NewAgentSessionDialog`,
`CreateWorktreeDialog` (single and fanout), and `KanbanDraftDialog` — through
`hooks/use-prompt-context.ts` + `components/agents/PromptContextMenu.tsx`
(`promptCaretPopover` picks `@` over `/`). `MarkdownEditor`'s `onCaretTextChange` feeds the
text before the caret, `contextQuery` detects the mention, and every provider from
`plugins/context-providers.ts` (built-ins in `lib/builtin-context-providers.ts` first, then
plugin `contextProviders`) is searched, debounced and aborted when superseded. Picking
inserts `@displayName` via the handle's `replaceBeforeCaret`; on submit `attachContext`
resolves the attached mentions still in the prompt (`hasMention` on the markdown-unescaped
text) and appends them with `formatPromptWithContext`. A prompt that is **stored and shown
again** (a Kanban card, a failed worktree run's draft) goes back into the editor through
`seedPrompt`, which splits the blocks off with `splitPromptContext` and keeps them attached,
so the editor shows only the user's text and a re-save does not re-fetch. Anything that
displays a stored prompt (e.g. `KanbanCard`) shows `splitPromptContext(prompt).prompt`.
Dialog tests share the textarea editor stub and a fake provider from `src/test/prompt-editor.tsx`.

**Suggested drafts are the board's counterpart to the `@` picker.** `plugins/suggested-drafts.ts`
binds `lib/builtin-suggested-drafts.ts` (a draft per open GitHub issue) plus plugin
`suggestedDrafts` providers, and `hooks/use-suggested-drafts.ts` fetches them once per project
against the project's main worktree. `ProjectKanbanWorkspace` renders them as dashed ghost
cards under the real Drafts cards — 20 at a time behind **Load more** — hides any whose branch
already exists, and records a dismissal in `BoardPreferences.dismissedSuggestions`
(`providerKey:draftId`). Picking one opens `KanbanDraftDialog` with a `seed` (branch, prompt,
agent); nothing is persisted until the user saves. The suggestion fetch keys on a value-stable
project/worktree (`lib/stable-context-target.ts`, shared with `use-prompt-context`).

Its **Fan out** mode is the same form with the single agent picker swapped for the
repeatable attempt rows (`components/dialogs/FanoutRows.tsx`): branch name, display
title, and prompt keep their meaning, and there is no attempt-count ceiling. A fanout
**always** branches a fresh coordination parent (`parent.kind: "new"`) from the worktree
the dialog was opened on — the desktop never fans out into a worktree the user is already
working in, so the branch field is always required. The `existing` parent kind stays in
the contract for `pragma-cli fanout create --parent`.

`WorktreeCreationProvider` runs the flow (optional `githubPullBranch`, `createWorktree`,
then the terminal tab or agent session) and exposes its step list. `WorkspaceShell`
swaps `WorktreeCreationScreen` in for the terminal area while it runs — full-frame like
the agent board rather than an overlay, because native browser webviews float above HTML. Steps
are "Syncing base" (only when the user chose to sync), "Creating worktree", and "Running
scripts". The scripts step is appended from the `pragma:worktree-create-stage` Tauri
event, which `create_worktree` emits just before the global and project `setup` commands run
(they run inside that single command, so the frontend cannot otherwise see them); no
event means no setup scripts and no step. A failure keeps the screen up with the message.
Failures before creation offer Dismiss; failures while refreshing or opening an already-created
worktree retain the launch request and offer Retry, which reopens it without creating the branch again.

**Leaving the screen never cancels the run, and a same-row click must still leave it.**
`WorktreeTree` calls the provider's explicit `leaveCreation()` on every row click, because
clicking the worktree that is already selected changes no selection identity — the
`viewedFrom` key effect alone would leave the user stuck on the full-frame screen. The
optimistic pending row is the one row that calls `viewCreation()` instead. At completion
the provider decides foreground vs background from `viewingRef` (which the key effect
keeps live): a background completion must call `startSession` with `focus: false`, which
routes through `startBackgroundAgentSession` (`lib/agent-launch.ts`) — spawning the daemon
PTY directly, since an unmounted tab's `terminalManager.whenConnected` would wait for a
focus that never comes. `WorktreeTargetOptions.worktreePath` carries the new worktree's
path for that path, because `refreshProject` deliberately skips state writes for a project
the user already switched away from — and `createTerminalTab` returns the host-side tab
for a foreign project instead of false-failing.

`Worktree` rows carry a `hidden` boolean (v3 migration). Hidden rows are filtered out of
the sidebar via `buildWorktreeTree(worktrees, { predicate: (w) => !w.hidden })` and
surfaced through a "Show N hidden" toggle. When the user hides the currently-selected
worktree, the reducer falls back to the main worktree (or the first remaining root).

Worktree deletion is optimistic: confirmation closes and local worktree/tab state disappears
before teardown scripts and git removal finish. Failure raises a delayed toast and reloads the
project snapshot instead of naively rolling back, because native deletion may have partially
completed. Every caller uses the shared workspace action; do not reintroduce modal-owned waits.

**Active selection persists across restarts.** The last active project, each
project's last active worktree, and each worktree's active tab are saved in the `settings` table under one opaque JSON
key (`activeSelection`) via `get_active_selection` / `set_active_selection` — Rust
stores the string verbatim (same pattern as split layouts). The mount-time `reload`
rehydrates via `hydrate-selection`; a persist effect writes on every selection change,
gated by `didHydrateRef` and deduped by `lastPersistedRef`.

### Projects without git ("plain" projects)

`Project.isGit` (DB `projects.is_git`, v19; omitted on the wire means `true`) marks a
local folder that is not a git repository root. It still gets a main worktree row — with
an empty `branch` — so tabs, agent sessions and statuses work unchanged; the sidebar labels
it `constants.projects.nonGitRootLabel` ("root"). Read the flag through
`lib/non-git-project.ts` (`projectIsGit`, `worktreeDisplayLabel`), never `=== false` inline.
A folder counts as git only when it is a repository **root whose `HEAD` has a commit**
(`RepoStatus::is_usable`) — an unborn `HEAD` has nothing for `git worktree add` to branch
from. Detection and initialization are the host's `git` RPC (`repoStatus` /
`initRepository` in `pragma-core`), never git run from the Tauri shell.

- **Adding.** `CreateProjectDialog` asks `project_directory_is_git` after the picker; a plain
  folder shows `NonGitFolderWarning` (Initialize / Open another / Continue / Don't show again)
  unless global `other.nonGitProjectWarning` is `false` (Settings → Other). `add_project`
  refuses a plain folder unless `allowNonGit` is passed. Initialize passes `initializeGit`,
  which makes the repository **before** the row is inserted, so a failed init saves nothing
  and a retry is not refused as a duplicate path.
- **Gating.** `useSidebarDialogs.openWorktreeDialog` is the single choke point for worktree
  creation: on a plain project it opens `InitGitDialog` instead and continues into the create
  dialog once git exists. `RightSidebar` swaps Changes and Pull Request for
  `NonGitProjectNotice` and hides Commit & PR; the agent board refuses to start a card.
  The Files pane stays, but its delete asks first (`FileDeleteDialog`): git worktrees delete
  without confirming because git can restore the file, and a plain folder cannot.
- **Promotion is in place.** `init_project_git` runs `git init` plus an empty
  `--no-verify` first commit and `Db::mark_project_git` flips the flag and records the
  branch on the existing main row — ids never change. A commit git refuses (no identity)
  is an **error**, never a logged warning, so nothing is promoted with an unborn `HEAD`.
  `list_projects` also promotes a plain project whose folder gained a `.git` — but only
  once it has a commit, so a bare `git init` in a terminal leaves it plain.
  Remote (SSH) projects are always git.

## Importing another tool's project scripts

A repository that used Superset, Emdash, or Orca already carries the commands Pragma
wants. `src-tauri/src/script_migration.rs` reads those configs through the project host's
`filesystem` RPC (so a remote project migrates the same way) and offers them as a
`.pragma/scripts.json` import. `ScriptMigrationDialog` (mounted in `App.tsx`) probes once
per project selection and shows the prompt with a commit toggle; committing stages the
generated file and commits it as `scripts.migrationCommitMessage`. The commit carries no
`Co-Authored-By` trailer — GitHub resolves that trailer to a user or bot account by
verified email, never to an organization, so a `pragma-sh` credit would render as an
unlinked name.

- **The sources and their paths live in `@pragma-sh/constants`** (`scripts.migrationSources`),
  in detection priority order. A project carrying several configs is offered exactly one —
  the first that yields commands — because the point is one decision, not a queue of them.
- **No offer is made when it would be empty or unwanted**: `.pragma/scripts.json` already
  exists, the config holds no commands, or the user dismissed this project (a
  `script_migration_dismissed:<projectId>` settings row, set by "Don't ask again" and by a
  successful import).
- **Foreign vocabulary is translated, not copied verbatim.** Superset's `cwd` becomes a
  `cd … &&` prefix and its `SUPERSET_*` variables are rewritten to the `PRAGMA_*` ones
  lifecycle scripts actually get; Emdash's `shellSetup` is prefixed onto each command.
- **`orca.yaml` is read as a deliberately small YAML subset** (`setup`/`run`/`teardown`
  keys, scalar, inline `[a, b]`, or block list) rather than by adding a YAML dependency.
  It is best-effort input the user reviews in the prompt before anything is written; do
  not grow it into a general YAML parser.

## Project command palette

`Cmd+P` (macOS) / `Ctrl+P` (Linux) opens
`components/command-palette/CommandPalette.tsx`. It searches only non-hidden worktrees
in selected project. Local worktree/tab/agent rows render immediately; PR discovery and
host filename/code search hydrate independently. Selecting a worktree scopes palette
without navigating; Backspace on empty scoped query clears scope. Agent status rows resolve
their qualified agent id through the plugin catalog and render the agent's plugin icon.
Escape returns from a scoped worktree or editor submenu before closing the palette.
Active run/build commands appear as running-script rows with their worktree. Enter opens
the script tab; Shift+Enter closes that script tab through normal managed-script cleanup.

Open TCP listeners appear in both each worktree row's Ports section and regular palette search.
`open-ports-context.tsx` polls one project-scoped `list_open_ports` command and shares the
snapshot between both surfaces. The host only returns sockets whose PID is the live terminal
shell or one of its descendants; the frontend additionally requires a matching visible,
persisted terminal tab. Enter/click focuses that tab, while palette Shift+Enter closes the tab
through normal PTY cleanup. Never broaden this to host-wide listeners: Pragma internals and
processes not launched from a user terminal tab must stay hidden.

Filename/code search is one bounded `palette_search` Tauri call. Tauri resolves trusted
roots from SQLite and routes them to owning host; `pragma-core::fs` returns only relative
paths, excludes gitignored files, and supports cancellation/deadlines. File rows show the
filename with full path and worktree at right so duplicate names remain distinguishable.
`worktree_mru` is client-local SQLite state,
touched by centralized workspace-selection effect. Cross-worktree file/tab actions use
explicit `activateTabLocation` / `openFileLocation` APIs to avoid stale selection races;
`activateTabLocation` refreshes even the selected project when its target is absent from
memory because host-created fanout worktrees/tabs are adopted asynchronously. Code matches
use ephemeral `editor-location-store.ts` to reveal source line.

Typing `>` enters command mode; `Cmd+Shift+P` / `Ctrl+Shift+P` opens it directly.
Commands reuse existing workspace actions for remote access, server troubleshooting,
tab/view navigation, and editor launch. Editor commands drill into non-hidden worktrees
sorted by `worktree_mru`; remote worktrees remain visible but disabled because editor
launchers run on the local client.

When Pragma AI is available (`useAi().available`) and the command query is non-empty,
the top row is **Ask AI {message}** — hidden for remote (SSH) worktrees, because the
sidecar still runs on the desktop client with local `--cwd` paths (same local-only
guard as inline edit). Selecting it replaces the list with a one-shot
streaming answer (`streamdown`) over the standard model with read-only tools
(`read`/`grep`/`find`/`ls`) across the project; the prompt names every worktree and
marks the currently selected one. Escape/Stop cancels the sidecar (`ai_ask_cancel`).

Default tab close/new and command-palette chords are native menu accelerators because
macOS/WebKit may consume them before webview listeners. `useShortcuts` defers those exact
default chords to native menu events to prevent duplicate actions; remapped chords remain
webview-handled. Xterm suppresses only legacy `keypress` Enter duplicates, never printable
keypress events needed for shifted input.

## Agent board

A **project-scoped agent board** lives behind the agent-board button in the top tab
toolbar (`TerminalTabs`, between the Account providers menu and the editor launcher; it
replaced the new-session button). `state/kanban-context.tsx` (`useKanban`) is mounted in
`App.tsx` **inside** `WorkspaceProvider` and is **always alive**, so it works in both
shell modes. It owns a `mode: "normal" | "kanban" | "settings"` switch: `WorkspaceShell` renders
`ProjectKanbanWorkspace` as a **full frame** in agent-board mode — the project sidebar is
unmounted, and the board's own header (project name + **Exit agent board**) is the top-left
window chrome, so it pads past the macOS traffic lights and doubles as the titlebar drag
region. The agent board **replaces** the shell rather than overlaying it — native browser
webviews (BrowserView) float above HTML, so an overlay would be clipped.
The automations UI is not a shell mode: it renders as the **Automations** section of the
full-frame Settings workspace (`AutomationsWorkspace embedded`), reachable via the native
Settings menu or `openSettings("automations")`.

Cards persist in SQLite (`kanban_cards`, v8 migration; `db.rs` CRUD, `kanban.rs`
commands `list/create/update/move/delete_kanban_card`, typed in `lib/tauri.ts`). The
shared `KanbanPromptCard` shape lives in `@pragma-sh/constants` (`KanbanPromptStatus` /
`KanbanCompletedAction` / `KanbanSchedulingMode`). The board is project-scoped: cards
load by `selectedProjectId` and reload after every mutation. SDK callers create drafts
with `client.createBoardDraft`; the brokered desktop controller resolves its worktree to
the owning project/branch and emits `pragma:kanban-changed` for live reload.

**The board projects live worktrees**, not just saved cards. `lib/kanban-model.ts` combines
SQLite drafts/metadata with the workspace's current non-main worktrees, the complete agent
status snapshot, and host fanouts. **Hidden worktrees are omitted**, the same rule the sidebar
applies, so hiding one drops its card off the board (its session keeps running). A missing
worktree is never resurrected by old card metadata. Running/attention agents take precedence over completion; ordinary idle work
goes to Review needed, even with a PR open. Completed is explicit. `state/kanban-preferences.ts`
holds project-scoped categories/assignments, saved draft attempt selectors,
and manual column overrides, persisted as an opaque SQLite settings document through
`read/write_kanban_preferences`. Its writes are serialized and edits wait for initial load;
never store draft launch choices only in localStorage (UI overlay updates change origins).
Review fixes hold In progress until manually moved; new
ordinary runs reopen completed cards. Discovered worktrees materialize SQLite card metadata
only when a board action needs it. Strip `BoardCard`'s view-only fields before IPC.

`KanbanWorktreeDialog` reuses `TerminalView`, `PullRequestTab` (explicit worktree target),
`ReviewTab`, and the full `FanoutComparison`; navigation back into the normal workspace
must go through `openCardWorktree` to retain the return affordance. A fanout attempt's tab is
host-created, so `openCardWorktree` restores it (`restoreFanoutTab`) before activating it when
the desktop has not adopted it yet — the same sequence the sidebar's attempt rows use, shared
in `lib/open-agent-tab.ts`. All live agent terminals
in its list are visible hosts, not just the first one. `BoardAgentProgress` reuses the
sidebar's System 1/Jev activity/progress rendering and puts it on the status-icon tooltip too.
PR discovery is shared with sidebar rows through `hooks/use-worktree-pr-lifecycles.ts`.

The draft dialog reuses `FanoutRows`. Starting a fanout calls the existing host create API;
the board shows one parent card with nested attempts. Dragging it to Completed opens the
regular comparison as a dialog, then the existing destructive pick confirmation. Once picked,
the attempts disappear and the coordination parent becomes an ordinary card, followed by
the normal completion choices. `FanoutsProvider` therefore wraps `KanbanProvider`.

**Suggested drafts** appear at the bottom of the Drafts column as dashed ghost cards, one per
provider suggestion (the built-in GitHub-issues source, plus any plugin's `suggestedDrafts`).
They are not board items — not draggable, never in `kanban.cards` — and picking one only opens
the draft dialog pre-filled through its `seed` prop; a dismissal is persisted in
`BoardPreferences.dismissedSuggestions`. See _Suggested drafts are the board's counterpart_ above.

**Background launch** (`startBackgroundAgentSession` in `lib/agent-launch.ts`) is the
crux: starting a draft creates/reuses a worktree, creates a terminal tab, and spawns the
daemon PTY **directly** (`ptySpawn` + `ptyWrite`, no mounted `TerminalManager`) so the
board stays visible. The session persists in the daemon; opening the card later attaches
(`ptyAttach`) and replays scrollback with the agent already running.
Before a draft creates its worktree, the board uses the same main-behind check and
Sync / Create without syncing confirmation as `CreateWorktreeDialog`; failed status
fetches remain non-blocking so offline starts still work.

**Completion** (`runCompletion`) reuses existing commands, never re-implements them.
The board offers mark-completed, commit+PR = `aiCommitAllAndGeneratePullRequestDraft` →
`githubPushBranch` → `createPullRequest` (records PR url/number, shown as a PR badge),
or manual completion, which marks complete and navigates. The legacy `commitMerge`
action remains readable/executable for persisted cards and API compatibility, but is
not offered in the board UI. The commit step is **skipped for a clean worktree**
(`lib/commit-and-draft.ts`): a picked fanout's parent is already merged and committed
by the host, so committing again would fail with "There are no changes to commit." — the
PR is drafted from the branch's existing commits with `aiGeneratePullRequestDraft` instead.
Card-driven navigation (`openCardWorktree`) switches to `mode: "normal"` and leaves a
**Back to agent board** control in the shell; the board's own **Exit agent board** button just
exits without that return affordance. The always-mounted `WorkspaceDialogs` hosts the
`NewAgentSessionDialog` + its deep-link listener (moved out of `ProjectSidebar`) so
`pragma://open` works in both modes.

Computer preview: `computer_start_preview`/`computer_stop_preview` own one cancellable JPEG channel per desktop window. The React panel releases it on hide, minimize and worktree changes, and never restarts on each cursor pulse. Preview pixels never enter `computerActivity`; that stream contains only session/task metadata. macOS helper staging is `src-tauri/scripts/stage-macos-helper.ts`: debug bundles are ad hoc, signed release helpers use a temporary certificate keychain and are copied through `tauri.macos.conf.json` into `Contents/Helpers` before outer-app signing.

UI overlays and HMR may run ahead of the native desktop. If `computer_start_preview`
is unknown, `streamComputerFrames` immediately polls the existing desktop `computer_rpc`
frame operation instead. Keep captures sequential, retry while launch acquires its app,
and suppress late frames after release; other startup errors must not trigger this fallback.
Before starting either path, check permissions; if macOS reports a missing grant,
recheck once while the helper is idle so the host can refresh cached denial. Do not
repeat that refresh on every frame or request OS permission dialogs automatically.
During capture failures, `use-computer-permissions` rechecks status on a bounded
interval. Explicit Screen Recording errors must show the permission button even if
status is stale or unavailable; clear an old frame so it cannot hide recovery.
Request OS access only from the button, with `permission: "screenRecording"`.

The computer PiP stays compact; its **Focus app** arrow calls the desktop-only `focusSession` computer RPC to bring the previewed app forward without changing the agent session or pause state. If an older persistent daemon rejects that unknown operation, the desktop resolves the current preview lease's pid through `status` and uses `pragma-platform::desktop::focus_app`; other errors are preserved. Never fall back to the agent `focus` action, which would compete for its lease. Cursor overlays use `.focused(false)` and `.focusable(false)`; wry 0.57+ (tauri-apps/wry#1866) makes the macOS constructor honor the first setting. Creating and showing overlays must preserve focus, including on first use and when enabled mid-run.

Native focus regression (interactive macOS desktop): `PRAGMA_NATIVE_FOCUS_TEST=1 cargo test -p pragma --test macos_background_webview`. It creates a temporary main window, restores the original foreground app, then creates and shows click-through overlays. It runs on the OS main thread and starts no Pragma server. A normal startup window matters: otherwise AppKit can defer launch activation until the first overlay is displayed, testing startup rather than a running desktop. Without the opt-in variable it skips, so ordinary CI does not depend on WindowServer access.

Computer pause/takeover freezes cursor updates and displays **Task paused**. A session with `pauseReason: stopped` has released its leases and cancelled its task but stays in the PiP with **Restart**, so fresh CLI calls cannot bypass user control. Resume/Restart unlocks the host session; the caller resumes a paused durable task or starts a new cancelled one.

The main window's `ComputerUseController` chimes once for each displayed approval
and sends a background notification through `lib/agent-alert.ts`. Keep sensitive
control details in the dialog. A notification click can navigate but never approve.

Computer approvals check OS grants first. `use-computer-permissions` polls missing
grants and refreshes on focus; `ComputerPermissionControls` supplies the same two
buttons in Settings and the setup popup. Prompt only on button presses, using the
`permissions` RPC's optional `permission` selector. Once granted, show the existing
Pragma approval; never automatically answer it.

The computer-use helper's cursor icon lives in `crates/pragma-computer/icons/`.
macOS staging copies `icon.icns` into the helper's resources before signing and
hashes both the icon and Info.plist in its bundle cache; Windows embeds `icon.ico`
through the helper's `windows.rc`. Keep the SVG as the editable source.

Helper staging remembers a successful `PRAGMA_DEV_SIGNING_IDENTITY` in the
gitignored `src-tauri/dev-signing-identity.local`. Explicit environment values
win; later dev builds reuse that certificate even from a different terminal.

Shared synchronous frontend snapshot stores use `src/lib/external-store.ts` for
stable subscriptions and change notification; keep domain state in its owning store.

## Toasts

`components/ui/sonner.tsx` wraps sonner, and every caller still imports `toast`
straight from `sonner` with plain strings. Long text is handled at render time by
`components/ui/toast-overflow.tsx` + `sonner.css`, not per call site: title and
description clamp to three lines with a muted **Show more** toggle, and a toast whose
text passes `LONG_TOAST_CHARS` moves its buttons to a row beneath the text instead of
squeezing it into a narrow column. Sonner pins each toast in a hovered stack to the
height it measured and only re-measures when the toast's title, description, or buttons
change, so expanding re-issues the toast under its own id (same typed call, so an
error keeps its icon) to make sonner measure again. A toast asking for a decision
(like **Remove anyway**) uses `duration: Infinity` plus a close button; a single
action button keeps the text readable.

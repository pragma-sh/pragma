# packages/codex-plugin - @pragma-sh/codex-plugin

Self-contained OpenAI Codex CLI integration. Codex plugins are declarative bundles, not
in-process JavaScript plugins, so lifecycle reporting uses Codex's native command hooks and
`pragma-cli`. TypeScript defines Pragma launcher, watcher, model discovery, and usage limits.

## File map

```
packages/codex-plugin/
├── .agents/plugins/marketplace.json # Local Codex marketplace
├── .codex-plugin/plugin.json        # Codex plugin manifest
├── assets/
│   └── codex.png                    # Official Codex artwork, launcher + usage icon
├── hooks/
│   ├── hooks.json                   # Codex lifecycle hook declarations
│   ├── parse.ts                     # Bun entry point for JSON/transcript parsing
│   ├── transcript.ts                # Streaming rollout reader + turn reviewer lookup
│   ├── questions.ts                 # Native question request parsing
│   └── report.sh                    # Event -> pragma-cli state machine
├── scripts/install-local.sh         # Codex marketplace add + plugin install
├── src/pragma-plugin.ts             # Pragma agent, watcher, models, usage limits
├── src/usage-limits.ts              # app-server account/rateLimits/read client
└── test/report.test.ts              # Fake-pragma-cli shell-hook tests
```

## Host route and tested surface

Tested against `codex-cli 0.144.4` on 2026-07-15; question flow re-verified against
`codex-cli 0.144.5` on 2026-07-16. On 0.144.5 a
session launched with the feature flag can still occasionally reject the tool call with
`request_user_input is unavailable in Default mode`; a fresh session succeeds, and
`agent verify`'s per-scenario retry absorbs it. Codex has no in-process JS/TS plugin
runtime. Stable `hooks` and `plugins` features load `hooks/hooks.json` from an installed
plugin. Hook commands receive JSON on stdin and `PLUGIN_ROOT` / `PLUGIN_DATA`.

Codex requires hash-based trust for non-managed plugin hook definitions. Installing or changing
`hooks/hooks.json` does not trust the new definition automatically; restart Codex and use
`/hooks` to review it. Editing only the invoked `hooks/report.sh` does not change the definition
hash and does not trigger another trust prompt.

Official references:

- Hooks: https://developers.openai.com/codex/hooks/
- Plugin packaging: https://developers.openai.com/codex/build-plugins/
- App server: https://developers.openai.com/codex/app-server/
- Tagged source: https://github.com/openai/codex/tree/rust-v0.144.4

## Hook to status mapping

| Codex hook                      | Script event     | Pragma behavior                                                                                                             |
| ------------------------------- | ---------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `SessionStart`                  | `cleared`        | Clears stale state on a session switch. Same-session compaction preserves the watcher                                       |
| `UserPromptSubmit`              | `started`        | Reports `session-id` when the conversation changes, then running; first prompt derives `session-name`; starts abort watcher |
| `Stop`                          | `stopped`        | Reports done only for the active turn with no active children                                                               |
| `SubagentStart`                 | `subagent-start` | Tracks child by `agent_id`, reasserts running                                                                               |
| `SubagentStop`                  | `subagent-stop`  | Removes only matching child; parent `Stop` owns done                                                                        |
| `PermissionRequest`             | `permission`     | Reports command attention and blocks for finite remote decision                                                             |
| `PostToolUse`                   | `running`        | Reasserts running unless a question or command needs attention                                                              |
| Transcript `request_user_input` | abort watcher    | Reports single and multi-question attention. Also supports `request_user_input_async`                                       |
| Transcript `agent_message`      | abort watcher    | Streams each completed assistant message (raw Markdown) mid-turn                                                            |

`SubagentStart` also emits a system message with marker-derived
`subAgentsActive`. Status reports do not carry that count; without this message,
chat consumers and `agent verify` cannot observe real parallel activity.

## Session tracking + resume

`SessionStart` and `UserPromptSubmit` carry a required **`session_id`** — Codex's own
thread UUID, the value `codex resume <id>` accepts. It is **not** `turn_id` (per-turn)
and it is present on every tested version (`session-start` / `user-prompt-submit`
generated schemas at `rust-v0.144.4`, `rust-v0.153.4`, and the 0.160.0 parser). The
bridge reads it in the `cleared` (SessionStart) and `started` branches and reports it
status-lessly as `session-id --id <id>` only when it changes
(`$TMPDIR/pragma-cli-codex-$TAB.session-id` remembers the last reported id), so
startup, `codex resume`, `/new`, and fork report the new conversation even with no
title and no following prompt; A→B→A reports each switch. The `UserPromptSubmit` call
also covers a plugin loaded mid-session.

`SubagentStart` / `SubagentStop` payloads also carry `session_id` (the parent thread),
but those branches never report it, and a `stopped` hook with no live marker exits
before touching state, so a child or a stale turn cannot take over the tracked
conversation. `report` swallows failures, so an older installed `pragma-cli` without
the `session-id` subcommand cannot disrupt status reporting. No "session ended" state
is reported: `cleared` stays status-only and the host's supervised invocation tracks
the real process exit separately.

**Resume** (verified against `codex resume --help`, 0.160.0): `codex resume <SESSION_ID>`
accepts `--enable`, `-m/--model`, `-c/--config`, and `-a/--ask-for-approval`, so the
callback returns `["codex", "--no-daemon", "resume", <id>, "--enable",
"default_mode_request_user_input", ...model/reasoning/permission flags]` and never
replays the original slash command or prompt. Keep `--enable
default_mode_request_user_input`: without it a resumed session does not offer
`request_user_input` in Default mode.

**Permission-mode caveat (found while verifying resume):** Codex 0.160's
`--ask-for-approval` accepts only `on-request` and `never` — `codex -a untrusted
--version` errors — so the `untrusted` permission-mode entry's launch flag is invalid
on this version. The resume callback replays the same builder, so neither path
introduces a new limitation; fixing the mode is separate work.

## Assistant message streaming

Codex records one rollout line per completed assistant message, containing the raw
Markdown source. Since 0.153 that line is `event_msg`/`item_completed` with an
`item.type: "AgentMessage"` whose text is in `item.content[].text`; older versions wrote a
flat `event_msg`/`agent_message`. `parse.ts` reads both (re-verified on 0.160.0, 2026-10-05). The same turn-scoped watcher that
detects aborts syncs those lines every poll (`sync_messages`), so interim replies reach
Pragma chat consumers (mobile) while the turn is still running instead of one bubble after
`Stop`. Message ids are `codex-<turn>-assistant-<index>` with a zero-padded index (same-poll
batches share a timestamp; consumers tiebreak by id). The watcher and `Stop` hold the same
turn-scoped lock through the sent-count update, CLI delivery and final cleanup. Killing
the watcher shell alone leaves its pipeline running, so an overlapping final sync can
send the same reply twice or report completion before delivery. `Stop`'s `last_assistant_message`
remains only as a fallback when no transcript (or no Bun) is available; it reuses the
unindexed `codex-<turn>-assistant` id. Rollout granularity is per completed message —
Codex does not persist token deltas to the rollout, so this is the finest streaming the
hook surface offers.

`report.sh` uses agent id `codex` — the FINAL segment of the resolved catalog id
(`pragma.codex`), never the qualified id. Chat consumers filter the event stream by that
runtime id (mobile `runtimeAgentId`, watcher `agentId`, the other first-party hook
plugins), so reports under `pragma.codex` are silently invisible to them; `agent verify`
scopes events by the runtime id only to catch exactly that. The script exits immediately
outside Pragma and swallows every reporting failure. `stopped` is impossible without an
active marker, preventing bare `Stop` from creating a phantom done dot.

Codex exposes no reliable native session title through its hook payloads. `report.sh`
derives one from the first prompt's first nonblank line (47 characters plus `…` when truncated), reports it
once per session, and resets that state on `SessionStart`.

## Permission decisions

Codex 0.153.4 invokes `PermissionRequest` before routing through automatic review.
The hook payload omits the reviewer, but the rollout's matching `turn_context` records
`approvals_reviewer` (verified 2026-09-05). The Bun helper `hooks/parse.ts approval-reviewer`
reads the latest context for the exact hook `turn_id`; `auto_review` and
`guardian_subagent` return no hook output and publish no attention, allowing Codex to
review natively. Never infer this from global config, another turn, or command text.
Missing context/Bun preserves the existing human approval path. This transcript field
must be reverified when updating the tested Codex version.

All JSON and transcript parsing uses Bun/TypeScript; there is no Python dependency.
`hook:parse` exposes the shell-invoked parser as a package script so static analysis
recognizes its entry point. Hook tests cover parsing unconditionally.

`PermissionRequest` is a blocking Codex hook. Script reports command text plus request id,
waits up to `PRAGMA_APPROVAL_TIMEOUT` (default 300 seconds), then returns Codex's documented
`allow` or `deny` decision JSON. Timeout emits no hook output, so Codex uses native prompt.
After a remote verdict, script reasserts running before returning; denial is model-visible
feedback and does not necessarily end turn.

Concurrent permission hooks queue behind a turn-scoped directory lock: Pragma carries
one attention request per agent/tab, so publishing all commands at once hides earlier
requests. While a command owns the lock, tool-completion and subagent `started` reports
are suppressed to preserve its attention. Each verdict releases the lock and restores
running only if its turn still owns the active marker; a late decision after abort must
not revive the old turn. Locks are scoped by turn so an old waiter cannot block a new one.

**Async questions (observed on 0.180.0).** A direct `request_user_input_async`
uses `title` and optional string options. Its immediate `{"accepted":true}` output
acknowledges delivery. Keep attention through tool and child activity until a user
message or turn end. A command approval takes priority and the watcher restores any
pending question afterwards. Retry a failed report even when the rollout is idle.

**Code mode (0.153+).** Codex now runs every tool through one `custom_tool_call` named
`exec` whose JavaScript `input` calls `tools.<name>({...})`, resolved by a matching
`custom_tool_call_output`. `questions.ts` finds `tools.request_user_input(` in that input,
parses the argument object (JSON, with a bare-key fallback), and keys the request by the
call's `call_id`. The legacy `function_call` shape is still read.

Codex 0.144.4 has no `request_user_input` hook. The turn-scoped transcript does record a
`response_item` function call before Codex shows its question UI, followed by a matching
`function_call_output` after resolution. The same offset-scoped watcher used for aborts parses
those records, reports question requests with the function `call_id` as `requestId`, and
reasserts running after output appears. Single-question calls use the legacy
`--question`/`--options` attention fields; multi-question calls (one `request_user_input` with
several questions, which Codex 0.147+ emits) are reported once as `--questions` — the mobile
wizard answers them on one line and the watcher applies each answer to its native TUI prompt
in order. Both shapes require `pragma-cli` and the
server to carry the `questions` attention field. This transcript shape is not a stable Codex
API and must be reverified on every tested-version bump.

Prefill waits `PREFILL_SUBMIT_DELAY_MS` before its Enter: Codex 0.160 reads a fast burst of
keystrokes as a paste and turns an Enter inside it into a newline, which left the prompt
typed but never submitted.

Launcher passes `--no-daemon` (so each tab owns its own process instead of sharing the
background app-server) and `--enable default_mode_request_user_input`; without the feature
flag, Codex 0.144.4 only offers the tool in Plan mode and verification prompts cannot create
question reports. Watcher
keeps `handleDecisions: false` for command decisions but enables question answers. Listed
answers use Codex's digit shortcuts and dismissal sends Escape. Custom free-text answers
go in the note of the "None of the above" row Codex lists after the options: move down
past the options, **Tab** (not Enter) to open the note, type, Enter
(`questionOtherMode: "navigate-tab"`, verified on 0.171.0 — Codex then records
`answer: None of the above` / `note: <text>` and the model reads the note). Up to 0.147
that final row opened an editor on Enter; on 0.171 Enter submits the row itself, so the
old keys delivered "None of the above" in place of what the user typed. Answers never
abort an active turn or inject a synthetic follow-up chat message. Unmatched request ids are
ignored.

## Abort and exit handling

ESC interruption does not emit `Stop`, `SubagentStop`, or another configurable hook. Codex
writes an unescaped rollout event immediately:

```json
{ "type": "event_msg", "payload": { "type": "turn_aborted" } }
```

On `UserPromptSubmit`, script records current transcript byte count and starts one detached,
per-tab watcher **before** the slow `report started`/`session-name`/`content_message`
pragma-cli round-trips. Codex kills the in-flight `UserPromptSubmit` hook when the turn is
aborted, and an ESC can land within milliseconds of the prompt — starting the watcher at the
end of the handler meant a fast abort killed the hook first and the `turn_aborted` marker was
never scanned, leaving the status `running` forever. The watcher waits for late file creation and only rescans when
the rollout size changes. `turnSnapshot` reads top-level events from that offset,
ignores other turn ids, and accepts a matching `task_complete` as a fallback for
a missed Stop or orphaned child. The shell keeps a byte search for aborts when
Bun is missing. A same-session `compact` keeps the watcher alive. Late Stop
hooks must check marker ownership before cleanup.

Codex exposes no `SessionEnd` hook. Pragma watcher runs for exact launched session and reports
`cleared` in `finally` when session exits. Direct Codex processes launched outside Pragma are
no-ops; direct commands inside a Pragma terminal but outside launcher do not have watcher-owned
exit cleanup and rely on next `SessionStart` stale clear.

## Models and usage limits

Model provider runs supported `codex debug models` command, keeps `visibility: "list"`, and
maps `supported_reasoning_levels[].effort`. Launch uses `--model`; reasoning uses
`--config model_reasoning_effort="..."`; permission modes use `--ask-for-approval`, except
the first, `default`, which passes nothing so Codex's config decides. Slash commands are
`/init`, `/review`, `/status`, `/diff`, custom prompts in `~/.codex/prompts` as
`/prompts:<name>`, and every skill Codex resolved — read from the "Available skills" section
of `codex debug prompt-input` — invoked as `$<name>` (Codex has no `/` form for skills).

Usage provider launches short-lived `codex app-server --stdio`, performs required
`initialize` / `initialized` handshake, then calls stable `account/rateLimits/read`. Transport
and normalization live in bundled `src/usage-limits.ts`; `assets/` contains only static brand
artwork. Codex owns credentials and refresh, so Pragma never reads or prints tokens. Provider
normalizes primary and secondary windows to percentage limits and treats API-key-only /
signed-out accounts as `authentication-required`.

Normalization dedupes by identity, never by window length. `rateLimits` is the protocol's
backward-compatible single-bucket view and mirrors one `rateLimitsByLimitId` entry, so
buckets are keyed by slugged `limitId`: the mirror is emitted once, the default snapshot
survives when the map omits `codex` (keeping `codex-primary` for the collapsed row), and a
window repeated with identical usage, duration, and reset in the same snapshot's other slot
is emitted once. That check is per bucket: distinct buckets always remain, even when their
windows coincide (two untouched weekly quotas look identical), and a
non-`codex` bucket is titled with its `limitName` (e.g. `gpt-reserve weekly limit`) so a
genuinely separate weekly quota cannot read as the default weekly limit twice. Limit ids
are `${bucketId}-primary` / `${bucketId}-secondary`, unique by construction. Response
shape spot-checked against `codex-cli 0.153.4` on 2026-09-24; re-verify it on every
tested-version bump.

## Branding provenance

User selected official Codex artwork after review of redistribution uncertainty. Source is
OpenAI's signed ChatGPT macOS distribution from https://openai.com/chatgpt/desktop/, resource
`ChatGPT.app/Contents/Resources/icon-codex-light.png`, retrieved 2026-07-15. It is a
Codex-specific product icon, not OpenAI Blossom or a third-party aggregate. Original 1024 px
PNG was downsampled without cropping or color changes to fit Pragma's 256 KB catalog asset cap.

OpenAI's brand terms (https://openai.com/brand/) do not provide a broad trademark license;
the package must not imply OpenAI endorsement. Refresh only from a first-party OpenAI app or
published brand kit. Do not substitute Cursor's bundled Codex SVGs, favicons, traced artwork,
or generic terminal icons.

## Installation

```bash
bun run --filter @pragma-sh/codex-plugin build
bun run --filter @pragma-sh/codex-plugin install:local
```

Installer registers this package as local Codex marketplace and installs
`pragma-codex@pragma`. Restart Codex, run `/hooks`, and trust Pragma hook definitions. Re-run
install and trust again after `hooks/hooks.json` changes. The installer removes any existing
`pragma` marketplace first: Codex rejects re-adding a name from a different source ("already
added from a different source"), and every desktop upgrade installs into a new versioned
directory, so without that step no upgrade could succeed.

For local verification, register this package's absolute path in global
`~/.pragma/config.json`. An absolute path ensures desktop plugin discovery and the host
catalog resolve the same directory. Package metadata points Pragma to
`dist/pragma-plugin.mjs`.

**Pragma accounts get their own `CODEX_HOME`, and nothing installs the plugin there.**
A project bound to a Pragma-added OpenAI login launches Codex with
`CODEX_HOME=~/.pragma/accounts/openai/<id>`, which has its own `config.toml` and plugin
cache, so the hooks installed into `~/.codex` never load and the session reports nothing
(stuck `running`, no questions, no messages). Until account homes inherit the plugin, run
`CODEX_HOME=<account home> sh scripts/install-local.sh` and copy the
`[hooks.state."pragma-codex@pragma:…"]` trust entries from `~/.codex/config.toml`.

**Both installs go stale independently after an edit.** The Codex side is a copy:
`codex plugin add` snapshots this package into `~/.codex/plugins/cache/pragma/...`, so
`hooks/report.sh` changes do nothing until `install:local` runs again. The Pragma side is
a cache: `pragma-server`'s long-lived `pragma-plugins` sidecar imports
`dist/pragma-plugin.mjs` once; the `plugins reload` RPC re-runs the import, and the
sidecar cache-busts the URL by bundle mtime, so a rebuilt bundle is picked up on reload.
A sidecar binary older than that fix keeps serving the first import (ESM module cache)
until the sidecar process itself restarts — kill `pragma-plugins` (its supervisor
respawns it lazily and the cached catalog holds in the meantime) or restart the detached
`pragma-server`. Confirm with `GET /v1/agents/catalog` that the `pragma.codex` launch
commands include `--no-daemon` and `--enable default_mode_request_user_input` before
running headless `agent verify` — without the feature flag Codex never exposes the
question tool and every question scenario times out with the agent answering in plain text.

A correct catalog is still not sufficient while the desktop app is running: the server
forwards `agentSessionLaunch` to the app controller, and the app builds the spawn
command from its own plugin copy — a stale app silently drops `--no-daemon` /
`--enable` even though the gateway catalog shows them. Quit the desktop app before
`agent verify` so launches take the server's headless path (fresh sidecar catalog);
persistent terminal sessions survive because PTYs live in `pragma-server`. Confirm by
inspecting the spawned process: `ps -o command= -p $(pgrep -x codex)` must show both
flags.

## Verification

```bash
bun run --filter @pragma-sh/codex-plugin test
bun run --filter @pragma-sh/codex-plugin typecheck
bun run --filter @pragma-sh/codex-plugin build
bun run --filter @pragma-sh/codex-plugin install:local   # refresh ~/.codex hooks snapshot after report.sh edits
pragma-cli agent verify --agent pragma.codex --abort-input '\x1b' --include-slow
```

All question scenarios are required. They verify exact question text/options, request-id
correlation, listed/custom answers, and dismissal. `question-free-text` requires the agent
to echo the exact marker returned through the native question editor. `question-multi`
needs a server + `pragma-cli` that carry the
`questions` attention field end to end (see the shared harness `agent_verify`). Any scenario
failure is actionable.

When global Codex config selects automatic review, run human-approval verification with
`--pick-model-cmd '--model <model-id> --config approvals_reviewer="user"'`.
Otherwise the plugin correctly defers to native review and the harness receives no
command attention. Also verify `command-no-permission` with the normal automatic reviewer.

The shared approval scenarios (`command-allow`/`command-deny`/`decision-timeout`/
`abort-mid-approval`) prompt for `rm -f /tmp/pragma-verify-*`, not `ls`: Codex's default
`untrusted` approval policy runs read-only commands like `ls` inside the sandbox without a
`PermissionRequest`, so an `ls`-based prompt fails with "agent settled without command
attention" even though the blocking approval hook works. A write outside the workspace
escalates and fires the hook.

## Account provider

Declared through `defineAccounts` as provider `openai` (agent `codex`). Each account is a `CODEX_HOME`; login is `codex login`; `identify` sends app-server `account/read` and uses the ChatGPT email (an API-key login has no identity and no plan limits).

`sharedToken` (`src/shared-token.ts`, kind `chatgpt`) reads and writes `$CODEX_HOME/auth.json` `tokens` so OpenCode, Pi, and Prime Agent can use a Codex sign-in (same OAuth client, `app_EMoamEEZ73f0CkXaXp7hrann`) and the reverse. Codex needs an `id_token` the others drop: a token written here keeps the existing one, and Codex refuses a sign-in it has never had. `last_refresh` is set to the access token's `iat`, so Codex's ~8-day refresh schedule is unchanged.

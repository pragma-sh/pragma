#!/usr/bin/env sh
# Pragma <-> OpenAI Codex CLI lifecycle bridge.

set -u

[ -n "${PRAGMA_SERVER_SOCKET:-}${PRAGMA_DAEMON_SOCKET:-}" ] || exit 0

# Runtime stream id: the FINAL segment of the resolved catalog id
# (`pragma.codex`). Chat consumers (mobile `runtimeAgentId`, watcher `agentId`)
# filter the event stream by this bare id — a qualified id here silently drops
# every report/message on their end.
agent="codex"
pragma_cli="${PRAGMA_CLI:-pragma-cli}"
tab="${PRAGMA_TAB_ID:-unknown}"
state_dir="${TMPDIR:-/tmp}"
state_prefix="${state_dir}/pragma-cli-codex-${tab}"
marker="${state_prefix}.active"
offset_file="${state_prefix}.offset"
watcher_file="${state_prefix}.watcher"
question_file="${state_prefix}.question"
messages_file="${state_prefix}.messages"
session_name_marker="${state_prefix}.named"
# Holds the conversation (thread) id last reported for this tab, so every
# SessionStart switch — startup, resume, /new, fork — reports the new id
# exactly once, even with no title and no following prompt. A→B→A reports each
# switch because only the last id is remembered.
session_id_file="${state_prefix}.session-id"
subagent_dir="${state_prefix}.subagents"
approval_timeout="${PRAGMA_APPROVAL_TIMEOUT:-300}"
watch_interval="${PRAGMA_WATCH_INTERVAL:-1}"
watch_max="${PRAGMA_WATCH_MAX:-86400}"
bun_bin="$(command -v bun 2>/dev/null || true)"
parser="$(dirname "$0")/parse.ts"
interrupt_pattern='"type":"turn_aborted"'

owns_turn() {
  [ -n "$1" ] && [ "$(cat "$marker" 2>/dev/null)" = "$1" ]
}

approval_pending() {
  [ -d "${state_prefix}.approval-$(safe_id "$1")" ]
}

report() {
  # Tool completions and children can run while a question is still open.
  if [ "${1:-}" = started ] &&
    { [ -f "$question_file" ] || approval_pending "$(cat "$marker" 2>/dev/null)"; }; then
    return 0
  fi
  "$pragma_cli" agent report --agent "$agent" "$@" >/dev/null 2>&1 || true
}

message_ts_ms() {
  echo $(($(date +%s) * 1000))
}

json_field() {
  [ -n "$bun_bin" ] || return 0
  printf '%s' "$2" | "$bun_bin" "$parser" json-field "$1" 2>/dev/null
}

content_message() {
  role="$1"
  text="$2"
  stable_id="$3"
  [ -n "$bun_bin" ] && [ -n "$text" ] || return 0
  ts="$(message_ts_ms)"
  active="$(active_subagent_count)"
  payload=$("$bun_bin" "$parser" content-message "$stable_id" "$role" "$text" "$active" "$ts" 2>/dev/null)
  [ -n "$payload" ] || return 0
  "$pragma_cli" agent message --agent "$agent" --payload "$payload" >/dev/null 2>&1 || true
}

report_session_name_once() {
  prompt="$1"
  [ -n "$prompt" ] && [ ! -f "$session_name_marker" ] || return 0
  name=$(printf '%s' "$prompt" | sed -n '/[^[:space:]]/ { s/^[[:space:]]*//; s/[[:space:]]*$//; p; q; }')
  if [ "$(printf '%s' "$name" | wc -c | tr -d ' ')" -gt 48 ]; then
    name="$(printf '%s' "$name" | cut -c 1-47)…"
  fi
  name=$(printf '%s' "$name" | sed 's/[[:space:]]*$//')
  [ -n "$name" ] || return 0
  report session-name --name "$name"
  : >"$session_name_marker"
}

# Reports the tab's current top-level conversation id (status-less) so Pragma
# can resume that exact Codex thread. Called only from SessionStart and
# UserPromptSubmit — never from a subagent hook — and only on an id change.
# `report` swallows failures, so an older installed pragma-cli without the
# `session-id` report cannot disrupt the session.
report_session_id() {
  session_id="$1"
  [ -n "$session_id" ] || return 0
  [ "$(cat "$session_id_file" 2>/dev/null || true)" = "$session_id" ] && return 0
  report session-id --id "$session_id"
  printf '%s' "$session_id" >"$session_id_file"
}

safe_id() {
  printf '%s' "$1" | tr -c 'A-Za-z0-9._-' '_'
}

active_subagent_count() {
  [ -d "$subagent_dir" ] || {
    echo 0
    return
  }
  set -- "$subagent_dir"/*
  if [ -e "$1" ]; then
    echo "$#"
  else
    echo 0
  fi
}

stop_watcher() {
  if [ -f "$watcher_file" ]; then
    pid="$(cat "$watcher_file" 2>/dev/null || true)"
    case "$pid" in
      ''|*[!0-9]*) : ;;
      *) kill "$pid" 2>/dev/null || true ;;
    esac
    rm -f "$watcher_file"
  fi
}

clear_state() {
  stop_watcher
  rm -f "$marker" "$offset_file" "$question_file" "$messages_file"
  rm -rf "$subagent_dir"
}

transcript_offset() {
  path="$1"
  if [ -n "$path" ] && [ -f "$path" ]; then
    wc -c <"$path" | tr -d ' '
  else
    echo 0
  fi
}

turn_snapshot() {
  path="$1"
  offset="$2"
  [ -n "$path" ] && [ -f "$path" ] || return 0
  if [ -n "$bun_bin" ]; then
    "$bun_bin" "$parser" turn-snapshot "$path" "$offset" "$3" 2>/dev/null
  elif tail -c "+$((offset + 1))" "$path" 2>/dev/null | grep -q "$interrupt_pattern"; then
    echo aborted
  fi
}

sync_question() {
  snapshot="$1"
  token="$2"
  current="$(cat "$question_file" 2>/dev/null || true)"
  if [ "$snapshot" != none ]; then
    # Never evaluate rollout text as shell code. The question consumes the
    # remainder after the id and the two single-line JSON values.
    {
      IFS= read -r request_id
      IFS= read -r multi
      IFS= read -r options
      question="$(cat)"
    } <<EOF
$snapshot
EOF
    [ -n "$request_id" ] && [ "$request_id" != "$current" ] || return 0
    owns_turn "$token" && ! approval_pending "$token" || return 0
    printf '%s' "$request_id" >"$question_file"
    reported=""
    if [ "$multi" != "null" ] && [ -n "$multi" ]; then
      # An installed pragma-cli older than this hook rejects `--questions`, and
      # `report` swallows that — the attention would silently never reach any
      # client. Fall back to the first question as a single-question attention.
      if "$pragma_cli" agent report --agent "$agent" attention --kind question \
        --questions "$multi" --request-id "$request_id" >/dev/null 2>&1; then
        reported="yes"
      fi
    fi
    if [ -z "$reported" ]; then
      # Retry on the next poll if the CLI or host was temporarily unavailable.
      "$pragma_cli" agent report --agent "$agent" attention --kind question --question "$question" \
        --options "${options:-[]}" --request-id "$request_id" >/dev/null 2>&1 || rm -f "$question_file"
    fi
  elif [ -n "$current" ] && owns_turn "$token"; then
    rm -f "$question_file"
    report started
  fi
}

# Killing the watcher shell does not stop an in-flight Bun | pragma-cli
# pipeline. Serialize the whole delivery (including the sent-count update)
# and turn cleanup with Stop, then recheck ownership after waiting.
lock_sync() {
  sync_lock="${state_prefix}.sync-$(safe_id "$1")"
  attempts=0
  while ! mkdir "$sync_lock" 2>/dev/null; do
    owns_turn "$1" || exit 0
    # Reclaim a dead hook's lock without taking it from a slow delivery.
    owner="$(cat "$sync_lock/pid" 2>/dev/null)"
    case "$owner" in
      ''|*[!0-9]*) [ "$attempts" -lt 5 ] || rmdir "$sync_lock" 2>/dev/null || true ;;
      *) kill -0 "$owner" 2>/dev/null || unlock_sync ;;
    esac
    # Leave room inside Stop's 10s hook timeout.
    attempts=$((attempts + 1))
    [ "$attempts" -lt 120 ] || exit 0
    sleep 0.05
  done
  trap unlock_sync 0
  trap 'exit 0' HUP INT TERM
  printf '%s' "$$" >"$sync_lock/pid"
  owns_turn "$1" || exit 0
}

unlock_sync() {
  rm -f "$sync_lock/pid"
  rmdir "$sync_lock" 2>/dev/null || true
  trap - 0 HUP INT TERM
}

# Streams completed assistant messages out of the turn-scoped rollout window.
# Codex records one unescaped `event_msg`/`agent_message` line per finished
# assistant message (raw Markdown), so interim replies reach Pragma while the
# turn is still running instead of only after `Stop`. Already-sent messages are
# tracked by count in $messages_file; indexes are zero-padded so same-timestamp
# batches sort correctly on consumers that tiebreak by id.
sync_messages() {
  transcript="$1"
  offset="$2"
  token="$3"
  [ -n "$bun_bin" ] && [ -n "$transcript" ] && [ -f "$transcript" ] || return 0
  active="$(active_subagent_count)"
  ts="$(message_ts_ms)"
  "$bun_bin" "$parser" sync-messages "$transcript" "$offset" "$messages_file" "codex-$token-assistant" "$active" "$ts" 2>/dev/null |
    while IFS= read -r payload; do
      [ -n "$payload" ] || continue
      "$pragma_cli" agent message --agent "$agent" --payload "$payload" >/dev/null 2>&1 || true
    done
}

start_abort_watcher() {
  transcript="$1"
  token="$2"
  offset="$3"
  # Codex can supply the path before it creates the rollout.
  [ -n "$transcript" ] || return 0
  stop_watcher
  nohup sh "$0" __watch "$transcript" "$token" "$offset" >/dev/null 2>&1 &
  echo "$!" >"$watcher_file"
}

extract_command() {
  [ -n "$bun_bin" ] || return 0
  printf '%s' "$1" | "$bun_bin" "$parser" extract-command 2>/dev/null
}

watch_abort() {
  transcript="$1"
  token="$2"
  offset="$3"
  started_at="$(date +%s)"
  last_size=""
  snapshot=""
  while :; do
    owns_turn "$token" || exit 0
    # Rollouts are append-only. While Codex waits on the user (or a long
    # tool), reuse the snapshot but keep retrying an undelivered question.
    size="$(transcript_offset "$transcript")"
    if [ "$size" != "$last_size" ]; then
      snapshot="$(turn_snapshot "$transcript" "$offset" "$token")"
      lock_sync "$token"
      [ -z "$snapshot" ] || last_size="$size"
      if [ "$snapshot" != aborted ]; then
        sync_messages "$transcript" "$offset" "$token"
      fi
      case "$snapshot" in
        aborted|completed)
          # A missed Stop (or an orphaned child marker) must not strand a turn.
          owns_turn "$token" || exit 0
          rm -f "$marker" "$offset_file" "$watcher_file" "$question_file" "$messages_file"
          rm -rf "$subagent_dir"
          if [ "$snapshot" = aborted ]; then report cleared; else report stopped; fi
          exit 0
          ;;
      esac
      [ -z "$snapshot" ] || sync_question "$snapshot" "$token"
      unlock_sync
    elif [ -n "$snapshot" ] && [ "$snapshot" != none ] && [ ! -f "$question_file" ]; then
      lock_sync "$token"
      sync_question "$snapshot" "$token"
      unlock_sync
    fi
    now="$(date +%s)"
    [ $((now - started_at)) -lt "$watch_max" ] || exit 0
    sleep "$watch_interval"
  done
}

case "${1:-}" in
  __watch)
    watch_abort "${2:-}" "${3:-}" "${4:-0}"
    ;;
  cleared)
    # SessionStart carries the conversation's `session_id` (the same thread id
    # `codex resume <id>` accepts); read it before clearing the turn state.
    input="$(cat)"
    session_id="$(json_field session_id "$input")"
    # Automatic compaction continues the same turn without another prompt.
    if [ -f "$marker" ] && [ "$(json_field source "$input")" = compact ] &&
      { [ -z "$session_id" ] || [ "$session_id" = "$(cat "$session_id_file" 2>/dev/null)" ]; }; then
      exit 0
    fi
    clear_state
    rm -f "$session_name_marker"
    report_session_id "$session_id"
    report cleared
    ;;
  started)
    input="$(cat)"
    turn_id="$(json_field turn_id "$input")"
    transcript="$(json_field transcript_path "$input")"
    prompt="$(json_field prompt "$input")"
    session_id="$(json_field session_id "$input")"
    token="${turn_id:-$$-$(date +%s)}"
    offset="$(transcript_offset "$transcript")"
    stop_watcher
    rm -rf "$subagent_dir"
    rm -f "$question_file" "$messages_file"
    printf '%s' "$token" >"$marker"
    printf '%s' "$offset" >"$offset_file"
    # Start the abort watcher BEFORE the slow pragma-cli reports below. Codex
    # kills the in-flight UserPromptSubmit hook when the turn is aborted (ESC),
    # and an abort can land within milliseconds of the prompt — if the watcher
    # only started after `report started`/`session-name`/`content_message`
    # (several pragma-cli round-trips), a fast abort killed the hook first and
    # the transcript's `turn_aborted` marker was never scanned, so the status
    # stayed `running` forever.
    start_abort_watcher "$transcript" "$token" "$offset"
    # A prompt is the second authoritative conversation signal (after
    # SessionStart), covering a plugin loaded mid-session.
    report_session_id "$session_id"
    owns_turn "$token" || exit 0
    report started
    if [ -n "$prompt" ]; then
      report_session_name_once "$prompt"
      content_message user "$prompt" "codex-${token}-user"
    fi
    ;;
  stopped)
    token="$(cat "$marker" 2>/dev/null)" || exit 0
    input="$(cat)"
    turn_id="$(json_field turn_id "$input")"
    [ -z "$turn_id" ] || [ "$turn_id" = "$token" ] || exit 0
    transcript="$(json_field transcript_path "$input")"
    offset="$(cat "$offset_file" 2>/dev/null || echo 0)"
    snapshot="$(turn_snapshot "$transcript" "$offset" "$token")"
    lock_sync "$token"
    if [ "$snapshot" = aborted ]; then
      clear_state
      report cleared
      exit 0
    fi
    if [ "$(active_subagent_count)" -gt 0 ]; then
      report started
      exit 0
    fi
    stop_watcher
    # Final transcript sync catches messages the watcher had not polled yet,
    # and lands the reply BEFORE the done report so consumers stream in order.
    sync_messages "$transcript" "$offset" "$token"
    sent="$(cat "$messages_file" 2>/dev/null || echo 0)"
    if [ "${sent:-0}" = 0 ]; then
      # No transcript (or no Bun): fall back to the Stop payload's reply.
      reply="$(json_field last_assistant_message "$input")"
      if [ -n "$reply" ]; then
        content_message assistant "$reply" "codex-${token}-assistant"
      fi
    fi
    owns_turn "$token" || exit 0
    rm -f "$marker" "$offset_file" "$question_file" "$messages_file"
    report stopped
    ;;
  subagent-start)
    input="$(cat)"
    child="$(json_field agent_id "$input")"
    if [ -n "$child" ] && [ -f "$marker" ]; then
      mkdir -p "$subagent_dir"
      : >"$subagent_dir/$(safe_id "$child")"
      content_message system "Codex started a subagent" "codex-${token:-session}-subagent-$(safe_id "$child")"
      report started
    fi
    ;;
  subagent-stop)
    input="$(cat)"
    child="$(json_field agent_id "$input")"
    if [ -n "$child" ]; then
      rm -f "$subagent_dir/$(safe_id "$child")"
      rmdir "$subagent_dir" 2>/dev/null || true
    fi
    if [ -f "$marker" ]; then
      report started
    fi
    ;;
  running)
    if [ -f "$marker" ]; then
      report started
    fi
    ;;
  permission)
    [ -f "$marker" ] || exit 0
    input="$(cat)"
    turn_id="$(json_field turn_id "$input")"
    transcript="$(json_field transcript_path "$input")"
    # PermissionRequest precedes Codex's automatic reviewer. Defer without
    # attention or a verdict when this turn belongs to that native path.
    reviewer="$("$bun_bin" "$parser" approval-reviewer "$transcript" "$turn_id" 2>/dev/null || true)"
    case "$reviewer" in
      auto_review|guardian_subagent) exit 0 ;;
    esac
    permission_token="$(cat "$marker" 2>/dev/null || true)"
    [ -n "$permission_token" ] || exit 0
    permission_lock="${state_prefix}.approval-$(safe_id "$permission_token")"
    # Pragma exposes one attention request per agent/tab. Queue concurrent
    # PermissionRequest hooks so every command keeps its own visible request
    # until its decision arrives. Scope the lock to the turn so an aborted
    # hook cannot block or clear a later turn's approval.
    while ! mkdir "$permission_lock" 2>/dev/null; do
      [ "$(cat "$marker" 2>/dev/null || true)" = "$permission_token" ] || exit 0
      sleep "$watch_interval"
    done
    trap 'rmdir "$permission_lock" 2>/dev/null || true' 0
    trap 'exit 0' HUP INT TERM
    [ "$(cat "$marker" 2>/dev/null || true)" = "$permission_token" ] || exit 0
    command_text="$(extract_command "$input")"
    request_id="${agent}-$(safe_id "${tab}-${turn_id:-$(date +%s)}-$$")"
    # Re-publish any still-open question after the command releases attention.
    rm -f "$question_file"
    report attention --kind command --command "$command_text" --request-id "$request_id"
    verdict="$("$pragma_cli" agent await-decision \
      --agent "$agent" --request-id "$request_id" --timeout "$approval_timeout" 2>/dev/null || true)"
    rmdir "$permission_lock" 2>/dev/null || true
    trap - 0
    [ "$(cat "$marker" 2>/dev/null || true)" = "$permission_token" ] || exit 0
    case "$verdict" in
      allow)
        report started
        printf '%s\n' '{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}'
        ;;
      deny)
        report started
        printf '%s\n' '{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Denied from Pragma"}}}'
        ;;
      *) : ;;
    esac
    ;;
esac

exit 0

import { execFileSync, spawn } from "node:child_process";
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { turnSnapshot } from "../hooks/questions";

const REPORT_SH = fileURLToPath(new URL("../hooks/report.sh", import.meta.url));
const TAB_ID = "tab-test";

let workdir: string;
let binDir: string;
let tmpEnvDir: string;
let logPath: string;

beforeEach(() => {
  workdir = mkdtempSync(join(tmpdir(), "pragma-codex-hook-"));
  binDir = join(workdir, "bin");
  tmpEnvDir = join(workdir, "tmp");
  logPath = join(workdir, "calls.log");
  mkdirSync(binDir, { recursive: true });
  mkdirSync(tmpEnvDir, { recursive: true });
  writeFileSync(
    join(binDir, "pragma-cli"),
    `#!/usr/bin/env sh\nprintf '%s\\n' "$*" >> "$PRAGMA_TEST_LOG"\nif [ -n "\${PRAGMA_TEST_REJECT_SESSION_ID:-}" ]; then\n  case " $* " in *" session-id "*) exit 2;; esac\nfi\nif [ -n "\${TMPDIR:-}" ] && [ -n "\${PRAGMA_TAB_ID:-}" ] && [ -f "$TMPDIR/pragma-cli-codex-$PRAGMA_TAB_ID.watcher" ]; then printf 'watcher-running\\n' >> "$PRAGMA_TEST_LOG"; fi\nif [ "$1 $2" = "agent await-decision" ]; then printf '%s' "\${PRAGMA_TEST_DECISION:-}"; fi\n`,
    { mode: 0o755 },
  );
});

afterEach(() => {
  const pid = watcherPid();
  if (pid !== undefined) {
    try {
      process.kill(pid);
    } catch {
      // Watcher already exited.
    }
  }
  rmSync(workdir, { recursive: true, force: true });
});

function run(
  event: string,
  options: {
    env?: Record<string, string>;
    socket?: boolean;
    stdin?: string;
    args?: string[];
  } = {},
): string[] {
  const env: Record<string, string> = {
    PATH: `${binDir}:${process.env.PATH ?? ""}`,
    TMPDIR: tmpEnvDir,
    PRAGMA_TAB_ID: TAB_ID,
    PRAGMA_TEST_LOG: logPath,
    PRAGMA_WATCH_INTERVAL: "0.1",
    ...options.env,
  };
  if (options.socket !== false) {
    env.PRAGMA_SERVER_SOCKET = join(workdir, "server.sock");
  }
  execFileSync("sh", [REPORT_SH, event, ...(options.args ?? [])], {
    env,
    input: options.stdin ?? "",
  });
  return calls();
}

function runRaw(event: string, stdin: string, decision = ""): string {
  const env: Record<string, string> = {
    PATH: `${binDir}:${process.env.PATH ?? ""}`,
    TMPDIR: tmpEnvDir,
    PRAGMA_TAB_ID: TAB_ID,
    PRAGMA_TEST_LOG: logPath,
    PRAGMA_SERVER_SOCKET: join(workdir, "server.sock"),
    PRAGMA_TEST_DECISION: decision,
  };
  return execFileSync("sh", [REPORT_SH, event], { env, input: stdin }).toString();
}

function calls(): string[] {
  if (!existsSync(logPath)) {
    return [];
  }
  return readFileSync(logPath, "utf8").trim().split("\n").filter(Boolean);
}

function reports(): string[] {
  return calls().filter((call) => call.startsWith("agent report "));
}

function messages(): Array<{ id: string; role: string; text: string; subAgentsActive: number }> {
  return calls()
    .filter((call) => call.startsWith("agent message "))
    .map((call) => JSON.parse(call.slice(call.indexOf("--payload ") + "--payload ".length)));
}

function markerPath(): string {
  return join(tmpEnvDir, `pragma-cli-codex-${TAB_ID}.active`);
}

function watcherPid(): number | undefined {
  const path = join(tmpEnvDir, `pragma-cli-codex-${TAB_ID}.watcher`);
  if (!existsSync(path)) {
    return undefined;
  }
  const pid = Number.parseInt(readFileSync(path, "utf8").trim(), 10);
  return Number.isNaN(pid) ? undefined : pid;
}

function transcript(lines: object[] = []): { path: string; input: string } {
  const path = join(workdir, `rollout-${Math.random().toString(36).slice(2)}.jsonl`);
  writeFileSync(
    path,
    lines.map((line) => JSON.stringify(line)).join("\n") + (lines.length ? "\n" : ""),
  );
  return {
    path,
    input: JSON.stringify({
      hook_event_name: "UserPromptSubmit",
      turn_id: "turn-1",
      transcript_path: path,
      prompt: "Fix auth",
    }),
  };
}

/**
 * The stdin JSON Codex sends for a SessionStart (with its `source`), the event
 * that announces startup, resume, clear, compact, and fork.
 */
function sessionStartPayload(sessionId: string, source = "startup"): string {
  return JSON.stringify({ hook_event_name: "SessionStart", session_id: sessionId, source });
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// The abort watcher polls in the background (PRAGMA_WATCH_INTERVAL=0.1s), so
// a fixed sleep before asserting on its output flakes under a loaded CI box.
// Poll for the expected state instead, capped by a generous timeout.
async function waitFor(predicate: () => boolean, timeoutMs = 5000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!predicate()) {
    if (Date.now() >= deadline) return;
    // eslint-disable-next-line no-await-in-loop -- poll until the detached shell writes its report.
    await sleep(20);
  }
}

describe("turnSnapshot", () => {
  const request = {
    type: "response_item",
    payload: {
      type: "function_call",
      name: "request_user_input_async",
      call_id: "ask",
      arguments: {
        questions: [{ title: "Choose", options: ["A", "B"] }, { title: "Why?" }],
      },
    },
  };

  it("keeps both questions after acceptance and ignores another turn's completion", async () => {
    const { path } = transcript([
      request,
      {
        type: "response_item",
        payload: { type: "function_call_output", call_id: "ask", output: { accepted: true } },
      },
      { type: "event_msg", payload: { type: "task_complete", turn_id: "old" } },
    ]);
    expect(await turnSnapshot(path, 0, "turn-1")).toMatchObject({
      requestId: "ask",
      questions: [
        { question: "Choose", options: [{ label: "A" }, { label: "B" }] },
        { question: "Why?", options: [] },
      ],
    });
  });

  it("drops a question that Codex rejected before showing it", async () => {
    const { path } = transcript([
      request,
      {
        type: "response_item",
        payload: { type: "function_call_output", call_id: "ask", output: '{"accepted":false}' },
      },
    ]);
    expect(await turnSnapshot(path, 0, "turn-1")).toBe("none");
  });
});

describe("report.sh", () => {
  it("no-ops outside Pragma", () => {
    expect(run("started", { socket: false })).toEqual([]);
    expect(existsSync(markerPath())).toBe(false);
  });

  it("clears stale state on session start", () => {
    run("started");
    expect(run("cleared")).toContain("agent report --agent codex cleared");
    expect(existsSync(markerPath())).toBe(false);
  });

  it("reports normal turn start and stop with the fallback reply", () => {
    // No transcript_path: the assistant reply must come from the Stop
    // payload's last_assistant_message, delivered before the stopped report.
    run("started", { stdin: JSON.stringify({ turn_id: "turn-1", prompt: "Fix auth" }) });
    run("stopped", {
      stdin: JSON.stringify({ turn_id: "turn-1", last_assistant_message: "# Fixed\n\n- auth" }),
    });
    expect(reports()).toEqual([
      "agent report --agent codex started",
      "agent report --agent codex session-name --name Fix auth",
      "agent report --agent codex stopped",
    ]);
    expect(messages()).toEqual([
      expect.objectContaining({ id: "codex-turn-1-user", role: "user", text: "Fix auth" }),
      expect.objectContaining({
        id: "codex-turn-1-assistant",
        role: "assistant",
        text: "# Fixed\n\n- auth",
      }),
    ]);
    const stopIndex = calls().findIndex((call) => call.endsWith("stopped"));
    const replyIndex = calls().findIndex((call) => call.includes("codex-turn-1-assistant"));
    expect(replyIndex).toBeLessThan(stopIndex);
    expect(existsSync(markerPath())).toBe(false);
  });

  it("derives the session name from only the first prompt", () => {
    run("started", {
      stdin: JSON.stringify({ turn_id: "turn-1", prompt: "Fix auth\nwith regression tests" }),
    });
    run("stopped", { stdin: JSON.stringify({ turn_id: "turn-1" }) });
    run("started", { stdin: JSON.stringify({ turn_id: "turn-2", prompt: "Second turn" }) });
    expect(reports().filter((call) => call.includes(" session-name "))).toEqual([
      "agent report --agent codex session-name --name Fix auth",
    ]);
  });

  it("marks a truncated session name with an ellipsis", () => {
    const prompt = "x".repeat(49);
    run("started", { stdin: JSON.stringify({ turn_id: "turn-1", prompt }) });
    expect(reports().filter((call) => call.includes(" session-name "))).toEqual([
      `agent report --agent codex session-name --name ${"x".repeat(47)}…`,
    ]);
  });

  it("derives a new session name after session clear", () => {
    run("started", { stdin: JSON.stringify({ turn_id: "turn-1", prompt: "First session" }) });
    run("cleared");
    run("started", { stdin: JSON.stringify({ turn_id: "turn-2", prompt: "Next session" }) });
    expect(reports().filter((call) => call.includes(" session-name "))).toEqual([
      "agent report --agent codex session-name --name First session",
      "agent report --agent codex session-name --name Next session",
    ]);
  });

  // Session tracking: the status-less `session-id` report Pragma stores so a
  // later launch can resume this exact Codex thread.
  describe("session id tracking", () => {
    function sessionIdCalls(): string[] {
      return reports().filter((call) => call.includes(" session-id "));
    }

    it("reports the conversation on SessionStart with no prompt", () => {
      // /new, codex resume, and fork all surface as SessionStart with the
      // thread id `codex resume <id>` accepts; no prompt needs to follow.
      expect(
        run("cleared", { stdin: sessionStartPayload("11111111-2222-3333-4444-555555555555") }),
      ).toEqual([
        "agent report --agent codex session-id --id 11111111-2222-3333-4444-555555555555",
        "agent report --agent codex cleared",
      ]);
    });

    it("reports each A-B-A switch, even with no title", () => {
      run("cleared", { stdin: sessionStartPayload("thread-a") });
      run("cleared", { stdin: sessionStartPayload("thread-b", "resume") });
      run("cleared", { stdin: sessionStartPayload("thread-a", "resume") });
      expect(sessionIdCalls()).toEqual([
        "agent report --agent codex session-id --id thread-a",
        "agent report --agent codex session-id --id thread-b",
        "agent report --agent codex session-id --id thread-a",
      ]);
    });

    it("reports the conversation from the first prompt when no SessionStart was seen", () => {
      // A plugin loaded mid-session still learns the id from user activity.
      run("started", {
        stdin: JSON.stringify({ turn_id: "turn-1", prompt: "Fix auth", session_id: "thread-a" }),
      });
      expect(reports()).toEqual([
        "agent report --agent codex session-id --id thread-a",
        "agent report --agent codex started",
        "agent report --agent codex session-name --name Fix auth",
      ]);
    });

    it("never reports a subagent's session id", () => {
      run("started");
      run("subagent-start", {
        stdin: JSON.stringify({ agent_id: "child-1", session_id: "thread-a", turn_id: "turn-1" }),
      });
      run("subagent-stop", {
        stdin: JSON.stringify({ agent_id: "child-1", session_id: "thread-a", turn_id: "turn-1" }),
      });
      expect(sessionIdCalls()).toEqual([]);
    });

    it("keeps the tracked conversation across child and stale turn events", () => {
      run("started", {
        stdin: JSON.stringify({ turn_id: "turn-1", prompt: "one", session_id: "thread-a" }),
      });
      run("cleared", { stdin: sessionStartPayload("thread-b", "clear") });
      // The old thread's child stop and a stopped hook with no live marker
      // must not move the tracked conversation back.
      run("subagent-stop", {
        stdin: JSON.stringify({ agent_id: "child", session_id: "thread-a" }),
      });
      run("stopped", {
        stdin: JSON.stringify({
          hook_event_name: "Stop",
          turn_id: "turn-1",
          session_id: "thread-b",
        }),
      });
      expect(sessionIdCalls()).toEqual([
        "agent report --agent codex session-id --id thread-a",
        "agent report --agent codex session-id --id thread-b",
      ]);
    });

    it("keeps statuses flowing when the installed CLI rejects session-id", () => {
      // A legacy CLI exits nonzero on the unknown subcommand; the status-less
      // report is best-effort and must never block statuses.
      run("started", {
        env: { PRAGMA_TEST_REJECT_SESSION_ID: "1" },
        stdin: JSON.stringify({ turn_id: "turn-1", prompt: "Fix auth", session_id: "thread-a" }),
      });
      run("stopped", {
        env: { PRAGMA_TEST_REJECT_SESSION_ID: "1" },
        stdin: JSON.stringify({ turn_id: "turn-1", session_id: "thread-a" }),
      });
      expect(reports()).toEqual([
        "agent report --agent codex session-id --id thread-a",
        "agent report --agent codex started",
        "agent report --agent codex session-name --name Fix auth",
        "agent report --agent codex stopped",
      ]);
    });
  });

  it("streams transcript assistant markdown during the turn and never duplicates it on stop", async () => {
    const current = transcript();
    run("started", { stdin: current.input });
    appendFileSync(
      current.path,
      `${JSON.stringify({
        type: "event_msg",
        payload: { type: "agent_message", message: "Interim: reading **files**." },
      })}\n`,
    );
    await waitFor(() => messages().length > 1);
    expect(messages().at(-1)).toEqual(
      expect.objectContaining({
        id: "codex-turn-1-assistant-000",
        role: "assistant",
        text: "Interim: reading **files**.",
      }),
    );
    expect(reports()).toEqual([
      "agent report --agent codex started",
      "agent report --agent codex session-name --name Fix auth",
    ]);

    // The final reply lands in the transcript just before Stop fires; the stop
    // handler must sync it (watcher may not have polled yet) exactly once and
    // must not re-send last_assistant_message through the fallback path.
    const reply = "# Result\n\n- one\n- two\n\n```bash\necho hi\n```";
    appendFileSync(
      current.path,
      `${JSON.stringify({ type: "event_msg", payload: { type: "agent_message", message: reply } })}\n`,
    );
    run("stopped", {
      stdin: JSON.stringify({
        turn_id: "turn-1",
        transcript_path: current.path,
        last_assistant_message: reply,
      }),
    });
    const assistant = messages().filter((message) => message.role === "assistant");
    expect(assistant).toEqual([
      expect.objectContaining({ id: "codex-turn-1-assistant-000" }),
      expect.objectContaining({ id: "codex-turn-1-assistant-001", text: reply }),
    ]);
    expect(reports().at(-1)).toBe("agent report --agent codex stopped");
  });

  it("waits for an in-flight watcher delivery before reporting stopped", async () => {
    const current = transcript();
    writeFileSync(
      join(binDir, "pragma-cli"),
      `#!/usr/bin/env sh
case "$*" in
  *codex-turn-1-assistant-000*)
    touch "$TMPDIR/delivering"
    sleep 0.75
    ;;
esac
printf '%s\\n' "$*" >> "$PRAGMA_TEST_LOG"
`,
      { mode: 0o755 },
    );
    run("started", { stdin: current.input });
    appendFileSync(
      current.path,
      JSON.stringify({ type: "event_msg", payload: { type: "agent_message", message: "Done" } }) +
        "\n",
    );
    const delivering = () => existsSync(join(tmpEnvDir, "delivering"));
    await waitFor(delivering);
    expect(delivering()).toBe(true);
    run("stopped", { stdin: current.input });
    expect(messages().filter((message) => message.role === "assistant")).toEqual([
      expect.objectContaining({ id: "codex-turn-1-assistant-000", text: "Done" }),
    ]);
    expect(calls().at(-1)).toBe("agent report --agent codex stopped");
  });

  it("finishes a turn when a dead hook left its sync lock behind", () => {
    const stdin = JSON.stringify({ turn_id: "orphaned" });
    run("started", { stdin });
    const lock = join(tmpEnvDir, `pragma-cli-codex-${TAB_ID}.sync-orphaned`);
    mkdirSync(lock);
    writeFileSync(join(lock, "pid"), "2147483647");
    run("stopped", { stdin });
    expect(reports().at(-1)).toBe("agent report --agent codex stopped");
    expect(existsSync(lock)).toBe(false);
  });

  it("does not emit stopped without a prior start", () => {
    expect(run("stopped")).toEqual([]);
  });

  it("reasserts running after a tool completes", () => {
    run("started");
    run("running");
    expect(reports()).toEqual([
      "agent report --agent codex started",
      "agent report --agent codex started",
    ]);
  });

  it("tracks subagents so parent stop cannot finish early", () => {
    run("started");
    run("subagent-start", { stdin: JSON.stringify({ agent_id: "child-1" }) });
    expect(messages()).toContainEqual(
      expect.objectContaining({
        role: "system",
        text: "Codex started a subagent",
        subAgentsActive: 1,
      }),
    );
    run("stopped");
    expect(reports()).not.toContain("agent report --agent codex stopped");
    expect(existsSync(markerPath())).toBe(true);

    run("subagent-stop", { stdin: JSON.stringify({ agent_id: "child-1" }) });
    run("stopped");
    expect(reports().at(-1)).toBe("agent report --agent codex stopped");
  });

  it("reports command attention and returns allow", () => {
    run("started");
    const output = runRaw(
      "permission",
      JSON.stringify({
        turn_id: "turn-1",
        tool_name: "Bash",
        tool_input: { command: "bun test" },
      }),
      "allow",
    );
    expect(JSON.parse(output)).toEqual({
      hookSpecificOutput: {
        hookEventName: "PermissionRequest",
        decision: { behavior: "allow" },
      },
    });
    expect(reports()[1]).toMatch(
      /^agent report --agent codex attention --kind command --command Bash bun test --request-id codex-/,
    );
    expect(reports().at(-1)).toBe("agent report --agent codex started");
  });

  it("returns deny with a reason", () => {
    run("started");
    const output = runRaw(
      "permission",
      JSON.stringify({ tool_name: "apply_patch", tool_input: { command: "patch" } }),
      "deny",
    );
    expect(JSON.parse(output)).toEqual({
      hookSpecificOutput: {
        hookEventName: "PermissionRequest",
        decision: { behavior: "deny", message: "Denied from Pragma" },
      },
    });
  });

  it("defers to native approval UI after timeout", () => {
    run("started");
    const output = runRaw(
      "permission",
      JSON.stringify({ tool_name: "Bash", tool_input: { command: "bun test" } }),
    );
    expect(output).toBe("");
  });

  it.each(["auto_review", "guardian_subagent"])(
    "defers to %s without publishing command attention",
    (reviewer) => {
      const current = transcript([
        { type: "turn_context", payload: { turn_id: "turn-1", approvals_reviewer: reviewer } },
      ]);
      run("started");
      const output = runRaw(
        "permission",
        JSON.stringify({
          turn_id: "turn-1",
          transcript_path: current.path,
          tool_name: "Bash",
          tool_input: { command: "bun test" },
        }),
      );
      expect(output).toBe("");
      expect(reports()).toEqual(["agent report --agent codex started"]);
      expect(calls().some((call) => call.includes("await-decision"))).toBe(false);
    },
  );

  it("does not reuse an automatic reviewer from an earlier turn", () => {
    const current = transcript([
      { type: "turn_context", payload: { turn_id: "old-turn", approvals_reviewer: "auto_review" } },
      { type: "turn_context", payload: { turn_id: "turn-1", approvals_reviewer: "user" } },
    ]);
    appendFileSync(current.path, '\n{"type":');
    run("started");
    const output = runRaw(
      "permission",
      JSON.stringify({
        turn_id: "turn-1",
        transcript_path: current.path,
        tool_name: "Bash",
      }),
      "allow",
    );
    expect(JSON.parse(output).hookSpecificOutput.decision.behavior).toBe("allow");
    expect(reports()[1]).toContain(" attention ");
  });

  it("ignores a decision when a different turn has taken ownership", () => {
    run("started", { stdin: JSON.stringify({ turn_id: "old-turn" }) });
    writeFileSync(
      join(binDir, "pragma-cli"),
      `#!/usr/bin/env sh
printf '%s\\n' "$*" >> "$PRAGMA_TEST_LOG"
if [ "$1 $2" = "agent await-decision" ]; then
  printf 'new-turn' > "$TMPDIR/pragma-cli-codex-$PRAGMA_TAB_ID.active"
  printf 'allow'
fi
`,
      { mode: 0o755 },
    );
    expect(runRaw("permission", JSON.stringify({ tool_name: "Bash" }))).toBe("");
    expect(reports().filter((report) => report.endsWith(" started"))).toHaveLength(1);
    expect(existsSync(join(tmpEnvDir, `pragma-cli-codex-${TAB_ID}.approval-old-turn`))).toBe(false);
  });

  it("queues concurrent approvals and preserves attention until each decision", async () => {
    writeFileSync(
      join(binDir, "pragma-cli"),
      `#!/usr/bin/env sh
printf '%s\\n' "$*" >> "$PRAGMA_TEST_LOG"
if [ "$1 $2" = "agent await-decision" ]; then
  while [ ! -f "$PRAGMA_TEST_DECISION_FILE" ]; do sleep 0.02; done
  cat "$PRAGMA_TEST_DECISION_FILE"
fi
`,
      { mode: 0o755 },
    );
    run("started", { stdin: JSON.stringify({ turn_id: "parallel-turn" }) });
    const launch = (command: string) => {
      const decisionFile = join(workdir, command);
      const child = spawn("sh", [REPORT_SH, "permission"], {
        env: {
          PATH: `${binDir}:${process.env.PATH ?? ""}`,
          TMPDIR: tmpEnvDir,
          PRAGMA_TAB_ID: TAB_ID,
          PRAGMA_TEST_LOG: logPath,
          PRAGMA_SERVER_SOCKET: join(workdir, "server.sock"),
          PRAGMA_TEST_DECISION_FILE: decisionFile,
          PRAGMA_WATCH_INTERVAL: "0.02",
        },
      });
      let output = "";
      child.stdout.on("data", (data) => {
        output += data.toString();
      });
      const finished = new Promise<string>((resolve, reject) => {
        child.on("error", reject);
        child.on("close", () => resolve(output));
      });
      child.stdin.end(JSON.stringify({ tool_name: "Bash", tool_input: { command } }));
      return { decisionFile, finished };
    };
    const first = launch("first");
    let second: ReturnType<typeof launch> | undefined;
    const attention = () => reports().filter((report) => report.includes(" attention "));
    try {
      await waitFor(() => attention().length === 1);
      expect(attention()).toHaveLength(1);
      second = launch("second");
      run("running");
      run("subagent-start", { stdin: JSON.stringify({ agent_id: "child" }) });
      expect(reports().at(-1)).toContain(" attention ");
      expect(attention()).toHaveLength(1);

      writeFileSync(first.decisionFile, "allow");
      expect(JSON.parse(await first.finished).hookSpecificOutput.decision.behavior).toBe("allow");
      await waitFor(() => attention().length === 2);
      expect(attention()).toHaveLength(2);
      expect(attention()[0]).not.toBe(attention()[1]);
      run("running");
      expect(reports().at(-1)).toContain(" attention ");

      writeFileSync(second.decisionFile, "deny");
      expect(JSON.parse(await second.finished).hookSpecificOutput.decision.behavior).toBe("deny");
      expect(reports().at(-1)).toBe("agent report --agent codex started");
    } finally {
      writeFileSync(first.decisionFile, "deny");
      if (second) writeFileSync(second.decisionFile, "deny");
      await Promise.all([first.finished, second?.finished]);
    }
  });

  it("keeps an async question through acknowledgement, tools and compaction until a reply", async () => {
    const current = transcript();
    const session_id = "thread";
    run("started", { stdin: JSON.stringify({ ...JSON.parse(current.input), session_id }) });
    const append = (payload: object) =>
      appendFileSync(current.path, JSON.stringify({ type: "response_item", payload }) + "\n");
    const call_id = "call-async";
    append({
      type: "function_call",
      name: "request_user_input_async",
      call_id,
      arguments: JSON.stringify({ questions: [{ title: "Which?", options: ["A", "B"] }] }),
    });
    append({ type: "function_call_output", call_id, output: '{"accepted":true}' });
    await waitFor(() => reports().at(-1)?.includes(" attention ") ?? false);
    run("cleared", { stdin: sessionStartPayload(session_id, "compact") });
    run("running");
    run("subagent-start", { stdin: JSON.stringify({ agent_id: "child" }) });
    run("subagent-stop", { stdin: JSON.stringify({ agent_id: "child" }) });
    expect(reports().at(-1)).toBe(
      'agent report --agent codex attention --kind question --question Which? --options [{"label":"A"},{"label":"B"}] --request-id call-async',
    );
    append({ type: "message", role: "user", content: [{ type: "input_text", text: "A" }] });
    await waitFor(() => reports().at(-1) === "agent report --agent codex started");
    expect(reports().at(-1)).toBe("agent report --agent codex started");
    expect(reports().filter((line) => line.includes(" attention "))).toHaveLength(1);
  });

  it("watches a late rollout and recovers a missed Stop only for the active turn", async () => {
    const current = transcript();
    rmSync(current.path);
    run("started", { stdin: current.input });
    run("stopped", { stdin: JSON.stringify({ turn_id: "older" }) });
    expect(existsSync(markerPath())).toBe(true);
    const appendEvent = (type: string, turn_id: string) =>
      appendFileSync(
        current.path,
        JSON.stringify({ type: "event_msg", payload: { type, turn_id } }) + "\n",
      );
    appendEvent("turn_aborted", "old");
    appendEvent("task_complete", "old");
    appendFileSync(
      current.path,
      JSON.stringify({
        type: "event_msg",
        payload: {
          type: "agent_message",
          message: "Finished",
        },
      }) + "\n",
    );
    await waitFor(() => messages().some((message) => message.text === "Finished"));
    expect(existsSync(markerPath())).toBe(true);
    appendEvent("task_complete", "turn-1");
    await waitFor(() => reports().at(-1)?.endsWith(" stopped") ?? false);
    expect(reports().at(-1)).toBe("agent report --agent codex stopped");
    expect(existsSync(markerPath())).toBe(false);
  });

  it("retries an undelivered question even when no new rollout bytes arrive", async () => {
    const current = transcript();
    writeFileSync(
      join(binDir, "pragma-cli"),
      `#!/usr/bin/env sh
if [ "$5" = "attention" ] && [ ! -f "$TMPDIR/retried" ]; then
  touch "$TMPDIR/retried"
  exit 1
fi
printf '%s\\n' "$*" >> "$PRAGMA_TEST_LOG"
`,
      { mode: 0o755 },
    );
    run("started", { stdin: current.input });
    appendFileSync(
      current.path,
      JSON.stringify({
        type: "response_item",
        payload: {
          type: "function_call",
          name: "request_user_input_async",
          call_id: "retry",
          arguments: { questions: [{ title: "Any constraints?" }] },
        },
      }) + "\n",
    );
    await waitFor(() => reports().at(-1)?.includes(" attention ") ?? false);
    expect(existsSync(join(tmpEnvDir, "retried"))).toBe(true);
    expect(reports().at(-1)).toBe(
      "agent report --agent codex attention --kind question --question Any constraints? --options [] --request-id retry",
    );
  });

  it("reports a transcript question and resumes after its answer", async () => {
    const current = transcript();
    run("started", { stdin: current.input });
    appendFileSync(
      current.path,
      `${JSON.stringify({
        type: "response_item",
        payload: {
          type: "function_call",
          name: "request_user_input",
          call_id: "call-question-1",
          arguments: JSON.stringify({
            questions: [
              {
                id: "color",
                header: "Color",
                question: "Choose Red or Blue?",
                options: [
                  { label: "Red", description: "Warm" },
                  { label: "Blue", description: "Cool" },
                ],
              },
            ],
          }),
        },
      })}\n`,
    );
    await waitFor(() => reports().at(-1)?.includes(" attention ") ?? false);
    expect(reports().at(-1)).toBe(
      'agent report --agent codex attention --kind question --question Choose Red or Blue? --options [{"label":"Red","description":"Warm"},{"label":"Blue","description":"Cool"}] --request-id call-question-1',
    );

    appendFileSync(
      current.path,
      `${JSON.stringify({
        type: "response_item",
        payload: {
          type: "function_call_output",
          call_id: "call-question-1",
          output: JSON.stringify({ answers: { color: { answers: ["Red"] } } }),
        },
      })}\n`,
    );
    await waitFor(() => reports().at(-1) === "agent report --agent codex started");
    expect(reports().at(-1)).toBe("agent report --agent codex started");
  });

  it("reports multi-question requests as one attention with --questions", async () => {
    const current = transcript();
    run("started", { stdin: current.input });
    appendFileSync(
      current.path,
      `${JSON.stringify({
        type: "response_item",
        payload: {
          type: "function_call",
          name: "request_user_input",
          call_id: "call-multi",
          arguments: JSON.stringify({
            questions: [
              { id: "one", question: "First?", options: [{ label: "A" }] },
              { id: "two", question: "Second?", options: [{ label: "B" }] },
            ],
          }),
        },
      })}\n`,
    );
    await waitFor(() => reports().at(-1)?.includes(" attention ") ?? false);
    expect(reports().at(-1)).toBe(
      'agent report --agent codex attention --kind question --questions [{"question":"First?","options":[{"label":"A"}]},{"question":"Second?","options":[{"label":"B"}]}] --request-id call-multi',
    );
  });

  it("reports a code-mode question from an exec custom tool call (Codex 0.153+)", async () => {
    const current = transcript();
    run("started", { stdin: current.input });
    const args = {
      questions: [
        { id: "color", question: "Which color?", options: [{ label: "Red" }, { label: "Blue" }] },
      ],
    };
    appendFileSync(
      current.path,
      `${JSON.stringify({
        type: "response_item",
        payload: {
          type: "custom_tool_call",
          name: "exec",
          call_id: "call-code-mode",
          input: `const r = await tools.request_user_input(${JSON.stringify(args)});\ntext(JSON.stringify(r));\n`,
        },
      })}\n`,
    );
    await waitFor(() => reports().at(-1)?.includes(" attention ") ?? false);
    expect(reports().at(-1)).toBe(
      'agent report --agent codex attention --kind question --question Which color? --options [{"label":"Red"},{"label":"Blue"}] --request-id call-code-mode',
    );

    appendFileSync(
      current.path,
      `${JSON.stringify({
        type: "response_item",
        payload: { type: "custom_tool_call_output", call_id: "call-code-mode", output: [] },
      })}\n`,
    );
    await waitFor(() => reports().at(-1) === "agent report --agent codex started");
  });

  it("streams item_completed AgentMessage records (Codex 0.153+)", async () => {
    const current = transcript();
    run("started", { stdin: current.input });
    appendFileSync(
      current.path,
      `${JSON.stringify({
        type: "event_msg",
        payload: {
          type: "item_completed",
          item: {
            type: "AgentMessage",
            content: [{ type: "Text", text: "Reading the **app**." }],
            phase: "commentary",
          },
        },
      })}\n`,
    );
    await waitFor(() => messages().some((message) => message.role === "assistant"));
    expect(messages().find((message) => message.role === "assistant")).toEqual(
      expect.objectContaining({
        id: "codex-turn-1-assistant-000",
        text: "Reading the **app**.",
      }),
    );
  });

  it("abort watcher clears current turn", async () => {
    const current = transcript();
    run("started", { stdin: current.input });
    appendFileSync(
      current.path,
      `${JSON.stringify({ type: "event_msg", payload: { type: "turn_aborted" } })}\n`,
    );
    await waitFor(() => reports().at(-1) === "agent report --agent codex cleared");
    expect(reports()).toEqual([
      "agent report --agent codex started",
      "agent report --agent codex session-name --name Fix auth",
      "agent report --agent codex cleared",
    ]);
    expect(existsSync(markerPath())).toBe(false);
  });

  it("abort watcher ignores a prior turn marker", async () => {
    const current = transcript([{ type: "event_msg", payload: { type: "turn_aborted" } }]);
    run("started", { stdin: current.input });
    await sleep(350);
    expect(reports()).toEqual([
      "agent report --agent codex started",
      "agent report --agent codex session-name --name Fix auth",
    ]);
    expect(existsSync(markerPath())).toBe(true);
  });

  it("starts the abort watcher before reporting running", () => {
    const current = transcript();
    run("started", { stdin: current.input });
    const log = calls();
    // The watcher must be spawned before the slow pragma-cli reports: Codex
    // kills the in-flight UserPromptSubmit hook when a turn is aborted, so a
    // watcher started only at the end of the handler never runs for a fast
    // abort and the `turn_aborted` marker is never scanned.
    const firstReport = log.indexOf("agent report --agent codex started");
    expect(firstReport).toBeGreaterThanOrEqual(0);
    expect(log[firstReport + 1]).toBe("watcher-running");
  });
});

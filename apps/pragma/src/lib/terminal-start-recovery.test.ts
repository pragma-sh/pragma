import { describe, expect, it } from "vitest";

import {
  isTransientTerminalStartError,
  TERMINAL_START_RETRY_BASE_MS,
  TERMINAL_START_RETRY_MAX_MS,
  terminalStartRetryDelayMs,
} from "./terminal-start-recovery";

describe("isTransientTerminalStartError", () => {
  it.each([
    "daemon error: rpc error Internal: plugins operation failed: timed out waiting for plugin catalog",
    "io error: Connection refused (os error 61)",
    "daemon error: protocol error: io error: failed to fill whole buffer",
    "daemon error: server is not reachable and this endpoint has no local bootstrap",
    "daemon error: agent session restore task failed: task was cancelled",
    "io error: Broken pipe (os error 32)",
  ])("retries %s", (message) => {
    expect(isTransientTerminalStartError(new Error(message))).toBe(true);
  });

  it.each([
    "daemon error: server error: cwd /gone does not exist",
    "daemon error: rpc error InvalidPayload: missing tabId",
    "daemon error: remote host 'box' is not connected",
    "invalid input: unknown worktree",
  ])("does not retry %s", (message) => {
    expect(isTransientTerminalStartError(message)).toBe(false);
  });
});

const midpoint = () => 0.5;

describe("terminalStartRetryDelayMs", () => {
  it("doubles from the base delay and stays under the cap", () => {
    expect(terminalStartRetryDelayMs(1, midpoint)).toBe(TERMINAL_START_RETRY_BASE_MS);
    expect(terminalStartRetryDelayMs(2, midpoint)).toBe(TERMINAL_START_RETRY_BASE_MS * 2);
    expect(terminalStartRetryDelayMs(50, () => 1)).toBe(TERMINAL_START_RETRY_MAX_MS);
  });

  it("jitters by at most a quarter either way", () => {
    expect(terminalStartRetryDelayMs(1, () => 0)).toBe(TERMINAL_START_RETRY_BASE_MS * 0.75);
    expect(terminalStartRetryDelayMs(1, () => 0.999)).toBeLessThanOrEqual(
      TERMINAL_START_RETRY_BASE_MS * 1.25,
    );
  });
});

/** `pragma-plugins` host-side sidecar: resolves the agent catalog + icon assets. */
import { readStdinLines } from "@pragma-sh/sidecar-kit";

import { PluginsHost } from "./host";

function emit(event: Record<string, unknown>): void {
  process.stdout.write(`${JSON.stringify(event)}\n`);
}

/**
 * A plugin bug that escapes its own promise chain must never kill the host
 * silently (every catalog consumer would then wait on a dead child), so both
 * are reported — with the stack, since nothing else will show where it came
 * from — and the process keeps serving.
 */
function reportUncaught(kind: string, error: unknown): void {
  const detail = error instanceof Error ? (error.stack ?? error.message) : String(error);
  emit({ type: "error", error: `${kind}: ${detail}` });
}

process.on("unhandledRejection", (error) => reportUncaught("unhandled rejection", error));
process.on("uncaughtException", (error) => reportUncaught("uncaught exception", error));

const host = new PluginsHost({ emit });
readStdinLines(
  (line) => host.handleLine(line),
  () => process.exit(0),
);
emit({ type: "ready" });
process.stdin.resume();

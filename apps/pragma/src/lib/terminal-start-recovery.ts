import { errorMessage } from "@/lib/errors";

/**
 * Policy for recovering a terminal whose PTY could not be started or attached.
 *
 * The host server can be briefly unavailable — replaced after an update or a
 * crash, still starting, or busy behind a slow sidecar (the plugin catalog,
 * say). Those failures are worth retrying on their own; a request the server
 * understood and refused (a bad cwd, an unknown session shape) is not, and
 * retrying it would only repeat the same message. Either way the tab is left
 * recoverable: {@link TerminalManager} offers a manual retry once automatic
 * retries are exhausted or the failure was permanent.
 */

/** Automatic retries for a transient start failure before the tab asks the user. */
export const TERMINAL_START_MAX_RETRIES = 8;
/** First automatic retry delay; later ones double up to {@link TERMINAL_START_RETRY_MAX_MS}. */
export const TERMINAL_START_RETRY_BASE_MS = 500;
/** Ceiling for one automatic retry delay. */
export const TERMINAL_START_RETRY_MAX_MS = 10_000;
/**
 * A stream that stayed connected at least this long counts as healthy, so its
 * disconnect reconnects immediately. A shorter-lived stream (a server that
 * accepts and then drops every connection) reconnects with backoff instead of
 * in a hot loop.
 */
export const TERMINAL_STABLE_CONNECTION_MS = 5_000;

/**
 * Wording of failures that mean the host server could not be reached or did
 * not finish the request, as opposed to one it answered and refused. The
 * backend serializes every error as its display string (`AppError` → `String`),
 * so the wording is the only signal; the prefixes below are `pragma-client`'s
 * `ClientError` and the desktop's `AppError` display formats.
 */
const TRANSIENT_ERROR_PATTERNS: readonly RegExp[] = [
  // `AppError::Io` and `ClientError::Io` / `ClientError::Protocol`: the socket
  // could not be opened, or the frame stream broke mid-request.
  /^io error:/i,
  /daemon error: (?:io|protocol) error:/i,
  // `ClientError::NoBootstrap`: the local socket is not answering right now.
  /server is not reachable/i,
  // `ProtocolErrorCode::Internal`: the server hit a failure of its own (a
  // sidecar timed out, typically the plugin catalog), not a bad request.
  /rpc error Internal:/,
  // A `spawn_blocking` task that died, or a request the server never finished.
  /task failed/i,
  /timed out/i,
  /connection (?:refused|reset|aborted)/i,
  /broken pipe/i,
  /failed to fill whole buffer/i,
  /unexpected (?:end of file|eof)/i,
  /hung up|hang-up/i,
];

/**
 * True when a start/attach failure is worth retrying automatically: the host
 * server was unreachable, restarting, or failed internally. Anything else —
 * including an unknown failure — is permanent, and the tab offers a manual
 * retry instead of repeating it on a timer.
 */
export function isTransientTerminalStartError(cause: unknown): boolean {
  const message = errorMessage(cause);
  return TRANSIENT_ERROR_PATTERNS.some((pattern) => pattern.test(message));
}

/**
 * Delay before automatic retry `attempt` (1-based): exponential from
 * {@link TERMINAL_START_RETRY_BASE_MS}, capped at
 * {@link TERMINAL_START_RETRY_MAX_MS}, with ±25% jitter so the tabs a server
 * restart disconnected together do not all reconnect in the same instant.
 */
export function terminalStartRetryDelayMs(attempt: number, random: () => number = Math.random) {
  const exponent = Math.max(0, attempt - 1);
  const base = Math.min(TERMINAL_START_RETRY_MAX_MS, TERMINAL_START_RETRY_BASE_MS * 2 ** exponent);
  const jitter = 0.75 + random() * 0.5;
  return Math.round(Math.min(TERMINAL_START_RETRY_MAX_MS, base * jitter));
}

/** The in-place status line shown while a transient failure is retried. */
export function terminalRetryStatusLine(cause: unknown, attempt: number, delayMs: number): string {
  const seconds = Math.max(1, Math.round(delayMs / 1000));
  return `[pragma: terminal server unavailable (${errorMessage(cause)}); retrying in ${seconds}s, attempt ${attempt}/${TERMINAL_START_MAX_RETRIES}]`;
}

/** Shown once a tab stops retrying on its own; Enter starts a fresh attempt. */
export const TERMINAL_MANUAL_RETRY_PROMPT = "[pragma: press Enter to retry]";

import type { Api, Model } from "@earendil-works/pi-ai";

import { CODEX_CATALOG, type ModelKind } from "./constants.ts";

/**
 * How far a failed attempt generalizes.
 *
 * - `model` — this model refused the request (unsupported model id, context
 *   overflow, a bad request); a sibling model on the same provider may work.
 * - `provider` — the credential or the account is the problem (auth, quota,
 *   billing), so every other model behind it will fail exactly the same way.
 *
 * The distinction is what keeps the fallback loop from spending twenty serial
 * round-trips proving that one expired key is still expired.
 */
export type FailureScope = "model" | "provider";

/** One failed candidate attempt. */
export interface AttemptFailure {
  provider: string;
  modelId: string;
  /** A short explanation or the provider's length-capped message. */
  message: string;
  scope: FailureScope;
}

// pi flattens HTTP errors to text, sometimes including a prefixed JSON
// envelope. Inspect the complete message before truncating it for display.
const AUTH_PATTERNS = [
  /\b401\b|unauthorized|authentication|credentials|invalid_grant|re-?authenticate/i,
  /(?:invalid|incorrect|missing|no)[ _-]api[ _-]key|api[ _-]key[ _-]invalid/i,
  /(?:expired|invalid|revoked)[ _-](?:access[ _-]|refresh[ _-])?token/i,
  /token.{0,30}(?:expired|invalid|revoked|reused)|failed to (?:refresh|extract accountId)/i,
  /session (?:has )?expired|please (?:log|sign) in again/i,
];

const MODEL_ACCESS_PATTERNS = [
  /model_not_(?:found|in_accessible_catalog)|unsupported_model|model_access_denied/i,
  /model.{0,100}(?:not (?:available|supported|found|included|enabled|allowed)|unavailable|does not exist|deprecated|retired)/i,
  /(?:no|do not have|does not have|denied) access to (?:the |this )?model/i,
];

const ACCOUNT_PATTERN =
  /\b(?:402|429)\b|quota|usage[ _-]limit|rate.?limit|insufficient (?:credit|balance|funds)|payment required/i;

/** Longest provider message kept per failure; enough to name the cause. */
const MAX_MESSAGE_CHARS = 240;

/** Recovery instructions shared by catalog discovery and failed prompts. */
export function authenticationMessage(provider?: string): string {
  const action =
    provider === CODEX_CATALOG.provider
      ? "Sign in to Codex again in Settings → AI."
      : "Sign in again or update your API key in Settings → AI.";
  return `Authentication failed. ${action}`;
}

function failureDetails(
  error: unknown,
  provider?: string,
): Pick<AttemptFailure, "scope" | "message"> {
  const raw = error instanceof Error ? error.message : String(error);
  const text = raw.replace(/\s+/g, " ").trim();
  const message = text.length > MAX_MESSAGE_CHARS ? `${text.slice(0, MAX_MESSAGE_CHARS)}…` : text;
  if (ACCOUNT_PATTERN.test(text)) return { scope: "provider", message };
  if (AUTH_PATTERNS.some((pattern) => pattern.test(text))) {
    return { scope: "provider", message: authenticationMessage(provider) };
  }
  // A 403 for one model need not rule out siblings on the same plan.
  if (MODEL_ACCESS_PATTERNS.some((pattern) => pattern.test(text))) {
    return {
      scope: "model",
      message:
        "This model is unavailable on your current plan. Check model access or connect another provider in Settings → AI.",
    };
  }
  return { scope: /\b403\b/.test(text) ? "provider" : "model", message };
}

/** Whether the failure rules out the whole provider or only one model. */
export function classifyFailure(error: unknown): FailureScope {
  return failureDetails(error).scope;
}

/** Record one candidate's failure, classified for the fallback loop. */
export function describeFailure(model: Model<Api>, error: unknown): AttemptFailure {
  const details = failureDetails(error, model.provider);
  return { provider: model.provider, modelId: model.id, ...details };
}

/** Keep one reason per provider, preferring account failures over earlier model misses. */
function providerDetails(failures: readonly AttemptFailure[]): string {
  const reasons = new Map<string, AttemptFailure>();
  for (const failure of failures) {
    const previous = reasons.get(failure.provider);
    if (!previous || (previous.scope === "model" && failure.scope === "provider")) {
      reasons.set(failure.provider, failure);
    }
  }
  return [...reasons.values()]
    .map(({ provider, modelId, message }) => {
      const label = provider === CODEX_CATALOG.provider ? "Codex" : provider;
      return `${label} (${modelId}): ${message}`;
    })
    .join(" ");
}

/** Raised when no model answered within the tier's attempt budget. */
export class NoWorkingModelError extends Error {
  readonly failures: readonly AttemptFailure[];

  constructor(modelKind: ModelKind, failures: readonly AttemptFailure[]) {
    const detail = providerDetails(failures);
    super(`No ${modelKind} model responded. ${detail}`.trim());
    this.name = "NoWorkingModelError";
    this.failures = failures;
  }
}

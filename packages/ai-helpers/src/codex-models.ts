import type { Api, Model } from "@earendil-works/pi-ai";
import type { AuthStorage } from "@earendil-works/pi-coding-agent";

import { CODEX_CATALOG, PICK_MODEL } from "./constants.ts";
import { insightFor, type ModelInsights } from "./model-insights.ts";
import { priceCeiling } from "./pick-model.ts";
import { type AttemptFailure, authenticationMessage } from "./run-failure.ts";

interface CodexCatalog {
  models: unknown[];
  failure?: AttemptFailure;
}

function rejectedLogin(): CodexCatalog {
  const { provider } = CODEX_CATALOG;
  return {
    models: [],
    failure: {
      provider,
      modelId: "catalog",
      scope: "provider",
      message: authenticationMessage(provider),
    },
  };
}

function isCodex(model: Model<Api>): boolean {
  return (
    model.provider === CODEX_CATALOG.provider &&
    model.api === "openai-codex-responses" &&
    model.baseUrl === CODEX_CATALOG.baseUrl
  );
}

/**
 * Discover models with the same OAuth identity pi will use for inference. The
 * Codex CLI's cache can belong to a different account. Never forward tokens to
 * custom endpoints or follow redirects. Transient failures leave pi's list intact.
 */
export async function loadCodexCatalog(
  models: readonly Model<Api>[],
  auth: AuthStorage,
): Promise<CodexCatalog | null> {
  const { provider, baseUrl, clientVersion, timeoutMs } = CODEX_CATALOG;
  if (!models.some(isCodex) || auth.get(provider)?.type !== "oauth") return null;
  try {
    // Let pi refresh under its normal lock, then read the updated account id.
    const token = await auth.getApiKey(provider, { includeFallback: false });
    const credential = auth.get(provider);
    if (!token) return rejectedLogin();
    if (credential?.type !== "oauth" || credential.access !== token) return null;
    const headers = new Headers({ Authorization: `Bearer ${token}`, originator: "pi" });
    if (typeof credential.accountId === "string" && credential.accountId) {
      headers.set("ChatGPT-Account-Id", credential.accountId);
    }
    const response = await fetch(`${baseUrl}/codex/models?client_version=${clientVersion}`, {
      headers,
      redirect: "error",
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (response.status === 401) return rejectedLogin();
    const body: unknown = response.ok ? await response.json() : null;
    return isRecord(body) && Array.isArray(body.models) ? { models: body.models } : null;
  } catch {
    // The prompt itself reports any auth error. Discovery must never block other providers.
    return null;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function subscriptionCost(id: string, insights: ModelInsights): Model<Api>["cost"] {
  const { costInput, costOutput } = insightFor(insights, { id }) ?? {};
  // The subscription catalog carries no API prices. Rank an unpriced new
  // subscription model at the routine ceiling, never as a free API model.
  const priced = costInput != null && costOutput != null;
  return {
    input: priced ? costInput : 0,
    output: priced ? costOutput : priceCeiling(PICK_MODEL.standard.priceAnchor, insights),
    cacheRead: 0,
    cacheWrite: 0,
  };
}

function catalogModel(
  row: Record<string, unknown>,
  id: string,
  base: Model<Api>,
  insights: ModelInsights,
): Model<Api> {
  return {
    ...base,
    id,
    name: typeof row.display_name === "string" ? row.display_name : id,
    contextWindow:
      typeof row.context_window === "number" && row.context_window > 0
        ? row.context_window
        : base.contextWindow,
    reasoning: Array.isArray(row.supported_reasoning_levels)
      ? row.supported_reasoning_levels.length > 0
      : base.reasoning,
    cost: base.id === id ? base.cost : subscriptionCost(id, insights),
  };
}

/** Replace only pi's built-in Codex candidates with the visible account catalog. */
export function withCodexCatalog(
  models: Model<Api>[],
  catalog: CodexCatalog | null,
  insights: ModelInsights,
): Model<Api>[] {
  if (!catalog) return models;
  const known = new Map(models.filter(isCodex).map((model) => [model.id, model]));
  const template = known.values().next().value;
  if (!template) return models;

  const available = new Map<string, Model<Api>>();
  let valid = catalog.models.length === 0;
  for (const row of catalog.models) {
    if (!isRecord(row) || typeof row.visibility !== "string" || typeof row.slug !== "string")
      continue;
    const id = row.slug.trim();
    if (!id) continue;
    valid = true;
    if (row.visibility !== "list" || id === "auto" || available.has(id)) continue;
    const base = known.get(id) ?? template;
    available.set(id, catalogModel(row, id, base, insights));
  }
  if (!valid) return models;
  return [...models.filter((model) => !isCodex(model)), ...available.values()];
}

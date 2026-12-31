import { getModels } from "@earendil-works/pi-ai";
import { AuthStorage } from "@earendil-works/pi-coding-agent";
import { afterEach, describe, expect, it, vi } from "vitest";

import { loadCodexCatalog, withCodexCatalog } from "./codex-models.ts";
import { indexInsights, NO_INSIGHTS } from "./model-insights.ts";
import { selectModelCandidates } from "./pick-model.ts";

const models = getModels("openai-codex");
const auth = AuthStorage.inMemory({
  "openai-codex": {
    type: "oauth",
    access: "test-token",
    refresh: "test-refresh",
    expires: Number.MAX_SAFE_INTEGER,
    accountId: "test-account",
  },
});
const visible = {
  slug: "next-model",
  display_name: "Next model",
  visibility: "list",
  context_window: 272000,
  supported_reasoning_levels: [{ effort: "medium" }],
};

afterEach(() => vi.unstubAllGlobals());

describe("Codex account catalog", () => {
  it("uses the current pi account on every lookup, including after a plan changes", async () => {
    const fetchCatalog = vi
      .fn()
      .mockResolvedValueOnce(Response.json({ models: [visible] }))
      .mockResolvedValueOnce(Response.json({ models: [{ ...visible, slug: "replacement" }] }));
    vi.stubGlobal("fetch", fetchCatalog);
    const candidates = async () =>
      selectModelCandidates(
        "standard",
        withCodexCatalog(models, await loadCodexCatalog(models, auth), NO_INSIGHTS),
      ).map(({ id }) => id);
    expect(await candidates()).toEqual(["next-model"]);
    expect(await candidates()).toEqual(["replacement"]);
    const [url, options] = fetchCatalog.mock.calls[0] ?? [];
    expect(url).toMatch(/^https:\/\/chatgpt\.com\/backend-api\/codex\/models\?client_version=/);
    expect(options.headers.get("Authorization")).toBe("Bearer test-token");
    expect(options.headers.get("ChatGPT-Account-Id")).toBe("test-account");
    expect(options.redirect).toBe("error");
    expect(options.signal).toBeInstanceOf(AbortSignal);
  });

  it("excludes hidden, automatic, duplicate and unavailable models, preserving unrelated providers and prices", () => {
    const other = getModels("openai")[0];
    const known = models[0];
    if (!known || !other) throw new Error("Missing SDK fixture models");
    const catalog = {
      models: [
        { ...visible, slug: "auto" },
        { ...visible, slug: "hidden", visibility: "hide" },
        { ...visible, slug: known.id },
        visible,
        visible,
        null,
      ],
    };
    const insights = indexInsights([
      { id: "openai/next-model", pricing: { input: 20, output: 50 } },
    ]);
    const available = withCodexCatalog([...models, other], catalog, insights);
    expect(available).toEqual([
      other,
      expect.objectContaining({ id: known.id, cost: known.cost }),
      expect.objectContaining({
        id: visible.slug,
        api: "openai-codex-responses",
        contextWindow: 272000,
      }),
    ]);
    expect(selectModelCandidates("standard", available).some(({ id }) => id === visible.slug)).toBe(
      false,
    );
    expect(withCodexCatalog([...models, other], { models: [] }, insights)).toEqual([other]);
  });

  it("does not retry stale SDK models after a rejected login or a hidden-only catalog", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(null, { status: 401 })));
    const catalog = await loadCodexCatalog(models, auth);
    expect(catalog?.failure?.message).toContain("Sign in to Codex again in Settings → AI");
    expect(withCodexCatalog(models, catalog, NO_INSIGHTS)).toEqual([]);
    expect(
      withCodexCatalog(models, { models: [{ ...visible, visibility: "hide" }] }, NO_INSIGHTS),
    ).toEqual([]);
  });

  it("keeps the registry on timeout, a failed request or an invalid catalog", async () => {
    vi.stubGlobal(
      "fetch",
      vi
        .fn()
        .mockRejectedValueOnce(new Error("timeout"))
        .mockResolvedValueOnce(new Response(null, { status: 503 })),
    );
    expect(await loadCodexCatalog(models, auth)).toBeNull();
    expect(await loadCodexCatalog(models, auth)).toBeNull();
    expect(withCodexCatalog(models, { models: [{}] }, NO_INSIGHTS)).toBe(models);
    expect(withCodexCatalog(models, null, NO_INSIGHTS)).toBe(models);
  });

  it("never probes a custom endpoint or an API key", async () => {
    const request = vi.fn();
    vi.stubGlobal("fetch", request);
    await loadCodexCatalog(
      models.map((model) => ({ ...model, baseUrl: "https://example.org" })),
      auth,
    );
    await loadCodexCatalog(
      models,
      AuthStorage.inMemory({ "openai-codex": { type: "api_key", key: "example" } }),
    );
    expect(request).not.toHaveBeenCalled();
  });
});

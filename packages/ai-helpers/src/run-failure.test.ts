import type { Api, Model } from "@earendil-works/pi-ai";
import { describe, expect, it } from "vitest";

import { classifyFailure, describeFailure, NoWorkingModelError } from "./run-failure.ts";

function model(provider: string, id: string): Model<Api> {
  return { provider, id } as Model<Api>;
}

describe("classifyFailure", () => {
  it.each([
    ['401 {"type":"error","error":{"type":"AuthError","message":"Invalid API key."}}'],
    ["OpenAI API error (429): 429 quota exceeded"],
    ['Codex error: {"type":"usage_limit_reached","message":"The usage limit has been reached"}'],
    ["402 Payment required"],
    ["403 Forbidden"],
    ["invalid_grant"],
    ["refresh_token_reused"],
    ["Failed to extract accountId from token"],
    [
      "Authentication failed. Credentials may have expired. Run '/login openai-codex' to re-authenticate.",
    ],
    ["Insufficient credits on this account"],
  ])("retires the whole provider for %s", (message) => {
    expect(classifyFailure(new Error(message))).toBe("provider");
  });

  it.each([
    ["403 You do not have access to this model"],
    ["403 model_not_in_accessible_catalog"],
    ["400 The model `x` is not available"],
    ["Request exceeds the model's context window"],
    ["The model returned no text."],
  ])("blames only the model for %s", (message) => {
    expect(classifyFailure(new Error(message))).toBe("model");
  });

  it("classifies non-Error throws", () => {
    expect(classifyFailure("401 Invalid API key.")).toBe("provider");
  });
});

describe("describeFailure", () => {
  it("collapses whitespace and caps the provider message", () => {
    const failure = describeFailure(
      model("opencode-go", "minimax-m3"),
      new Error(`429\n  ${"x".repeat(400)}`),
    );

    expect(failure.provider).toBe("opencode-go");
    expect(failure.modelId).toBe("minimax-m3");
    expect(failure.scope).toBe("provider");
    expect(failure.message.length).toBeLessThanOrEqual(241);
    expect(failure.message.startsWith("429 x")).toBe(true);
  });
});

describe("NoWorkingModelError", () => {
  it("reports one error per provider rather than the last candidate's", () => {
    const error = new NoWorkingModelError("standard", [
      describeFailure(model("opencode-go", "minimax-m3"), new Error("401 Invalid API key.")),
      describeFailure(model("opencode-go", "glm-5.2"), new Error("401 Invalid API key.")),
      describeFailure(model("github-copilot", "gpt-5.4-mini"), new Error("429 quota exceeded")),
    ]);

    expect(error.message).toBe(
      "No standard model responded. " +
        "opencode-go (minimax-m3): Authentication failed. Sign in again or update your API key in Settings → AI. " +
        "github-copilot (gpt-5.4-mini): 429 quota exceeded",
    );
    expect(error.failures).toHaveLength(3);
  });

  it("explains Codex catalog rejection without surfacing a clipped JSON envelope", () => {
    const failure = describeFailure(
      model("openai-codex", "gpt-5.4-mini"),
      new Error(
        `Codex error: {"type":"error","status":400,"error":{"type":"invalid_request_error","message":"The 'gpt-5.4-mini' model is not supported when using Codex with a ChatGPT account.","code":"model_not_found","subreason":"model_not_in_accessible_catalog"}}`,
      ),
    );
    expect(failure.scope).toBe("model");
    const { message } = new NoWorkingModelError("standard", [failure]);
    expect(message).toContain("Codex (gpt-5.4-mini)");
    expect(message).toContain("model access");
    expect(message).not.toMatch(/invalid_request_error|sign in again/i);
  });

  it("surfaces a later expired login even when the first model was unsupported", () => {
    const { message } = new NoWorkingModelError("standard", [
      describeFailure(model("openai-codex", "old"), "model_not_found"),
      describeFailure(model("openai-codex", "new"), `${"x".repeat(300)} token_expired`),
    ]);
    expect(message).toContain("Sign in to Codex again in Settings → AI");
    expect(message).not.toContain("(old)");
  });

  it("does not suggest reauthentication for quota failures", () => {
    const failure = describeFailure(model("openai-codex", "a"), "429 usage limit reached");
    expect(failure.message).not.toMatch(/sign in/i);
  });

  it("still names the tier when nothing was attempted", () => {
    expect(new NoWorkingModelError("fast", []).message).toBe("No fast model responded.");
  });
});

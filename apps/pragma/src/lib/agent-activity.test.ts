import { describe, expect, it } from "vitest";

import { describeAgentActivity } from "@/lib/agent-activity";

const estimate = (activity: string, progress = 0.4) => ({ activity, progress, confidence: 1 });

describe("describeAgentActivity", () => {
  it("names a running agent's activity, falling back to the raw id", () => {
    expect(describeAgentActivity("running", estimate("coding"))).toEqual({
      label: "Coding",
      progress: 0.4,
    });
    expect(describeAgentActivity("running", estimate("mystery")).label).toBe("mystery");
  });

  it("falls back to the plain status and a visible bar without an estimate", () => {
    expect(describeAgentActivity("running", null)).toEqual({ label: "Running", progress: 0.1 });
    expect(describeAgentActivity("running", estimate("coding", 0)).progress).toBe(0.1);
  });

  it("shows a finished agent as complete and a waiting one as needing input", () => {
    expect(describeAgentActivity("done", estimate("coding"))).toEqual({
      label: "Finished",
      progress: 1,
    });
    expect(describeAgentActivity("attention", estimate("coding"))).toEqual({
      label: "Needs input",
      progress: 0.4,
    });
  });
});

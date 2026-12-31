import { StrictMode } from "react";
import { render } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { ComputerApproval } from "@pragma-sh/constants";

import { alertComputerApproval } from "@/lib/agent-alert";
import { ComputerUseController } from "./ComputerUseController";

const approvals: ComputerApproval[] = [];
vi.mock("@/lib/agent-alert", () => ({ alertComputerApproval: vi.fn() }));
vi.mock("@/state/workspace-context", () => ({
  useWorkspace: () => ({ selectedWorktreeId: "other", worktrees: { project: [{ id: "wt" }] } }),
}));
vi.mock("@/state/computer-use-store", () => ({
  useComputerUse: () => ({ snapshot: { sessions: [], approvals } }),
}));
vi.mock("./ComputerPip", () => ({ ComputerPip: () => null }));
vi.mock("./ComputerApprovalDialog", () => ({ ComputerApprovalDialog: () => null }));

function view() {
  return (
    <StrictMode>
      <ComputerUseController />
    </StrictMode>
  );
}

it("alerts once per displayed approval across snapshot replays and queued requests", () => {
  const approval: ComputerApproval = {
    id: "one",
    caller: { kind: "agentTab", worktreeId: "wt" },
    op: "apps",
    sensitive: false,
    reason: "Use computer",
    requestedAt: Date.now(),
    expiresAt: Date.now() + 60_000,
  };
  approvals.push(approval, { ...approval, id: "two" });
  const { rerender } = render(view());
  approvals[0] = { ...approval };
  rerender(view());
  expect(alertComputerApproval).toHaveBeenCalledExactlyOnceWith(approval, "project");
  approvals.shift();
  rerender(view());
  expect(alertComputerApproval).toHaveBeenCalledTimes(2);
  expect(alertComputerApproval).toHaveBeenLastCalledWith(approvals[0], "project");
});

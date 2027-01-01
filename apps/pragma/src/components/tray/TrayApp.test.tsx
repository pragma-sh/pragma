import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

import type { AgentTrayItem, AgentTraySnapshot } from "@pragma-sh/constants";

const mocks = vi.hoisted(() => ({
  initial: { items: [] } as AgentTraySnapshot,
  publish: (_snapshot: AgentTraySnapshot) => {},
  open: vi.fn().mockResolvedValue(undefined),
  setHeight: vi.fn().mockResolvedValue(undefined),
}));

vi.mock("@/lib/tauri", () => ({
  agentTraySnapshot: () => Promise.resolve(mocks.initial),
  onAgentTraySnapshot: (handler: typeof mocks.publish) => {
    mocks.publish = handler;
    return Promise.resolve(() => undefined);
  },
  openAgentTrayTarget: mocks.open,
  setAgentTrayHeight: mocks.setHeight,
  hideAgentTray: vi.fn().mockResolvedValue(undefined),
  readTheme: () => Promise.resolve({ exists: false, contents: "" }),
}));

import { TrayApp } from "@/components/tray/TrayApp";

const item = (status: AgentTrayItem["status"], tabId: string, label: string): AgentTrayItem => ({
  target: { projectId: "p1", worktreeId: `w-${tabId}`, tabId },
  agent: "codex",
  agentName: `Codex ${tabId}`,
  iconSrc: null,
  projectName: "pragma",
  worktreeName: `branch-${tabId}`,
  status,
  label,
  progress: 0.5,
});

beforeEach(() => {
  mocks.initial = { items: [] };
  mocks.open.mockClear();
  mocks.setHeight.mockClear();
});

it("lists questions above finished and running agents", async () => {
  mocks.initial = {
    items: [
      item("running", "t1", "Coding"),
      item("done", "t2", "Finished"),
      item("attention", "t3", "Needs input"),
    ],
  };
  render(<TrayApp />);
  await screen.findByText("Coding");
  expect(
    screen.getAllByRole("region").map((section) => section.getAttribute("aria-label")),
  ).toEqual(["Needs attention", "Waiting for review", "Running"]);
  expect(mocks.setHeight).toHaveBeenCalled();
});

it("opens the chosen agent's tab, or just the app", async () => {
  mocks.initial = { items: [item("attention", "t3", "Needs input")] };
  render(<TrayApp />);
  await userEvent.click(await screen.findByRole("button", { name: "Open Codex t3" }));
  expect(mocks.open).toHaveBeenLastCalledWith({
    projectId: "p1",
    worktreeId: "w-t3",
    tabId: "t3",
  });
  await userEvent.click(screen.getByRole("button", { name: "Open Pragma" }));
  expect(mocks.open).toHaveBeenLastCalledWith(null);
});

it("follows published changes", async () => {
  render(<TrayApp />);
  await screen.findByText("No agents running");
  act(() => mocks.publish({ items: [item("running", "t1", "Verifying")] }));
  expect(screen.getByText("Verifying")).toBeInTheDocument();
  expect(screen.queryByText("No agents running")).not.toBeInTheDocument();
});

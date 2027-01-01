import { describe, expect, it } from "vitest";

import type { AgentTrayItem, Project, Worktree } from "@pragma-sh/constants";

import { buildAgentTraySnapshot, groupAgentTray, trayWorktrees } from "@/lib/agent-tray";
import type { AgentConfig } from "@/lib/tauri";
import { agentProgressKey } from "@/state/agent-progress-store";

const project = { id: "p1", name: "pragma" } as Project;
const worktree = (id: string, extra: Partial<Worktree> = {}) =>
  ({ id, branch: `branch-${id}`, title: null, ...extra }) as Worktree;
const codex = { id: "pragma.codex", name: "Codex", iconDataUrl: "data:icon" } as AgentConfig;

const item = (status: AgentTrayItem["status"], worktreeId: string, tabId: string) =>
  ({ status, target: { projectId: "p1", worktreeId, tabId } }) as AgentTrayItem;

describe("trayWorktrees", () => {
  it("prefers the later catalog, so a live rename wins over a stale read", () => {
    const known = trayWorktrees(
      { projects: [project], worktrees: { p1: [worktree("w1"), worktree("w2")] } },
      { projects: [project], worktrees: { p1: [worktree("w1", { title: "Renamed" })] } },
    );
    expect(known.get("w1")?.worktreeName).toBe("Renamed");
    expect(known.get("w2")?.worktreeName).toBe("branch-w2");
  });
});

describe("buildAgentTraySnapshot", () => {
  const worktrees = trayWorktrees({
    projects: [project],
    worktrees: { p1: [worktree("w1"), worktree("w2", { hidden: true })] },
  });

  it("resolves names, icon, and System 1 activity", () => {
    const progress = new Map([
      [
        agentProgressKey("w1", "t1", "codex"),
        { progress: 0.4, activity: "coding", confidence: 1, updatedAt: 0 },
      ],
    ]);
    const { items } = buildAgentTraySnapshot(
      [{ worktreeId: "w1", tabId: "t1", agent: "codex", status: "running" }],
      worktrees,
      progress,
      [codex],
    );
    expect(items).toEqual([
      {
        target: { projectId: "p1", worktreeId: "w1", tabId: "t1" },
        agent: "codex",
        agentName: "Codex",
        iconSrc: "data:icon",
        projectName: "pragma",
        worktreeName: "branch-w1",
        status: "running",
        label: "Coding",
        progress: 0.4,
      },
    ]);
  });

  it("omits agents in hidden and unknown worktrees", () => {
    const { items } = buildAgentTraySnapshot(
      [
        { worktreeId: "w2", tabId: "t2", agent: "codex", status: "attention" },
        { worktreeId: "gone", tabId: "t3", agent: "codex", status: "attention" },
      ],
      worktrees,
      new Map(),
      [codex],
    );
    expect(items).toEqual([]);
  });
});

describe("groupAgentTray", () => {
  it("puts questions first, then finished work, then running agents", () => {
    const groups = groupAgentTray([
      item("running", "w1", "t1"),
      item("done", "w1", "t2"),
      item("attention", "w2", "t3"),
    ]);
    expect(groups.map((group) => group.section.status)).toEqual(["attention", "done", "running"]);
  });

  it("collects a worktree's agents into one card and skips empty sections", () => {
    const groups = groupAgentTray([
      item("running", "w1", "t1"),
      item("running", "w2", "t2"),
      item("running", "w1", "t3"),
    ]);
    expect(groups).toHaveLength(1);
    expect(groups[0]?.count).toBe(3);
    expect(groups[0]?.worktrees.map((group) => group.items.length)).toEqual([2, 1]);
  });
});

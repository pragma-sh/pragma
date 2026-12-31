import {
  constants,
  type AgentTrayItem,
  type AgentTraySection,
  type AgentTraySnapshot,
} from "@pragma-sh/constants";

import { describeAgentActivity } from "@/lib/agent-activity";
import { findReportingAgent } from "@/lib/agent-lookup";
import { isVisibleAgentStatus } from "@/lib/agent-status-style";
import type { ProjectCatalog } from "@/lib/project-catalog";
import type { AgentConfig } from "@/lib/tauri";
import { agentProgressKey, type AgentProgressSnapshot } from "@/state/agent-progress-store";
import type { AgentStatusEntry } from "@/state/agent-status-store";

/** What the tray needs to know about a worktree an agent reports from. */
export interface TrayWorktree {
  projectId: string;
  projectName: string;
  worktreeName: string;
  hidden: boolean;
}

/** Indexes catalogs by worktree id; a later catalog wins over an earlier one. */
export function trayWorktrees(...catalogs: ProjectCatalog[]): Map<string, TrayWorktree> {
  const byId = new Map<string, TrayWorktree>();
  for (const { projects, worktrees } of catalogs) {
    for (const project of projects) {
      for (const worktree of worktrees[project.id] ?? []) {
        byId.set(worktree.id, {
          projectId: project.id,
          projectName: project.name,
          worktreeName: worktree.title ?? worktree.branch,
          hidden: worktree.hidden === true,
        });
      }
    }
  }
  return byId;
}

/** How the tray names and draws a reporting agent. */
function describeAgent(
  agents: readonly AgentConfig[],
  agent: string,
): Pick<AgentTrayItem, "agent" | "agentName" | "iconSrc"> {
  const config = findReportingAgent(agents, agent);
  if (!config) return { agent, agentName: agent, iconSrc: null };
  return { agent, agentName: config.name, iconSrc: config.iconPath ?? config.iconDataUrl };
}

/**
 * Resolves the live agent statuses to what the tray lists. An agent in a
 * hidden or unknown worktree is left out, as it is in the sidebar.
 */
export function buildAgentTraySnapshot(
  entries: readonly AgentStatusEntry[],
  worktrees: ReadonlyMap<string, TrayWorktree>,
  progress: AgentProgressSnapshot,
  agents: readonly AgentConfig[],
): AgentTraySnapshot {
  const items = entries.flatMap(({ worktreeId, tabId, agent, status }): AgentTrayItem[] => {
    const worktree = worktrees.get(worktreeId);
    if (!worktree || worktree.hidden || !isVisibleAgentStatus(status)) return [];
    const estimate = progress.get(agentProgressKey(worktreeId, tabId, agent)) ?? null;
    return [
      {
        target: { projectId: worktree.projectId, worktreeId, tabId },
        ...describeAgent(agents, agent),
        projectName: worktree.projectName,
        worktreeName: worktree.worktreeName,
        status,
        ...describeAgentActivity(status, estimate),
      },
    ];
  });
  return { items };
}

/** One worktree's agents within a section. */
export interface TrayWorktreeGroup {
  worktreeId: string;
  /** Never empty; the first item also names the worktree and its project. */
  items: [AgentTrayItem, ...AgentTrayItem[]];
}

/** A titled group of agents, e.g. "Needs attention". */
export interface TraySectionGroup {
  section: AgentTraySection;
  count: number;
  worktrees: TrayWorktreeGroup[];
}

/** Groups agents into the tray's sections, most urgent first, then by worktree. */
export function groupAgentTray(items: readonly AgentTrayItem[]): TraySectionGroup[] {
  return constants.agentTray.sections.flatMap((section) => {
    const matching = items.filter((item) => item.status === section.status);
    if (matching.length === 0) return [];
    const byWorktree = new Map<string, TrayWorktreeGroup>();
    for (const item of matching) {
      const { worktreeId } = item.target;
      const group = byWorktree.get(worktreeId);
      if (group) group.items.push(item);
      else byWorktree.set(worktreeId, { worktreeId, items: [item] });
    }
    return [{ section, count: matching.length, worktrees: [...byWorktree.values()] }];
  });
}

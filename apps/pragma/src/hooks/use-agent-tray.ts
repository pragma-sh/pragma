import { useEffect, useEffectEvent, useMemo, useRef, useState } from "react";

import type { AgentTrayTarget } from "@pragma-sh/constants";

import { useAgentsList } from "@/hooks/use-agents-list";
import { buildAgentTraySnapshot, trayWorktrees, type TrayWorktree } from "@/lib/agent-tray";
import { loadProjectCatalog, type ProjectCatalog } from "@/lib/project-catalog";
import { onAgentTrayOpen, setAgentTray } from "@/lib/tauri";
import { useAgentProgressSnapshot } from "@/state/agent-progress-store";
import { useAgentStatusSnapshot, type AgentStatusEntry } from "@/state/agent-status-store";
import { useKanban } from "@/state/kanban-context";
import { useWorkspace } from "@/state/workspace-context";

const EMPTY_CATALOG: ProjectCatalog = { projects: [], worktrees: {} };

/**
 * Names for the worktrees agents report from. The workspace only loads the
 * projects the user has opened, while agents report from all of them, so an
 * unfamiliar worktree id triggers one read of the full catalog.
 */
function useTrayWorktrees(entries: readonly AgentStatusEntry[]): Map<string, TrayWorktree> {
  const { projects, worktrees } = useWorkspace();
  const [catalog, setCatalog] = useState(EMPTY_CATALOG);
  const known = useMemo(
    () => trayWorktrees(catalog, { projects, worktrees }),
    [catalog, projects, worktrees],
  );
  const missing = [...new Set(entries.map((entry) => entry.worktreeId))]
    .filter((id) => !known.has(id))
    .toSorted()
    .join("\0");
  useEffect(() => {
    if (!missing) return;
    let cancelled = false;
    loadProjectCatalog()
      .then((loaded) => {
        if (!cancelled) setCatalog(loaded);
        return undefined;
      })
      .catch((cause: unknown) => console.warn("agent tray: failed to list worktrees", cause));
    return () => {
      cancelled = true;
    };
  }, [missing]);
  return known;
}

/** Publishes the running agents to the tray whenever what it shows changes. */
function usePublishAgentTray(): void {
  const entries = useAgentStatusSnapshot();
  const progress = useAgentProgressSnapshot();
  const agents = useAgentsList();
  const worktrees = useTrayWorktrees(entries);
  const published = useRef<string | null>(null);
  useEffect(() => {
    const snapshot = buildAgentTraySnapshot(entries, worktrees, progress, agents);
    const key = JSON.stringify(snapshot);
    if (published.current === key) return;
    published.current = key;
    setAgentTray(snapshot).catch((cause: unknown) => {
      // Let the next change retry even if it leads back to this same list.
      if (published.current === key) published.current = null;
      console.warn("agent tray: failed to publish agents", cause);
    });
  }, [entries, worktrees, progress, agents]);
}

/**
 * Feeds the menu bar / tray icon and the macOS dock badge, and opens the agent
 * chosen there. Mount it once in the main window, somewhere always rendered.
 */
export function useAgentTray(): void {
  usePublishAgentTray();
  const workspace = useWorkspace();
  const kanban = useKanban();
  const open = useEffectEvent((target: AgentTrayTarget) => {
    kanban.exitBoard();
    void workspace.activateTabLocation(target.projectId, target.worktreeId, target.tabId);
  });
  useEffect(() => {
    const unlisten = onAgentTrayOpen((target) => open(target));
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, []);
}

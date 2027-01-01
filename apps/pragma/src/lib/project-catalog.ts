import type { Project, Worktree } from "@pragma-sh/constants";

import { listProjects, listWorktrees } from "@/lib/tauri";

/** Every project with its visible worktrees, keyed by project id. */
export interface ProjectCatalog {
  projects: Project[];
  worktrees: Record<string, Worktree[]>;
}

/** Reads every project's visible worktrees, whether or not the workspace has loaded them. */
export async function loadProjectCatalog(): Promise<ProjectCatalog> {
  const projects = await listProjects();
  const lists = await Promise.all(
    projects.map((project) =>
      // An unreachable remote host lists no worktrees rather than hiding every project.
      listWorktrees(project.id).catch(() => []),
    ),
  );
  const worktrees: ProjectCatalog["worktrees"] = {};
  projects.forEach((project, index) => {
    worktrees[project.id] = (lists[index] ?? []).filter((worktree) => !worktree.hidden);
  });
  return { projects, worktrees };
}

import { GitBranch } from "lucide-react";

import { constants, type AgentTrayItem, type AgentTrayTarget } from "@pragma-sh/constants";

import { AgentLineButton } from "@/components/sidebar/AgentLineButton";
import { AgentStatusLine } from "@/components/sidebar/AgentProgressLine";
import { WorktreeRowFrame } from "@/components/sidebar/WorktreeRowFrame";
import { groupAgentTray, type TraySectionGroup, type TrayWorktreeGroup } from "@/lib/agent-tray";
import { isVisibleAgentStatus } from "@/lib/agent-status-style";

type OpenTarget = (target: AgentTrayTarget | null) => void;

function TrayAgentLine({ item, onOpen }: { item: AgentTrayItem; onOpen: OpenTarget }) {
  if (!isVisibleAgentStatus(item.status)) return null;
  return (
    <AgentLineButton
      icon={item.iconSrc ? { iconPath: item.iconSrc, iconDataUrl: null } : undefined}
      name={item.agentName}
      onClick={() => onOpen(item.target)}
    >
      <AgentStatusLine
        className="min-w-0 flex-1"
        label={item.label}
        progress={item.progress}
        status={item.status}
      />
    </AgentLineButton>
  );
}

/** A worktree card like the sidebar's, plus the project it belongs to. */
function TrayWorktreeCard({ group, onOpen }: { group: TrayWorktreeGroup; onOpen: OpenTarget }) {
  const [first] = group.items;
  return (
    <WorktreeRowFrame
      caret={null}
      depth={0}
      details={group.items.map((item) => (
        <TrayAgentLine item={item} key={`${item.target.tabId}\0${item.agent}`} onOpen={onOpen} />
      ))}
      icon={<GitBranch aria-hidden className="size-3.5 shrink-0" />}
      label={<span className="truncate">{first.worktreeName}</span>}
      selected={false}
      trailing={
        <span className="max-w-28 shrink-0 truncate text-xs text-muted-foreground">
          {first.projectName}
        </span>
      }
      onActivate={() => onOpen(first.target)}
    />
  );
}

function TraySection({ group, onOpen }: { group: TraySectionGroup; onOpen: OpenTarget }) {
  return (
    <section aria-label={group.section.title} className="flex flex-col gap-1">
      <h2 className="flex items-center justify-between px-2 pt-1 text-xs font-medium text-muted-foreground">
        {group.section.title}
        <span className="tabular-nums">{group.count}</span>
      </h2>
      {group.worktrees.map((worktree) => (
        <TrayWorktreeCard group={worktree} key={worktree.worktreeId} onOpen={onOpen} />
      ))}
    </section>
  );
}

/** Running agents, the ones waiting for the user first, and a way into the app. */
export function AgentTrayList({ items, onOpen }: { items: AgentTrayItem[]; onOpen: OpenTarget }) {
  const groups = groupAgentTray(items);
  return (
    <>
      <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-2">
        {groups.length > 0 ? (
          groups.map((group) => (
            <TraySection group={group} key={group.section.status} onOpen={onOpen} />
          ))
        ) : (
          <p className="px-2 py-4 text-center text-sm text-muted-foreground">
            {constants.agentTray.emptyText}
          </p>
        )}
      </div>
      <div className="shrink-0 border-t border-sidebar-border p-1">
        <button
          className="w-full rounded-md px-2 py-1.5 text-left text-sm hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
          type="button"
          onClick={() => onOpen(null)}
        >
          {constants.agentTray.openAppTitle}
        </button>
      </div>
    </>
  );
}

import type { ReactNode } from "react";
import { Bot } from "lucide-react";

import { AgentIcon, type AgentIconSource } from "@/components/agents/AgentIcon";

/**
 * One agent in a worktree card: its icon and whatever describes its state.
 * Shared by the sidebar rows and the tray popover.
 */
export function AgentLineButton({
  name,
  icon,
  onClick,
  children,
}: {
  name: string;
  icon: AgentIconSource | undefined;
  onClick: () => void;
  children: ReactNode;
}) {
  // The hover fill is a shade off the row's own background (selected or
  // hovered), so the agent under the pointer reads as its own target in the card.
  return (
    <button
      aria-label={`Open ${name}`}
      className="-mx-1 flex min-w-0 items-center gap-1.5 rounded-md px-1 py-0.5 text-left hover:bg-sidebar-foreground/10 hover:text-sidebar-foreground"
      type="button"
      onClick={onClick}
    >
      {icon ? (
        <AgentIcon agent={icon} className="size-3 shrink-0" />
      ) : (
        <Bot className="size-3 shrink-0 text-skill" />
      )}
      {children}
    </button>
  );
}

import { Bot } from "lucide-react";

import { useIconNeedsInvert } from "@/lib/icon-contrast";
import { type AgentConfig } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** The part of an agent's config its icon is drawn from. */
export type AgentIconSource = Pick<AgentConfig, "iconPath" | "iconDataUrl">;

/** Renders an agent's bundled icon, falling back to a generic bot glyph. */
export function AgentIcon({ agent, className }: { agent: AgentIconSource; className?: string }) {
  const iconSrc = agent.iconPath ?? agent.iconDataUrl;
  const needsInvert = useIconNeedsInvert(iconSrc);
  return iconSrc ? (
    <img
      alt=""
      className={cn("size-4 rounded-sm", needsInvert && "invert", className)}
      src={iconSrc}
    />
  ) : (
    <Bot className={cn("size-4 text-skill", className)} />
  );
}

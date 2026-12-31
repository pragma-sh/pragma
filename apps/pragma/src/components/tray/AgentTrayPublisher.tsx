import { useAgentTray } from "@/hooks/use-agent-tray";

/**
 * Keeps the menu bar / tray icon and dock badge current. A component of its own
 * so agent updates re-render nothing else, whichever view the shell shows.
 */
export function AgentTrayPublisher() {
  useAgentTray();
  return null;
}

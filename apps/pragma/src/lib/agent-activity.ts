import { constants, type AgentProgressEstimate } from "@pragma-sh/constants";

import { AGENT_STATUS_LABEL, type VisibleAgentStatus } from "@/lib/agent-status-style";

/**
 * The bar never reads empty: an agent with no estimate yet (or no System 1
 * model to estimate it) still shows it has started.
 */
const MIN_PROGRESS = 0.1;

/** The label for an activity id, e.g. `coding` → `Coding`. */
function agentActivityLabel(activity: string): string {
  return (
    constants.system1.agentProgress.activities.find((option) => option.id === activity)?.label ??
    activity
  );
}

/**
 * What one agent is doing, as text, and how far along it is (0..1, at least
 * {@link MIN_PROGRESS}). Shared by the sidebar and the tray, so they agree.
 */
export function describeAgentActivity(
  status: VisibleAgentStatus,
  estimate: AgentProgressEstimate | null,
): { label: string; progress: number } {
  const progress = Math.max(MIN_PROGRESS, estimate?.progress ?? 0);
  if (status === "done") return { label: AGENT_STATUS_LABEL.done, progress: 1 };
  if (status === "attention") return { label: AGENT_STATUS_LABEL.attention, progress };
  if (!estimate) return { label: AGENT_STATUS_LABEL.running, progress };
  return { label: agentActivityLabel(estimate.activity), progress };
}

import { CiWatchMonitor } from "@/components/github/CiWatchMonitor";
import { MotionConfig } from "motion/react";

import { ComputerUseController } from "@/components/computer-use/ComputerUseController";
import { ConfirmCloseProvider } from "@/components/editor/confirm-close";
import { OnboardingModal } from "@/components/onboarding/OnboardingModal";
import { WorkspaceTour } from "@/components/onboarding/WorkspaceTour";
import { ScriptMigrationDialog } from "@/components/dialogs/ScriptMigrationDialog";
import { SessionRestoreDialog } from "@/components/dialogs/SessionRestoreDialog";
import { AgentPluginInstallPrompt } from "@/components/plugins/AgentPluginInstallPrompt";
import { StorageReminderWatcher } from "@/components/settings/storage/StorageReminderWatcher";
import { AgentTrayPublisher } from "@/components/tray/AgentTrayPublisher";
import { WorkspaceShell } from "@/components/workspace/WorkspaceShell";
import { PluginProvider } from "@/plugins/PluginProvider";
import { AiProvider } from "@/state/ai-context";
import { AutomationsProvider } from "@/state/automations-context";
import { GitHubProvider } from "@/state/github-context";
import { KanbanProvider } from "@/state/kanban-context";
import { OnboardingProvider } from "@/state/onboarding-context";
import { OpenPortsProvider } from "@/state/open-ports-context";
import { ThemeProvider } from "@/state/theme-context";
import { WorkspaceProvider } from "@/state/workspace-context";
import { FanoutsProvider } from "@/state/fanouts-context";
import { UpdatesProvider } from "@/state/updates-context";
import { WorktreeCreationProvider } from "@/state/worktree-creation-context";

function App() {
  return (
    // `reducedMotion="user"` makes every motion component in the tree follow the
    // OS `prefers-reduced-motion` setting: transform and layout animations are
    // dropped to instant while opacity still cross-fades. Properties MotionConfig
    // cannot strip (sidebar `width`) go through `useMotionTransition`, and
    // CSS-driven animation is handled by the media query in `index.css`.
    <MotionConfig reducedMotion="user">
      <AiProvider>
        <GitHubProvider>
          <WorkspaceProvider>
            <OnboardingProvider>
              <ThemeProvider>
                <PluginProvider>
                  <OpenPortsProvider>
                    <FanoutsProvider>
                      <KanbanProvider>
                        <AutomationsProvider>
                          <ConfirmCloseProvider>
                            <WorktreeCreationProvider>
                              <UpdatesProvider>
                                <WorkspaceShell />
                                <CiWatchMonitor />
                                <AgentTrayPublisher />
                                <OnboardingModal />
                                <WorkspaceTour />
                                <AgentPluginInstallPrompt />
                                <ScriptMigrationDialog />
                                <StorageReminderWatcher />
                                <ComputerUseController />
                                <SessionRestoreDialog />
                              </UpdatesProvider>
                            </WorktreeCreationProvider>
                          </ConfirmCloseProvider>
                        </AutomationsProvider>
                      </KanbanProvider>
                    </FanoutsProvider>
                  </OpenPortsProvider>
                </PluginProvider>
              </ThemeProvider>
            </OnboardingProvider>
          </WorkspaceProvider>
        </GitHubProvider>
      </AiProvider>
    </MotionConfig>
  );
}

export default App;

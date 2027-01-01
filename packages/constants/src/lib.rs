//! Shared application constants for Pragma.
//!
//! The Rust types are generated at compile time from `schema.json` and the
//! values are loaded from `values.json` — the very same files the TypeScript
//! frontend consumes. This keeps the frontend and the Tauri backend in lockstep
//! from a single source of truth. Edit `values.json`; never edit generated code.

use std::sync::LazyLock;

mod generated {
    // typify-generated code is not held to our hand-written lint standards.
    #![allow(clippy::all, clippy::pedantic)]
    // `PartialEq` is added for every generated type because these are value
    // objects that both languages compare: a shell profile, a tab, a worktree
    // status. Without it each comparison has to be spelled out field by field,
    // which drifts the moment the schema gains a field.
    typify::import_types!(
        schema = "schema.json",
        derives = [PartialEq],
        replace = {
            ExcalidrawScene = serde_json::Value,
        }
    );
}

/// Lossless Excalidraw scene JSON. Validation happens at whiteboard boundaries.
pub type ExcalidrawScene = serde_json::Value;

pub use generated::{
    AccountBindingScope, AccountBindingState, AccountBindings, AccountEffectiveBinding,
    AccountIdentity, AccountLogin, AccountLoginSession, AccountProviderInfo, AccountSessionUse,
    AccountUsageEntry, AccountsDefaults, AccountsListResult, AccountsState, AgentActivityOption,
    AgentAnswer, AgentAttentionKind, AgentCatalog, AgentDecision, AgentFeature, AgentFileChange,
    AgentFileChangeKind, AgentIcon, AgentInput, AgentInterrupt, AgentLaunchArgs,
    AgentLaunchSelection, AgentMessage, AgentMessageKind, AgentMessageRole, AgentMode,
    AgentModelEntry, AgentPermissionMode, AgentProgressEstimate, AgentQuestion, AgentReasoning,
    AgentReportKind, AgentReportPayload, AgentResumeRequest, AgentSessionLaunchPayload,
    AgentSlashCommand, AgentSound, AgentSoundList, AgentStatus, AgentStatusDefaults,
    AgentStatusSettings, AgentToolCall, AgentToolCallStatus, AgentTrayDefaults, AgentTrayItem,
    AgentTraySection, AgentTraySnapshot, AgentTrayTarget, Agents, AppInfo, AutomationInfo,
    AutomationPendingPayload, AutomationRootRegistration, AutomationScope, AutomationStatus,
    AutomationTriggerKind, AutomationTrust, AutomationWorktreeRoot, AutomationsChangedPayload,
    Bench, BoardDraftCreatePayload, BranchSyncStatus, CatalogAgent, ChangeStatus, ChangedFile,
    CiWatch, CiWatchCheck, CiWatchMode, CiWatchStatus, ComputerAccess, ComputerAccessPolicy,
    ComputerActionResult, ComputerActivityEvent, ComputerActivitySnapshot, ComputerActivityType,
    ComputerApp, ComputerApproval, ComputerApprovalDecision, ComputerApproveRequest,
    ComputerAppsRequest, ComputerCaller, ComputerCallerKind, ComputerClickRequest,
    ComputerCommandSpec, ComputerDecideRequest, ComputerDecision, ComputerDecisionKind,
    ComputerDefaults, ComputerDisplay, ComputerDragRequest, ComputerElement, ComputerEndRequest,
    ComputerErrorCode, ComputerFailure, ComputerFocusRequest, ComputerFrameRequest,
    ComputerHelperState, ComputerHelperStatus, ComputerImageFormat, ComputerInputLock,
    ComputerInspectRequest, ComputerKeyRequest, ComputerLease, ComputerMethod, ComputerMouseButton,
    ComputerMoveRequest, ComputerOp, ComputerOpenRequest, ComputerPauseReason,
    ComputerPermissionKind, ComputerPermissionState, ComputerPermissions,
    ComputerPermissionsRequest, ComputerPoint, ComputerPointer, ComputerRect,
    ComputerRequestedInput, ComputerResumeRequest, ComputerRunRequest, ComputerScreenshot,
    ComputerScreenshotRequest, ComputerScrollDirection, ComputerScrollRequest, ComputerSession,
    ComputerSessionRequest, ComputerSnapshot, ComputerTarget, ComputerTask, ComputerTaskBudgets,
    ComputerTaskRequest, ComputerTaskStatus, ComputerTaskStep, ComputerTypeRequest,
    ComputerUseSettings, ComputerWindow, ComputerWindowsRequest, Constants, ControlMethod, Daemon,
    DefaultShells, DiffSide, DirEntry, EditorLauncher, EditorLaunchers, Fanout,
    FanoutCreateRequest, FanoutDefaults, FanoutDeliveryReceipt, FanoutDeliveryState,
    FanoutExistingParent, FanoutExistingParentKind, FanoutFailure, FanoutFailureCode,
    FanoutFinalizeStage, FanoutMember, FanoutMemberRequest, FanoutMemberSelector,
    FanoutMemberStatus, FanoutNewParent, FanoutNewParentKind, FanoutParentSpec, FanoutPickResult,
    FanoutReadRequest, FanoutReadResult, FanoutReadTarget, FanoutRef, FanoutResult,
    FanoutSendRequest, FanoutSendResult, FanoutSendTarget, FanoutSendTargetKind, FanoutStatus,
    FanoutSubscriptionPayload, FileChange, FileChangeKind, FileChunk, FileContents, FileDiff,
    FileReadLimits, Gateway, GitHub, GitHubAuthMethod, GitHubAuthStatus, GitHubPublishRequest,
    GitHubPullRequest, GitHubPullRequestState, GitHubRepoRef, GitHubUser, GlobalProjectScripts,
    GlobalScriptsConfig, GlobalWorktreeScripts, KanbanCompletedAction, KanbanPromptCard,
    KanbanPromptStatus, KanbanSchedulingMode, KeybindingChord, KeybindingChordModifiersItem,
    Keybindings, KeybindingsConfig, KeybindingsFiles, MiniWindow, NewWorktreeSpec, OpenPort,
    OtherSettings, PairingPayload, PaletteSearchMatch, PaletteSearchMatchKind,
    PaletteSearchResponse, Platform, PlatformChord, PortForwardRequest, PortForwardResult, Project,
    ProjectIcon, ProjectScriptEvent, ProjectScriptsConfig, Protocol, ProtocolErrorCode,
    ProtocolEventKind, ProtocolRpcMethod, QuestionOption, RunScriptDefinition, RunScriptEntry,
    RunScriptHorizontalSplit, RunScriptNode, RunScriptSplit, RunScriptVerticalSplit,
    ScratchpadFile, ScratchpadSummary, Scratchpads, ScriptMigrationSource, ScriptRunStatus,
    Scripts, SessionInfo, SettingsScope, ShellProfile, SplitHorizontal, SplitNode, SplitSplit,
    SplitTabLeaf, SplitVertical, StorageDefaults, StorageFile, StorageFolder,
    StorageReminderSettings, StorageSettings, StorageTreeEntry, StorageTreeEntryKind, System1,
    System1AgentProgress, System1Settings, System1Status, Tab, TabKind, TerminalBackend,
    TerminalDefaults, TerminalSettings, TerminalViewportPolicy, Tunnel, UpdateApplyMode,
    UpdatePlatform, Updates, UsageLimit, UsageLimitsReady, UsageLimitsResult,
    UsageLimitsUnavailable, UsageLimitsUnavailableReason, ViewportLease, Welcome, Whiteboard,
    WhiteboardCreateInput, WhiteboardDefaults, WhiteboardEditInput, WhiteboardIdInput,
    WhiteboardListInput, WhiteboardViewResult, WindowDefaults, WorkspaceSnapshot, Worktree,
    WorktreeChanges, WorktreeCommit, WorktreeCommitList, WorktreeStatus, WorktreeStorage, Wsl,
    WslDistro, WslDistroList,
};

/// The parsed, shared constants.
///
/// Parsed once on first access. Panics at startup if `values.json` ever drifts
/// out of sync with `schema.json` — a bug we want to surface loudly and early.
pub static CONSTANTS: LazyLock<Constants> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../values.json"))
        .expect("values.json must be valid against schema.json")
});

#[cfg(test)]
mod tests {
    use super::CONSTANTS;

    #[test]
    fn app_name_is_present() {
        assert_ne!(CONSTANTS.app.name, "");
    }

    #[test]
    fn window_defaults_respect_minimums() {
        assert!(CONSTANTS.window.default_width >= CONSTANTS.window.min_width);
        assert!(CONSTANTS.window.default_height >= CONSTANTS.window.min_height);
    }

    #[test]
    fn max_concurrent_script_commands_is_positive() {
        assert!(CONSTANTS.scripts.max_concurrent_commands.get() >= 1);
    }

    #[test]
    fn protocol_contract_names_are_present() {
        assert_ne!(
            CONSTANTS.protocol.rpc_methods,
            [] as [super::generated::ProtocolRpcMethod; 0]
        );
        assert_ne!(
            CONSTANTS.protocol.events,
            [] as [super::generated::ProtocolEventKind; 0]
        );
        assert_ne!(
            CONSTANTS.protocol.errors,
            [] as [super::generated::ProtocolErrorCode; 0]
        );
    }

    #[test]
    fn default_editor_launcher_exists() {
        assert!(CONSTANTS.editor_launchers.options.iter().any(|editor| {
            editor.id.as_str() == CONSTANTS.editor_launchers.default_editor_id.as_str()
        }));
    }

    #[test]
    fn protocol_version_is_a_semver_string() {
        assert!(
            CONSTANTS.daemon.protocol_version.contains('.'),
            "protocolVersion must be a SemVer string mirrored from pragma-protocol"
        );
    }

    #[test]
    fn gateway_api_version_is_a_semver_string() {
        assert!(
            CONSTANTS.gateway.api_version.contains('.'),
            "gateway.apiVersion must be a hand-owned SemVer string"
        );
    }

    #[test]
    fn updates_defaults_are_present() {
        assert_ne!(CONSTANTS.updates.check_url, "");
        assert_ne!(CONSTANTS.updates.dev_check_url, "");
        assert!(CONSTANTS.updates.poll_interval_ms >= 1000);
    }
}

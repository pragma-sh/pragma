//! Host-side business logic boundary for Pragma.
//!
//! This crate is intentionally free of Tauri dependencies. The desktop app can
//! call it in-process during the local-only transition, and `pragma-server` can
//! own the same logic behind the Unix-socket RPC surface as the architecture
//! moves remote-first.

use serde_json::Value;
use std::path::Path;
use thiserror::Error;

use pragma_constants::ProtocolRpcMethod;

pub mod accounts;
pub mod ai;
pub mod bounded_child;
pub mod cancel;
pub mod ci_watches;
pub mod computer;
pub mod computer_task;
pub mod exec;
pub mod fanout;
pub mod fs;
pub mod git;
pub mod merge_conflicts;
pub mod prelaunch;
pub mod process_env;
pub mod rpc;
pub mod scratchpads;
pub mod scripts;
pub mod sessions;
pub mod storage;
mod storage_tree;
pub mod tabs;
pub mod watcher;
pub mod whiteboard_render;
pub mod whiteboards;

/// Result type for host-side core operations.
pub type CoreResult<T> = Result<T, CoreError>;

/// Errors returned by pure core operations before they are mapped onto IPC/RPC.
#[derive(Debug, Error)]
pub enum CoreError {
    /// The requested RPC method is part of the protocol but not yet implemented
    /// by the host core router.
    #[error("unsupported RPC method: {0}")]
    UnsupportedMethod(String),
    /// The client sent a payload that does not match the method contract.
    #[error("invalid payload: {0}")]
    InvalidPayload(String),
    /// The request is stale relative to the host's authoritative state version.
    #[error("stale write")]
    StaleWrite,
    /// The requested host resource does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// A lower-level operation failed.
    #[error("operation failed: {0}")]
    Operation(String),
}

impl From<std::io::Error> for CoreError {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::NotFound {
            Self::NotFound(error.to_string())
        } else {
            Self::Operation(error.to_string())
        }
    }
}

/// Minimal core router used by `pragma-server` for generalized RPC traffic.
///
/// Business modules are moved behind this seam incrementally. Until a method is
/// implemented, the router returns a typed unsupported-method error instead of
/// letting server protocol code grow ad-hoc dispatch branches.
pub struct Core {
    whiteboards: whiteboards::WhiteboardStore,
    ci_watches: ci_watches::CiWatchStore,
}

impl Core {
    /// Opens host-owned durable stores under the server state directory.
    ///
    /// Whiteboard views re-execute this binary as a render helper, which only
    /// works in a binary whose `main` calls
    /// [`whiteboard_render::run_helper_if_requested`] first; anywhere else
    /// they fail with an error instead.
    pub fn new(state_dir: &Path) -> CoreResult<Self> {
        Self::with_whiteboard_renderer(
            state_dir,
            whiteboard_render::WhiteboardRenderer::current_exe(),
        )
    }

    /// Opens host-owned durable stores with an explicit whiteboard render helper.
    pub fn with_whiteboard_renderer(
        state_dir: &Path,
        renderer: whiteboard_render::WhiteboardRenderer,
    ) -> CoreResult<Self> {
        Ok(Self {
            whiteboards: whiteboards::WhiteboardStore::with_renderer(state_dir, renderer)?,
            ci_watches: ci_watches::CiWatchStore::new(),
        })
    }

    /// Handles one JSON RPC payload and returns a JSON response payload.
    ///
    /// Path-based domains (`filesystem`, `git`) execute against the host's own
    /// filesystem using the trusted absolute root carried in the payload, so the
    /// same code serves a local project and an SSH-bridged remote one. Metadata
    /// domains remain client-local for now and return an unsupported-method error.
    pub fn handle_rpc(&self, method: ProtocolRpcMethod, payload: Value) -> CoreResult<Value> {
        match method {
            ProtocolRpcMethod::Filesystem => fs::handle(payload),
            ProtocolRpcMethod::Git => git::handle(payload),
            ProtocolRpcMethod::Exec => exec::handle(payload),
            ProtocolRpcMethod::Scratchpads => scratchpads::handle(payload),
            ProtocolRpcMethod::Whiteboards => self.whiteboards.handle(payload),
            ProtocolRpcMethod::CiWatches => self.ci_watches.handle(payload),
            ProtocolRpcMethod::Database
            | ProtocolRpcMethod::Kanban
            | ProtocolRpcMethod::Worktrees
            | ProtocolRpcMethod::Projects
            | ProtocolRpcMethod::Tabs
            | ProtocolRpcMethod::Settings
            | ProtocolRpcMethod::Github
            | ProtocolRpcMethod::Ai
            | ProtocolRpcMethod::Automations
            | ProtocolRpcMethod::Plugins
            | ProtocolRpcMethod::Tunnel
            | ProtocolRpcMethod::Ports
            // Owned by `pragma-server`'s `FanoutRegistry`, which holds the
            // durable record and the PTY/watcher lifetimes fanout needs.
            | ProtocolRpcMethod::Fanouts
            // Owned by `pragma-server`'s session map: PTY liveness and the
            // viewport lease only mean anything where the PTYs actually live.
            | ProtocolRpcMethod::Sessions
            // Owned by `pragma-server`: running a script means owning the
            // terminals it runs in, and the record of which run they belong to.
            | ProtocolRpcMethod::Scripts
            // Owned by `pragma-server`, which runs plugin account callbacks in the
            // plugins sidecar and hosts the hidden login terminals.
            | ProtocolRpcMethod::Accounts
            // Owned by `pragma-server`, which supervises the native helper and
            // holds the sessions, leases, and activity stream.
            | ProtocolRpcMethod::Computer
            // Answered by `pragma-server`, which owns the host's process
            // spawning; the core router never sees it.
            | ProtocolRpcMethod::Wsl => Err(CoreError::UnsupportedMethod(
                rpc::method_name(method).to_string(),
            )),
        }
    }
}

pub mod evidence;
pub mod forge;
pub mod http_transport;
pub mod logging;
mod neovim;
pub mod resources;
mod server;
pub mod service;
pub mod skills;
pub mod surface;
pub mod trace;

#[cfg(test)]
pub mod test_utils;

pub mod monitor {
    pub use crate::neovim::monitor::{
        DEFAULT_WATCH_INTERVAL, DepartReason, InstanceSnapshot, MonitorEvent, MonitorOptions,
        SnapshotStatus, WatchRunner,
    };
}
pub use neovim::discovery::current_project_root;
pub use neovim::selection::{
    BufferSummary, InstanceList, InstanceSummary, SelectionCriteria, SelectionResolution,
    buffer_summary, list_instances, resolve_instances,
};
pub use server::debug::tools::{
    file_blake3_digest, init_runtime_build_provenance, server_build_info, stale_decision,
};
pub use server::{
    NvimPilotServer,
    core::{
        ConnectionRecord, TargetKind, auto_connect_current_project_targets,
        auto_connect_single_target, classify_target,
    },
};

pub type Result<T> = std::result::Result<T, ServerError>;

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("MCP protocol error: {0}")]
    Mcp(#[from] rmcp::ErrorData),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Server error: {0}")]
    Server(String),
}

/// Explicit CLI managed dev mode (`nvim-pilot dev --managed ...`).
pub async fn server_managed_dev(
    args: &[std::ffi::OsString],
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    server::debug::cockpit::run_managed_dev_cli(args).await
}

//! `rr-daemon` — Out-of-process crashproof Rust Audio Engine Daemon with Unix Socket / Windows
//! Named Pipe IPC, `STATE_FULL` / RFC 7396 `STATE_DELTA` (10k ring), internal Watchdog,
//! and UI crash/freeze survival.

pub mod engine;
pub mod engine_config;
mod engine_ipc;
pub mod error;
pub mod ipc;
pub mod protocol;
pub mod state;
pub mod watchdog;

pub use engine::DaemonEngine;
pub use engine_config::EngineConfig;
pub use error::{DaemonError, Result};
pub use ipc::{default_ipc_endpoint, temp_ipc_path, IpcClient, IpcServer};
pub use protocol::{
    apply_json_merge_patch, compute_json_merge_patch, read_frame, write_frame, DaemonCommand,
    IpcEnvelope, IpcMessage, MAX_FRAME_BYTES, PROTOCOL_VERSION,
};
pub use state::{
    AlertSeverity, DaemonAlert, DaemonStateSnapshot, RecordedDelta, StateStore, TransportState,
    UiLinkState, DELTA_RING_CAPACITY,
};
pub use watchdog::{
    current_rss_bytes, WatchdogConfig, WatchdogEvaluator, WatchdogInputs, WatchdogVerdict,
    CRITICAL_AUDIO_STALL_MS, DAEMON_STALL_EXIT_CODE, DEFAULT_RSS_CEILING_BYTES,
    UI_HEARTBEAT_TIMEOUT_MS, WATCHDOG_INTERVAL_MS,
};

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-daemon"
}

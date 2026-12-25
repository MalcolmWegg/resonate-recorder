//! `rr-diagnostics` — Zero-admin RT callback jitter/DPC monitor, active Set Mode DPC reduction,
//! Pre-Flight cart health check, ETW kernel-DPC driver attribution, wedged-driver detector with
//! 2-in-30s anti-loop circuit breaker, battery/UPS monitoring, and silent zero-telemetry updates.

pub mod driver_advice;
pub mod error;
pub mod etw_dpc;
pub mod full_speed;
pub mod host_probe;
pub mod installer;
pub mod jitter;
pub mod power_ups;
pub mod preflight;
pub mod releases;
pub mod semver;
pub mod set_mode;
pub mod updater;
pub mod wedge_reset;

pub use driver_advice::advice_for_driver;
pub use error::{DiagnosticsError, Result};
pub use etw_dpc::{
    parse_kernel_event, BlockTally, DriverBlocks, DriverReport, KernelBlock, LoadedDrivers,
    BLOCK_LIMIT_US, PERF_INFO_GUID, UNKNOWN_DRIVER,
};
pub use full_speed::{full_speed, keep_this_process_fast, normal_speed, FullSpeed};
pub use host_probe::{probe_host, HostProbe};
pub use installer::{download_installer, find_installer, InstallerKind};
pub use jitter::{
    create_jitter_monitor, DpcSeverity, JitterAnalyzer, JitterProbe, JitterSample, JitterSummary,
    JitterThresholds, JITTER_RING_CAPACITY,
};
pub use power_ups::{query_power_status, PowerHealth, PowerSource, PowerStatus};
pub use preflight::{
    benchmark_sequential_write_mb_s, required_bitrate_mb_s, run_preflight, CheckStatus,
    HostAuditInputs, PreflightItem, PreflightReport,
};
pub use releases::{compare_with_newest, parse_release_list};
pub use semver::{parse_semver, SemVer};
pub use set_mode::{select_non_core_zero, SetModeConfig, SetModeGuard, SetModeStatus};
pub use updater::{
    check_for_update, parse_release_json, spawn_silent_update_check, ReleaseAsset, ReleaseInfo,
    UpdateCheckResult, UpdateConfig, DEFAULT_UPDATE_ENDPOINT, DEFAULT_UPDATE_TIMEOUT_MS,
};
pub use wedge_reset::{
    WedgeAction, WedgeDetector, WedgeTrigger, CIRCUIT_BREAKER_MAX_RESETS,
    CIRCUIT_BREAKER_WINDOW_MS, HARD_STALL_MS, RECONNECT_PROBE_INTERVAL_MS,
    STUCK_DMA_CONSECUTIVE_BLOCKS,
};

pub fn crate_name() -> &'static str {
    "rr-diagnostics"
}

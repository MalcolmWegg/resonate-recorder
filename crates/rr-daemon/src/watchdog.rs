//! Internal Daemon Watchdog (`docs/RELIABILITY_AND_DPC.md` §1.4):
//! monitors RT callback liveness (`250 ms` check cadence, `> 500 ms` critical stall),
//! disk write queue depth, UI heartbeat degradation (`> 3 s`), and process RSS ceiling (`4 GiB`).

use serde::{Deserialize, Serialize};

/// Watchdog check cadence (`250 ms`).
pub const WATCHDOG_INTERVAL_MS: u64 = 250;
/// Critical audio stall threshold (`500 ms`, `RELIABILITY_AND_DPC.md` §1.4).
pub const CRITICAL_AUDIO_STALL_MS: u64 = 500;
/// UI heartbeat timeout before marking UI as `Degraded` (`3_000 ms`).
pub const UI_HEARTBEAT_TIMEOUT_MS: u64 = 3_000;
/// Default RSS memory ceiling (`4 GiB`).
pub const DEFAULT_RSS_CEILING_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Daemon exit code on unrecoverable audio engine restart failure (`0xRR01` -> `0x5201`).
pub const DAEMON_STALL_EXIT_CODE: i32 = 0x5201;

/// Configuration for [`WatchdogEvaluator`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WatchdogConfig {
    pub buffer_period_ms: f64,
    pub critical_stall_ms: u64,
    pub ui_timeout_ms: u64,
    pub queue_high_water_ratio: f32,
    pub rss_ceiling_bytes: u64,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            buffer_period_ms: 5.333,
            critical_stall_ms: CRITICAL_AUDIO_STALL_MS,
            ui_timeout_ms: UI_HEARTBEAT_TIMEOUT_MS,
            queue_high_water_ratio: 0.75,
            rss_ceiling_bytes: DEFAULT_RSS_CEILING_BYTES,
        }
    }
}

/// Live telemetry sample fed to the watchdog every 250 ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchdogInputs {
    pub audio_active: bool,
    pub ms_since_last_audio_cb: u64,
    pub max_drive_queue_ratio: f32,
    pub ui_connected: bool,
    pub ms_since_last_ui_pong: u64,
    pub rss_bytes: u64,
}

/// Actionable findings emitted by one watchdog sweep.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WatchdogVerdict {
    pub audio_late_warning: bool,
    pub critical_audio_stall: bool,
    pub queue_high_water: bool,
    pub ui_degraded: bool,
    pub rss_ceiling_exceeded: bool,
}

/// Pure, deterministic watchdog evaluator.
#[derive(Debug, Clone)]
pub struct WatchdogEvaluator {
    cfg: WatchdogConfig,
}

impl WatchdogEvaluator {
    pub fn new(cfg: WatchdogConfig) -> Self {
        Self { cfg }
    }

    /// Evaluate live daemon telemetry against configured safety thresholds.
    pub fn evaluate(&self, inp: WatchdogInputs) -> WatchdogVerdict {
        let warn_cb_ms = (self.cfg.buffer_period_ms * 2.0 + 5.0).ceil() as u64;
        WatchdogVerdict {
            audio_late_warning: inp.audio_active && inp.ms_since_last_audio_cb > warn_cb_ms,
            critical_audio_stall: inp.audio_active
                && inp.ms_since_last_audio_cb > self.cfg.critical_stall_ms,
            queue_high_water: inp.max_drive_queue_ratio >= self.cfg.queue_high_water_ratio,
            ui_degraded: inp.ui_connected && inp.ms_since_last_ui_pong > self.cfg.ui_timeout_ms,
            rss_ceiling_exceeded: inp.rss_bytes > self.cfg.rss_ceiling_bytes,
        }
    }
}

/// Read current process Resident Set Size (RSS) in bytes (Linux `/proc/self/statm`).
pub fn current_rss_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
        let Ok(statm) = std::fs::read_to_string("/proc/self/statm") else {
            return 0;
        };
        let pages: u64 = statm
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        pages.saturating_mul(4096)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

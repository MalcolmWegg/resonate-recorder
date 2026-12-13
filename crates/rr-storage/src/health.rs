//! Per-drive free space, Q39 dynamic `HH:MM left` thresholds, write-latency tracking (avg/p95/p99),
//! and RAM write-behind queue fill alarms (`75%` Warning / `95%` Critical).

use std::collections::VecDeque;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::Result;

/// Q39 Remaining-time warning threshold (`< 60 minutes` = Amber).
pub const WARN_MINUTES_LEFT: u32 = 60;
/// Q39 Remaining-time critical threshold (`< 15 minutes` = Crimson).
pub const CRITICAL_MINUTES_LEFT: u32 = 15;
/// RAM write-behind queue warning fill ratio (`75%`, `RELIABILITY_AND_DPC.md` §4.4).
pub const QUEUE_WARN_RATIO: f32 = 0.75;
/// RAM write-behind queue critical fill ratio (`95%`, `RELIABILITY_AND_DPC.md` §4.4).
pub const QUEUE_CRITICAL_RATIO: f32 = 0.95;

/// Drive health status exposed to UI pills and Sound Report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DriveHealthLevel {
    #[default]
    Healthy,
    Warning,
    Critical,
    Offline,
}

/// Snapshot of a single drive's space, remaining recording time, latency, and queue depth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriveHealthSnapshot {
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub remaining_minutes: u32,
    pub remaining_hhmm: String,
    pub queue_used_bytes: usize,
    pub queue_capacity_bytes: usize,
    pub queue_fill_ratio: f32,
    pub write_latency_avg_us: u64,
    pub write_latency_p95_us: u64,
    pub write_latency_p99_us: u64,
    pub level: DriveHealthLevel,
    pub alert_message: Option<String>,
}

/// Rolling write-latency window (`256` recent disk write operations).
#[derive(Debug, Clone)]
pub struct WriteLatencyTracker {
    samples_us: VecDeque<u64>,
    capacity: usize,
}

impl Default for WriteLatencyTracker {
    fn default() -> Self {
        Self::new(256)
    }
}

impl WriteLatencyTracker {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(8);
        Self {
            samples_us: VecDeque::with_capacity(cap),
            capacity: cap,
        }
    }

    pub fn record(&mut self, duration_us: u64) {
        if self.samples_us.len() >= self.capacity {
            self.samples_us.pop_front();
        }
        self.samples_us.push_back(duration_us);
    }

    /// Return `(avg_us, p95_us, p99_us)`.
    pub fn stats(&self) -> (u64, u64, u64) {
        if self.samples_us.is_empty() {
            return (0, 0, 0);
        }
        let mut sorted: Vec<u64> = self.samples_us.iter().copied().collect();
        sorted.sort_unstable();
        let sum: u128 = sorted.iter().map(|&v| v as u128).sum();
        let avg = (sum / sorted.len() as u128) as u64;
        let p95_idx = (((sorted.len() - 1) as f64) * 0.95).ceil() as usize;
        let p99_idx = (((sorted.len() - 1) as f64) * 0.99).ceil() as usize;
        (avg, sorted[p95_idx], sorted[p99_idx])
    }
}

/// Compute remaining recording minutes from free space & active recording format (Q39).
pub fn compute_remaining_minutes(
    free_bytes: u64,
    armed_channels: usize,
    sample_rate: u32,
    bytes_per_sample: usize,
) -> u32 {
    let bps = (armed_channels.max(1) as u64)
        .saturating_mul(sample_rate.max(1) as u64)
        .saturating_mul(bytes_per_sample.max(1) as u64);
    if bps == 0 {
        return u32::MAX;
    }
    let secs = free_bytes / bps;
    (secs / 60).min(u32::MAX as u64) as u32
}

/// Format minutes as `"HH:MM left"` for Q39 status pills.
pub fn format_remaining_hhmm(minutes: u32) -> String {
    let hours = minutes / 60;
    let mins = minutes % 60;
    format!("{hours:02}:{mins:02} left")
}

/// Inputs to [`evaluate_drive_health`].
#[derive(Debug, Clone)]
pub struct DriveHealthInput {
    pub label: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub armed_channels: usize,
    pub sample_rate: u32,
    pub bytes_per_sample: usize,
    pub queue_used_bytes: usize,
    pub queue_capacity_bytes: usize,
    pub latency_us: (u64, u64, u64),
}

/// Classify drive health combining Q39 remaining time and §4.4 queue depth alarms.
pub fn evaluate_drive_health(input: &DriveHealthInput) -> DriveHealthSnapshot {
    let remaining_minutes = compute_remaining_minutes(
        input.free_bytes,
        input.armed_channels,
        input.sample_rate,
        input.bytes_per_sample,
    );
    let queue_fill_ratio = if input.queue_capacity_bytes == 0 {
        0.0
    } else {
        (input.queue_used_bytes as f32 / input.queue_capacity_bytes as f32).clamp(0.0, 1.0)
    };

    let (level, alert_message) = if queue_fill_ratio >= QUEUE_CRITICAL_RATIO {
        (
            DriveHealthLevel::Critical,
            Some("DRIVE STALL IMMINENT (queue >= 95%)".into()),
        )
    } else if remaining_minutes < CRITICAL_MINUTES_LEFT {
        (
            DriveHealthLevel::Critical,
            Some(format!(
                "LOW SPACE CRITICAL ({} min left)",
                remaining_minutes
            )),
        )
    } else if queue_fill_ratio >= QUEUE_WARN_RATIO {
        (
            DriveHealthLevel::Warning,
            Some("DRIVE QUEUE HIGH (queue >= 75%)".into()),
        )
    } else if remaining_minutes < WARN_MINUTES_LEFT {
        (
            DriveHealthLevel::Warning,
            Some(format!(
                "LOW SPACE WARNING ({} min left)",
                remaining_minutes
            )),
        )
    } else {
        (DriveHealthLevel::Healthy, None)
    };

    DriveHealthSnapshot {
        label: input.label.clone(),
        free_bytes: input.free_bytes,
        total_bytes: input.total_bytes,
        remaining_minutes,
        remaining_hhmm: format_remaining_hhmm(remaining_minutes),
        queue_used_bytes: input.queue_used_bytes,
        queue_capacity_bytes: input.queue_capacity_bytes,
        queue_fill_ratio,
        write_latency_avg_us: input.latency_us.0,
        write_latency_p95_us: input.latency_us.1,
        write_latency_p99_us: input.latency_us.2,
        level,
        alert_message,
    }
}

/// Query `(free_bytes, total_bytes)` for the filesystem containing `path`.
pub fn query_disk_space(path: &Path) -> Result<(u64, u64)> {
    #[cfg(unix)]
    {
        unix_space::query(path)
    }
    #[cfg(windows)]
    {
        windows_space::query(path)
    }
}

#[cfg(unix)]
mod unix_space {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use crate::error::{Result, StorageError};

    #[repr(C)]
    struct StatVfs {
        f_bsize: u64,
        f_frsize: u64,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: u64,
        f_flag: u64,
        f_namemax: u64,
        _spare: [i32; 6],
    }

    extern "C" {
        fn statvfs(path: *const i8, buf: *mut StatVfs) -> i32;
    }

    pub fn query(path: &Path) -> Result<(u64, u64)> {
        let probe = if path.exists() {
            path
        } else {
            path.parent().unwrap_or_else(|| Path::new("/"))
        };
        let cstr = CString::new(probe.as_os_str().as_bytes())
            .map_err(|e| StorageError::InvalidConfig(e.to_string()))?;
        let mut st: StatVfs = unsafe { std::mem::zeroed() };
        // SAFETY: Valid NUL-terminated path and writable StatVfs buffer.
        let rc = unsafe { statvfs(cstr.as_ptr(), &mut st) };
        if rc != 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        let unit = if st.f_frsize > 0 {
            st.f_frsize
        } else {
            st.f_bsize
        };
        let free = st.f_bavail.saturating_mul(unit);
        let total = st.f_blocks.saturating_mul(unit);
        Ok((free, total))
    }
}

#[cfg(windows)]
mod windows_space {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use crate::error::{Result, StorageError};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    pub fn query(path: &Path) -> Result<(u64, u64)> {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        // SAFETY: NUL-terminated UTF-16 path and valid output pointers.
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
        if ok == 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        Ok((avail, total))
    }
}

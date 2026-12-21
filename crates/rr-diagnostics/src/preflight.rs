//! Non-blocking Pre-Flight Cart Health Check (`docs/RELIABILITY_AND_DPC.md` §2.3).
//!
//! Evaluates Power Plan, USB Selective Suspend, PCIe ASPM, Defender Exclusions, Wi-Fi/BT,
//! FAT32 4 GiB limits, sequential write throughput headroom (>= 3x active bitrate), and
//! ASIO buffer size advice.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::error::Result;

/// Outcome of a single Pre-Flight health check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    /// Not measured on this system (never counted as a pass).
    Unknown,
}

/// Individual diagnostic item reported by [`run_preflight`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightItem {
    pub id: String,
    pub label: String,
    pub status: CheckStatus,
    pub detail: String,
    pub remediation: Option<String>,
}

/// System/host telemetry inputs fed into Pre-Flight evaluation. Every host property is an
/// `Option`: `None` means "not measured on this system" and is reported as
/// [`CheckStatus::Unknown`] — a check is never reported as passing unless it was measured.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HostAuditInputs {
    pub high_performance_power_plan: Option<bool>,
    pub usb_selective_suspend_enabled: Option<bool>,
    pub pcie_aspm_enabled: Option<bool>,
    pub defender_excluded_paths: Option<bool>,
    pub wifi_or_bt_active: Option<bool>,
    pub record_paths: Vec<PathBuf>,
    /// `(record path, filesystem type)`; an empty list means the filesystems were not probed.
    pub filesystem_types: Vec<(PathBuf, String)>,
    pub active_channels: usize,
    pub sample_rate: u32,
    pub bytes_per_sample: usize,
    /// Actual driver buffer size in frames (`None` = no live stream).
    pub current_buffer_frames: Option<usize>,
    /// Measured callback jitter p99 (`None` = no live stream to measure).
    pub measured_jitter_p99_us: Option<u64>,
    /// Size in bytes for sequential write benchmark (`0` skips disk write probe).
    pub benchmark_bytes: usize,
}

/// Aggregate Pre-Flight Cart Health Report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightReport {
    pub overall: CheckStatus,
    pub items: Vec<PreflightItem>,
}

impl PreflightReport {
    pub fn has_failures(&self) -> bool {
        self.overall == CheckStatus::Fail
    }
}

/// Required sustained data rate in MB/s for `channels * bytes_per_sample * sample_rate`.
#[inline]
pub fn required_bitrate_mb_s(channels: usize, sample_rate: u32, bytes_per_sample: usize) -> f64 {
    let bytes_per_sec = (channels as f64) * (sample_rate as f64) * (bytes_per_sample as f64);
    bytes_per_sec / (1024.0 * 1024.0)
}

/// Measure sequential write speed in MB/s on `dir` using a temporary file that is always deleted.
pub fn benchmark_sequential_write_mb_s(dir: &Path, total_bytes: usize) -> Result<f64> {
    fs::create_dir_all(dir)?;
    let probe_path = dir.join(".rr-preflight-bench.tmp");
    let block = vec![0x5Au8; 256 * 1024];
    let start = Instant::now();
    let write_res = (|| -> Result<()> {
        let mut f = File::create(&probe_path)?;
        let mut remaining = total_bytes.max(64 * 1024);
        while remaining > 0 {
            let chunk = remaining.min(block.len());
            f.write_all(&block[..chunk])?;
            remaining -= chunk;
        }
        f.sync_all()?;
        Ok(())
    })();
    let _ = fs::remove_file(&probe_path);
    write_res?;

    let elapsed = start.elapsed().as_secs_f64().max(1e-6);
    Ok(((total_bytes.max(64 * 1024)) as f64 / (1024.0 * 1024.0)) / elapsed)
}

struct BoolCheck<'a> {
    id: &'a str,
    label: &'a str,
    /// Measured value of the property (`None` = not measured).
    measured: Option<bool>,
    /// Value of the property that is healthy for recording.
    healthy_when: bool,
    healthy_detail: &'a str,
    unhealthy_detail: &'a str,
    unhealthy_status: CheckStatus,
    remediation: &'a str,
}

fn bool_item(c: BoolCheck<'_>) -> PreflightItem {
    let (status, detail, remediation) = match c.measured {
        None => (
            CheckStatus::Unknown,
            "Not measured on this system — verify manually".to_owned(),
            None,
        ),
        Some(v) if v == c.healthy_when => (CheckStatus::Pass, c.healthy_detail.to_owned(), None),
        Some(_) => (
            c.unhealthy_status,
            c.unhealthy_detail.to_owned(),
            Some(c.remediation.to_owned()),
        ),
    };
    PreflightItem {
        id: c.id.into(),
        label: c.label.into(),
        status,
        detail,
        remediation,
    }
}

/// Execute the full Pre-Flight Cart Health Check (`RELIABILITY_AND_DPC.md` §2.3).
pub fn run_preflight(inputs: &HostAuditInputs) -> PreflightReport {
    let mut items = Vec::with_capacity(8);
    items.push(bool_item(BoolCheck {
        id: "power_plan",
        label: "Power Plan",
        measured: inputs.high_performance_power_plan,
        healthy_when: true,
        healthy_detail: "High/Ultimate Performance (performance CPU governor) active",
        unhealthy_detail: "Balanced/power-saving CPU policy detected",
        unhealthy_status: CheckStatus::Warn,
        remediation: "Switch to High/Ultimate Performance (Windows) or the 'performance' CPU governor (Linux)",
    }));
    items.push(bool_item(BoolCheck {
        id: "usb_selective_suspend",
        label: "USB Selective Suspend",
        measured: inputs.usb_selective_suspend_enabled,
        healthy_when: false,
        healthy_detail: "Disabled",
        unhealthy_detail: "USB selective suspend / autosuspend is enabled",
        unhealthy_status: CheckStatus::Warn,
        remediation: "Disable USB selective suspend (Windows Power Options) or usbcore.autosuspend=-1 (Linux)",
    }));
    items.push(bool_item(BoolCheck {
        id: "pcie_aspm",
        label: "PCIe Link State Power Management (ASPM)",
        measured: inputs.pcie_aspm_enabled,
        healthy_when: false,
        healthy_detail: "Disabled / performance policy",
        unhealthy_detail: "PCIe ASPM power saving is enabled",
        unhealthy_status: CheckStatus::Warn,
        remediation: "Disable PCIe ASPM to prevent Dante NIC / audio bus latency spikes",
    }));
    items.push(bool_item(BoolCheck {
        id: "defender_exclusions",
        label: "Antivirus / Defender Exclusions",
        measured: inputs.defender_excluded_paths,
        healthy_when: true,
        healthy_detail: "Record paths excluded from real-time AV scanning",
        unhealthy_detail: "Primary or Backup record path is NOT excluded from real-time scanning",
        unhealthy_status: CheckStatus::Fail,
        remediation: "Add Primary and Backup record roots to the antivirus exclusions",
    }));
    items.push(bool_item(BoolCheck {
        id: "wireless_adapters",
        label: "Wi-Fi / Bluetooth Adapters",
        measured: inputs.wifi_or_bt_active,
        healthy_when: false,
        healthy_detail: "No active Wi-Fi or Bluetooth adapter",
        unhealthy_detail: "Wi-Fi or Bluetooth active (can cause driver latency spikes)",
        unhealthy_status: CheckStatus::Warn,
        remediation: "Disable Wi-Fi/BT if not required for LAN Web Companion or BLE TC",
    }));

    // FAT32 4 GiB limit check (only if the record filesystems were actually probed)
    let fat32_paths: Vec<String> = inputs
        .filesystem_types
        .iter()
        .filter(|(_, fs)| fs.eq_ignore_ascii_case("FAT32"))
        .map(|(p, _)| p.display().to_string())
        .collect();
    let probed: Vec<String> = inputs
        .filesystem_types
        .iter()
        .map(|(p, fs)| format!("{} = {fs}", p.display()))
        .collect();
    items.push(PreflightItem {
        id: "filesystem_fat32".into(),
        label: "Filesystem 4 GiB Limit Check".into(),
        status: if inputs.filesystem_types.is_empty() {
            CheckStatus::Unknown
        } else if fat32_paths.is_empty() {
            CheckStatus::Pass
        } else {
            CheckStatus::Fail
        },
        detail: if inputs.filesystem_types.is_empty() {
            "Record filesystems not measured — verify manually".into()
        } else if fat32_paths.is_empty() {
            format!("No FAT32 record destinations ({})", probed.join(", "))
        } else {
            format!("FAT32 detected on: {}", fat32_paths.join(", "))
        },
        remediation: (!fat32_paths.is_empty())
            .then(|| "Reformat removable media to exFAT (128 KB allocation) or NTFS".into()),
    });

    // Sequential write benchmark (3x headroom over required bitrate)
    let req_mb_s = required_bitrate_mb_s(
        inputs.active_channels,
        inputs.sample_rate,
        inputs.bytes_per_sample,
    );
    let min_safe_mb_s = (req_mb_s * 3.0).max(30.0);
    if inputs.benchmark_bytes > 0 {
        for path in &inputs.record_paths {
            let (status, detail, remediation) =
                match benchmark_sequential_write_mb_s(path, inputs.benchmark_bytes) {
                    Ok(mb_s) if mb_s >= min_safe_mb_s => (
                        CheckStatus::Pass,
                        format!("{mb_s:.1} MB/s sustained (need >= {min_safe_mb_s:.1} MB/s for 3x headroom)"),
                        None,
                    ),
                    Ok(mb_s) => (
                        CheckStatus::Warn,
                        format!("{mb_s:.1} MB/s sustained (need >= {min_safe_mb_s:.1} MB/s for 3x headroom)"),
                        Some("Use faster NVMe/SATA SSD or UHS-II V60/V90 SD card".to_owned()),
                    ),
                    Err(err) => (
                        CheckStatus::Fail,
                        format!("Benchmark failed: {err}"),
                        Some("Verify drive is mounted, writable, and not write-protected".to_owned()),
                    ),
                };
            items.push(PreflightItem {
                id: format!("disk_bench_{}", path.display()),
                label: format!("Write Speed ({})", path.display()),
                status,
                detail,
                remediation,
            });
        }
    }

    // Driver buffer advisor — only with a live stream (real buffer size + real jitter).
    items.push(match (inputs.current_buffer_frames, inputs.measured_jitter_p99_us) {
        (Some(buffer), Some(jitter)) => {
            let advised = if jitter > 3_000 {
                1024
            } else if jitter > 1_000 {
                512
            } else {
                buffer
            };
            let warn = buffer < advised;
            PreflightItem {
                id: "asio_buffer_advisor".into(),
                label: "Audio Buffer Advisor".into(),
                status: if warn { CheckStatus::Warn } else { CheckStatus::Pass },
                detail: if warn {
                    format!("Buffer {buffer} samples with p99 jitter {jitter} µs — recommend >= {advised} samples")
                } else {
                    format!("Buffer {buffer} samples adequate for p99 jitter {jitter} µs")
                },
                remediation: warn.then(|| {
                    format!("Increase the driver buffer size to >= {advised} samples between takes")
                }),
            }
        }
        _ => PreflightItem {
            id: "asio_buffer_advisor".into(),
            label: "Audio Buffer Advisor".into(),
            status: CheckStatus::Unknown,
            detail: "No live audio stream — select an interface to measure buffer and jitter".into(),
            remediation: None,
        },
    });

    let overall = if items.iter().any(|i| i.status == CheckStatus::Fail) {
        CheckStatus::Fail
    } else if items.iter().any(|i| i.status == CheckStatus::Warn) {
        CheckStatus::Warn
    } else if items.iter().any(|i| i.status == CheckStatus::Pass) {
        CheckStatus::Pass
    } else {
        CheckStatus::Unknown
    };

    PreflightReport { overall, items }
}

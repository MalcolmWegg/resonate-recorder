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

/// System/host telemetry inputs fed into Pre-Flight evaluation (platform-queried or test-injected).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostAuditInputs {
    pub high_performance_power_plan: bool,
    pub usb_selective_suspend_enabled: bool,
    pub pcie_aspm_enabled: bool,
    pub defender_excluded_paths: bool,
    pub wifi_or_bt_active: bool,
    pub record_paths: Vec<PathBuf>,
    pub filesystem_types: Vec<(PathBuf, String)>,
    pub active_channels: usize,
    pub sample_rate: u32,
    pub bytes_per_sample: usize,
    pub current_asio_buffer: usize,
    pub measured_jitter_p99_us: u64,
    /// Size in bytes for sequential write benchmark (`0` skips disk write probe).
    pub benchmark_bytes: usize,
}

impl Default for HostAuditInputs {
    fn default() -> Self {
        Self {
            high_performance_power_plan: true,
            usb_selective_suspend_enabled: false,
            pcie_aspm_enabled: false,
            defender_excluded_paths: true,
            wifi_or_bt_active: false,
            record_paths: Vec::new(),
            filesystem_types: Vec::new(),
            active_channels: 64,
            sample_rate: 48_000,
            bytes_per_sample: 3,
            current_asio_buffer: 512,
            measured_jitter_p99_us: 200,
            benchmark_bytes: 4 * 1024 * 1024,
        }
    }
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

/// Execute the full Pre-Flight Cart Health Check (`RELIABILITY_AND_DPC.md` §2.3).
pub fn run_preflight(inputs: &HostAuditInputs) -> PreflightReport {
    let mut items = Vec::with_capacity(8);

    items.push(PreflightItem {
        id: "power_plan".into(),
        label: "Power Plan".into(),
        status: if inputs.high_performance_power_plan {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: if inputs.high_performance_power_plan {
            "High/Ultimate Performance active".into()
        } else {
            "Balanced/Power Saver plan detected".into()
        },
        remediation: (!inputs.high_performance_power_plan).then(|| {
            "Switch Windows Power Plan to High Performance or Ultimate Performance".into()
        }),
    });

    items.push(PreflightItem {
        id: "usb_selective_suspend".into(),
        label: "USB Selective Suspend".into(),
        status: if inputs.usb_selective_suspend_enabled {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        },
        detail: if inputs.usb_selective_suspend_enabled {
            "USB Selective Suspend is enabled".into()
        } else {
            "Disabled".into()
        },
        remediation: inputs
            .usb_selective_suspend_enabled
            .then(|| "Disable USB Selective Suspend in Power Options to avoid audio drops".into()),
    });

    items.push(PreflightItem {
        id: "pcie_aspm".into(),
        label: "PCIe Link State Power Management (ASPM)".into(),
        status: if inputs.pcie_aspm_enabled {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        },
        detail: if inputs.pcie_aspm_enabled {
            "PCIe ASPM enabled on NIC/audio bus".into()
        } else {
            "Disabled".into()
        },
        remediation: inputs
            .pcie_aspm_enabled
            .then(|| "Disable PCIe ASPM to prevent Dante NIC latency spikes".into()),
    });

    items.push(PreflightItem {
        id: "defender_exclusions".into(),
        label: "Antivirus / Defender Exclusions".into(),
        status: if inputs.defender_excluded_paths {
            CheckStatus::Pass
        } else {
            CheckStatus::Fail
        },
        detail: if inputs.defender_excluded_paths {
            "Record paths excluded from real-time AV scanning".into()
        } else {
            "Primary or Backup record path is NOT excluded from real-time scanning".into()
        },
        remediation: (!inputs.defender_excluded_paths)
            .then(|| "Add Primary and Backup record roots to Windows Defender exclusions".into()),
    });

    items.push(PreflightItem {
        id: "wireless_adapters".into(),
        label: "Wi-Fi / Bluetooth Adapters".into(),
        status: if inputs.wifi_or_bt_active {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        },
        detail: if inputs.wifi_or_bt_active {
            "Wi-Fi or Bluetooth active (may cause Netwtw10.sys DPC spikes)".into()
        } else {
            "Inactive / Airplane Mode".into()
        },
        remediation: inputs
            .wifi_or_bt_active
            .then(|| "Disable Wi-Fi/BT if not required for LAN Web Companion or BLE TC".into()),
    });

    // FAT32 4 GiB limit check
    let fat32_paths: Vec<String> = inputs
        .filesystem_types
        .iter()
        .filter(|(_, fs)| fs.eq_ignore_ascii_case("FAT32"))
        .map(|(p, _)| p.display().to_string())
        .collect();
    items.push(PreflightItem {
        id: "filesystem_fat32".into(),
        label: "Filesystem 4 GiB Limit Check".into(),
        status: if fat32_paths.is_empty() {
            CheckStatus::Pass
        } else {
            CheckStatus::Fail
        },
        detail: if fat32_paths.is_empty() {
            "No FAT32 record destinations detected".into()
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
            match benchmark_sequential_write_mb_s(path, inputs.benchmark_bytes) {
                Ok(mb_s) => {
                    let status = if mb_s >= min_safe_mb_s {
                        CheckStatus::Pass
                    } else {
                        CheckStatus::Warn
                    };
                    items.push(PreflightItem {
                        id: format!("disk_bench_{}", path.display()),
                        label: format!("Write Speed ({})", path.display()),
                        status,
                        detail: format!(
                            "{mb_s:.1} MB/s sustained (need >= {min_safe_mb_s:.1} MB/s for 3x headroom)"
                        ),
                        remediation: (status != CheckStatus::Pass)
                            .then(|| "Use faster NVMe/SATA SSD or UHS-II V60/V90 SD card".into()),
                    });
                }
                Err(err) => {
                    items.push(PreflightItem {
                        id: format!("disk_bench_{}", path.display()),
                        label: format!("Write Speed ({})", path.display()),
                        status: CheckStatus::Fail,
                        detail: format!("Benchmark failed: {err}"),
                        remediation: Some(
                            "Verify drive is mounted, writable, and not write-protected".into(),
                        ),
                    });
                }
            }
        }
    }

    // ASIO Buffer Advisor
    let advised = if inputs.measured_jitter_p99_us > 3_000 {
        1024
    } else if inputs.measured_jitter_p99_us > 1_000 {
        512
    } else {
        inputs.current_asio_buffer
    };
    let asio_warn = inputs.current_asio_buffer < advised;
    items.push(PreflightItem {
        id: "asio_buffer_advisor".into(),
        label: "ASIO Buffer Advisor".into(),
        status: if asio_warn {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        },
        detail: if asio_warn {
            format!(
                "Buffer {} samples with p99 jitter {} µs — recommend >= {} samples",
                inputs.current_asio_buffer, inputs.measured_jitter_p99_us, advised
            )
        } else {
            format!(
                "Buffer {} samples adequate for current jitter",
                inputs.current_asio_buffer
            )
        },
        remediation: asio_warn
            .then(|| format!("Increase ASIO buffer size to >= {advised} samples between takes")),
    });

    let overall = if items.iter().any(|i| i.status == CheckStatus::Fail) {
        CheckStatus::Fail
    } else if items.iter().any(|i| i.status == CheckStatus::Warn) {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };

    PreflightReport { overall, items }
}

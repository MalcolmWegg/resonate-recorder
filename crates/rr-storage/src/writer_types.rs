//! Configuration, auto-split policy, chaos fault injection, and report types for [`crate::DriveWriterHandle`].

use std::path::PathBuf;

use rr_bwf::WriterConfig;
use serde::{Deserialize, Serialize};

use crate::checksum::FileChecksums;

/// Default RAM write-behind queue budget per drive (`128 MiB`, `RELIABILITY_AND_DPC.md` §4.4).
pub const DEFAULT_QUEUE_BYTES: usize = 128 * 1024 * 1024;
/// Minimum configurable RAM write-behind queue (`4 MiB` for tests, `64 MiB` production preset).
pub const MIN_QUEUE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum configurable RAM write-behind queue (`256 MiB`).
pub const MAX_QUEUE_BYTES: usize = 256 * 1024 * 1024;

/// Sample-accurate Auto-Split policy (`RELIABILITY_AND_DPC.md` §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AutoSplitMode {
    #[default]
    Off,
    Size2Gb,
    Size4Gb,
    Duration30Min,
    Duration60Min,
    CustomBytes(u64),
}

impl AutoSplitMode {
    /// Maximum audio payload frames per part before seamless `_PART2` rollover (`None` = no split).
    pub fn max_frames_per_part(self, sample_rate: u32, frame_bytes: u64) -> Option<u64> {
        let fb = frame_bytes.max(1);
        match self {
            Self::Off => None,
            Self::Size2Gb => Some((2u64 * 1024 * 1024 * 1024) / fb),
            Self::Size4Gb => Some((4u64 * 1024 * 1024 * 1024) / fb),
            Self::Duration30Min => Some(30 * 60 * (sample_rate as u64)),
            Self::Duration60Min => Some(60 * 60 * (sample_rate as u64)),
            Self::CustomBytes(b) => Some((b / fb).max(1)),
        }
    }
}

/// Deterministic fault-injection hooks for CT-111-B chaos tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DriveFaultInjection {
    #[default]
    None,
    /// Simulate sudden USB/drive disconnect once `frames_written >= at_frame`.
    DisconnectAtFrame(u64),
    /// Simulate `ENOSPC` disk-full error once `bytes_written >= at_bytes`.
    EnospcAtBytes(u64),
    /// Inject a slow-drive stall (`stall_ms`) on every write block to test RAM queue absorption.
    SlowWriteStallMs(u64),
}

/// Configuration for a single [`crate::DriveWriterHandle`].
#[derive(Debug, Clone)]
pub struct DriveWriterConfig {
    pub drive_label: String,
    pub path: PathBuf,
    pub bwf_config: WriterConfig,
    pub queue_capacity_bytes: usize,
    pub auto_split: AutoSplitMode,
    pub fault_injection: DriveFaultInjection,
}

/// Completed part file record emitted when a writer finalizes or auto-splits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrittenPartInfo {
    pub part_number: u32,
    pub path: PathBuf,
    pub frames_written: u64,
    pub start_time_reference: u64,
    pub checksums: FileChecksums,
}

/// Summary returned after finalizing a [`crate::DriveWriterHandle`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveTakeReport {
    pub drive_label: String,
    pub parts: Vec<WrittenPartInfo>,
    pub total_frames: u64,
    pub failed_at_sample: Option<u64>,
    pub failure_reason: Option<String>,
    pub write_latency_us: (u64, u64, u64),
}

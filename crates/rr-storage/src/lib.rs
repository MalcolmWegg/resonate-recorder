//! `rr-storage` — Dual + 3rd full drive mirroring, non-blocking RAM write-behind queues,
//! sample-accurate `_PART2` auto-split, SD card health/Safe Eject/exFAT guard, Volume GUID binding,
//! XXH64 + SHA-256 read-back verification, Silverstack `.mhl`/`.sha256`, Catch-Up Sync,
//! `rclone` cloud uploader, portable `project.json` + SQLite WAL + `audit.jsonl`, Snapshots, and Conform.

pub mod catchup;
pub mod checksum;
pub mod cloud_rclone;
pub mod conform;
pub mod error;
pub mod health;
pub mod mhl;
pub mod mirror;
pub mod project_db;
pub mod sd_card;
pub mod snapshots;
pub mod template;
pub mod volume_guid;
pub mod writer_thread;
pub mod writer_types;

pub use catchup::{run_catchup_sync, CatchUpReport};
pub use checksum::{
    hash_file_readback, verify_file_readback_sha256, verify_mirror_pair, FileChecksums,
    StreamHasher,
};
pub use cloud_rclone::{
    build_rclone_args, CloudTarget, CloudUploadConfig, CloudUploadQueue, CloudUploadStatus,
};
pub use conform::{
    place_by_timecode_merge, split_poly_to_mono, stitch_auto_split_parts, ConformMergeReport,
};
pub use error::{Result, StorageError};
pub use health::{
    compute_remaining_minutes, evaluate_drive_health, format_remaining_hhmm, query_disk_space,
    DriveHealthInput, DriveHealthLevel, DriveHealthSnapshot, WriteLatencyTracker,
    CRITICAL_MINUTES_LEFT, QUEUE_CRITICAL_RATIO, QUEUE_WARN_RATIO, WARN_MINUTES_LEFT,
};
pub use mhl::{MhlEntry, RollManifest};
pub use mirror::{
    propagate_metadata_retag, MirrorPolicy, MirrorSession, MirrorSessionConfig, MirrorTakeSummary,
    PropagationResult,
};
pub use project_db::{
    append_audit_event, mirror_project_state, AuditEvent, ProjectManifest, ProjectTakeDb,
    TakeRecord,
};
pub use sd_card::{
    prepare_safe_eject_for_dit, run_sd_insert_probe, validate_safe_exfat_format, SafeEjectReceipt,
    SafeFormatCommand, SdProbeResult, SdWriteMode, EXFAT_ALLOC_UNIT_BYTES, SD_PROBE_SIZE_BYTES,
};
pub use snapshots::{
    batch_retag_takes, recall_snapshot, NoteBank, RecallSafeMask, SessionSnapshot,
};
pub use template::{
    part_continuation_path, render_take_path, scene_step_letter, scene_step_number,
    TemplateContext, DEFAULT_PATH_TEMPLATE,
};
pub use volume_guid::{
    inspect_path_volume, resolve_bound_volume, verify_volume_binding, DetectedVolume, VolumeBinding,
};
pub use writer_thread::{
    AutoSplitMode, DriveFaultInjection, DriveTakeReport, DriveWriterConfig, DriveWriterHandle,
    WrittenPartInfo, DEFAULT_QUEUE_BYTES, MAX_QUEUE_BYTES, MIN_QUEUE_BYTES,
};

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-storage"
}

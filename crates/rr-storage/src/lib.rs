//! `rr-storage` — Triple-drive mirroring, RAM queues, SD Safe Eject, Volume GUID, `.mhl`,
//! `rclone`, portable runtime & Whisper model manager, SQLite WAL, Snapshots, and Conform.

pub mod catchup;
pub mod checksum;
pub mod cloud_rclone;
pub mod conform;
pub mod error;
pub mod health;
pub mod live_follow_pack;
pub mod mhl;
pub mod mirror;
pub mod portable;
pub mod project_db;
mod read_back;
pub mod sd_card;
pub mod snapshots;
pub mod template;
pub mod volume_guid;
pub mod whisper_catalog;
pub mod whisper_models;
pub mod writer_thread;
pub mod writer_types;

pub use catchup::{copy_checked, run_catchup_sync, CatchUpReport, Copied, REPLACED, SET_ASIDE};
pub use checksum::{
    hash_file_readback, hash_file_while, verify_file_readback_sha256, verify_mirror_pair,
    FileChecksums, StreamHasher,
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
pub use live_follow_pack::{
    install_live_follow_pack, live_follow_dir, live_follow_pack_status, remove_live_follow_pack,
    LiveFollowPackStatus, SHERPA_ONNX_VERSION,
};
pub use mhl::{utc_string, MhlEntry, RollManifest};
pub use mirror::{
    propagate_metadata_retag, MirrorPolicy, MirrorSession, MirrorSessionConfig, MirrorTakeSummary,
    PropagationResult,
};
pub use portable::{
    init_portable_bundle_dir, load_profile_json, resolve_current_exe_paths, resolve_runtime_paths,
    save_profile_json, AppDataPaths, RuntimeMode, PORTABLE_FLAG_FILENAME, PORTABLE_README_FILENAME,
    PROFILE_FILENAME,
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
pub use whisper_catalog::{
    find_whisper_model, WhisperModelSpec, WhisperModelStatus, WHISPER_MODEL_CATALOG,
};
pub use whisper_models::{
    download_whisper_model, install_model_from_reader, list_whisper_models, remove_whisper_model,
    verify_installed_model, MAX_WHISPER_MODEL_BYTES,
};
pub use writer_thread::{
    AutoSplitMode, DriveFaultInjection, DriveTakeReport, DriveWriterConfig, DriveWriterHandle,
    WrittenPartInfo, DEFAULT_QUEUE_BYTES, MAX_QUEUE_BYTES, MIN_QUEUE_BYTES,
};

pub fn crate_name() -> &'static str {
    "rr-storage"
}

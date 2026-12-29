//! `rr-storage`: checked copies to another drive, checksums and `.mhl` lists, the take list of a
//! project (SQLite), poly to mono, placing files by timecode, where the app keeps its own files, and the downloads for speech.

pub mod catchup;
pub mod checksum;
pub mod conform;
pub mod error;
pub mod health;
pub mod live_follow_pack;
pub mod mhl;
pub mod place;
pub mod portable;
pub mod project_db;
mod read_back;
pub mod template;
pub mod whisper_catalog;
pub mod whisper_models;

pub use catchup::{copy_checked, Copied, REPLACED};
pub use checksum::{hash_file_readback, hash_file_while, FileChecksums, StreamHasher};
pub use conform::split_poly_to_mono;
pub use error::{Result, StorageError};
pub use health::query_disk_space;
pub use live_follow_pack::{
    install_live_follow_pack, live_follow_dir, live_follow_pack_status, remove_live_follow_pack,
    LiveFollowPackStatus, SHERPA_ONNX_VERSION,
};
pub use mhl::{utc_string, MhlEntry, RollManifest};
pub use place::{from_to, place_by_timecode, Lane, Piece};
pub use portable::{
    resolve_current_exe_paths, resolve_runtime_paths, AppDataPaths, RuntimeMode,
    PORTABLE_FLAG_FILENAME,
};
pub use project_db::{ProjectManifest, ProjectTakeDb, TakeRecord};
pub use template::{scene_step_letter, scene_step_number, DEFAULT_PATH_TEMPLATE};
pub use whisper_catalog::{
    find_whisper_model, WhisperModelSpec, WhisperModelStatus, WHISPER_MODEL_CATALOG,
};
pub use whisper_models::{
    download_whisper_model, install_model_from_reader, list_whisper_models, remove_whisper_model,
    verify_installed_model, MAX_WHISPER_MODEL_BYTES,
};

//! Typed errors for `rr-storage`.

use std::fmt;
use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug)]
pub enum StorageError {
    Io(std::io::Error),
    Bwf(rr_bwf::BwfError),
    Db(rusqlite::Error),
    Json(serde_json::Error),
    Xml(String),
    InvalidConfig(String),
    /// A download did not succeed; says why.
    Download(String),
    QueueOverflow {
        drive: String,
        dropped_frames: u64,
    },
    DriveDisconnected {
        drive: String,
        sample_position: u64,
    },
    DiskFull {
        drive: String,
        sample_position: u64,
    },
    ChecksumMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    VolumeMismatch {
        expected_guid: String,
        actual_guid: String,
    },
    UnsafeFormatTarget {
        path: PathBuf,
        reason: String,
    },
    ConformError(String),
    /// Whoever asked for it no longer wants it.
    Stopped,
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "storage I/O error: {e}"),
            Self::Bwf(e) => write!(f, "BWF writer/reader error: {e}"),
            Self::Db(e) => write!(f, "SQLite take-log error: {e}"),
            Self::Json(e) => write!(f, "JSON serialization error: {e}"),
            Self::Xml(m) => write!(f, "MHL XML error: {m}"),
            Self::InvalidConfig(m) => write!(f, "invalid storage config: {m}"),
            Self::Download(m) => write!(f, "download failed: {m}"),
            Self::QueueOverflow {
                drive,
                dropped_frames,
            } => write!(
                f,
                "drive '{drive}' RAM write-behind queue overflowed ({dropped_frames} frames)"
            ),
            Self::DriveDisconnected {
                drive,
                sample_position,
            } => write!(
                f,
                "drive '{drive}' disconnected at sample {sample_position}"
            ),
            Self::DiskFull {
                drive,
                sample_position,
            } => write!(
                f,
                "drive '{drive}' out of space (ENOSPC) at sample {sample_position}"
            ),
            Self::ChecksumMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "checksum mismatch on {}: expected {expected}, got {actual}",
                path.display()
            ),
            Self::VolumeMismatch {
                expected_guid,
                actual_guid,
            } => write!(
                f,
                "bound volume mismatch: expected GUID {expected_guid}, found {actual_guid}"
            ),
            Self::UnsafeFormatTarget { path, reason } => {
                write!(f, "refused to format {}: {reason}", path.display())
            }
            Self::ConformError(m) => write!(f, "conform error: {m}"),
            Self::Stopped => write!(f, "stopped"),
        }
    }
}

impl std::error::Error for StorageError {}

impl StorageError {
    /// The take list itself is damaged. (Not: somebody else is using it, or the drive is gone.)
    pub fn is_damaged_list(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        let Self::Db(e) = self else { return false };
        matches!(e.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase))
    }
}

impl From<std::io::Error> for StorageError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<rr_bwf::BwfError> for StorageError {
    fn from(e: rr_bwf::BwfError) -> Self {
        Self::Bwf(e)
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

//! Typed errors for `rr-daemon`.

use std::fmt;

pub type Result<T> = std::result::Result<T, DaemonError>;

#[derive(Debug)]
pub enum DaemonError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Core(rr_core::CoreError),
    Bwf(rr_bwf::BwfError),
    Storage(rr_storage::StorageError),
    Protocol(String),
    InvalidState(String),
    RecordingActiveGuard(String),
}

impl fmt::Display for DaemonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "daemon I/O error: {e}"),
            Self::Json(e) => write!(f, "daemon JSON error: {e}"),
            Self::Core(e) => write!(f, "audio core error: {e}"),
            Self::Bwf(e) => write!(f, "BWF error: {e}"),
            Self::Storage(e) => write!(f, "storage error: {e}"),
            Self::Protocol(m) => write!(f, "IPC protocol error: {m}"),
            Self::InvalidState(m) => write!(f, "invalid daemon state: {m}"),
            Self::RecordingActiveGuard(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for DaemonError {}

impl From<std::io::Error> for DaemonError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for DaemonError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

impl From<rr_core::CoreError> for DaemonError {
    fn from(e: rr_core::CoreError) -> Self {
        Self::Core(e)
    }
}

impl From<rr_bwf::BwfError> for DaemonError {
    fn from(e: rr_bwf::BwfError) -> Self {
        Self::Bwf(e)
    }
}

impl From<rr_storage::StorageError> for DaemonError {
    fn from(e: rr_storage::StorageError) -> Self {
        Self::Storage(e)
    }
}

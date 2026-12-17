//! Typed errors for `rr-intelligence` non-RT subsystems (Whisper, Sides, Mix Guardian, Time-Machine).

use std::fmt;

/// All errors emitted by Milestone 7 non-RT intelligence subsystems.
#[derive(Debug)]
pub enum IntelligenceError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Bwf(rr_bwf::BwfError),
    Storage(rr_storage::StorageError),
    InvalidInput(String),
    Parser(String),
    BackendUnavailable(String),
    BufferEmpty(String),
}

impl fmt::Display for IntelligenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Json(e) => write!(f, "JSON error: {e}"),
            Self::Bwf(e) => write!(f, "BWF error: {e}"),
            Self::Storage(e) => write!(f, "storage error: {e}"),
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::Parser(msg) => write!(f, "parser error: {msg}"),
            Self::BackendUnavailable(msg) => write!(f, "backend unavailable: {msg}"),
            Self::BufferEmpty(msg) => write!(f, "buffer empty: {msg}"),
        }
    }
}

impl std::error::Error for IntelligenceError {}

impl From<std::io::Error> for IntelligenceError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for IntelligenceError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

impl From<rr_bwf::BwfError> for IntelligenceError {
    fn from(value: rr_bwf::BwfError) -> Self {
        Self::Bwf(value)
    }
}

impl From<rr_storage::StorageError> for IntelligenceError {
    fn from(value: rr_storage::StorageError) -> Self {
        Self::Storage(value)
    }
}

/// Convenience result alias for `rr-intelligence`.
pub type Result<T> = std::result::Result<T, IntelligenceError>;

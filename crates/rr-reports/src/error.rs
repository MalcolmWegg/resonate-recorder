//! Typed error definitions for `rr-reports`.

use std::fmt;
use std::io;

/// Unified error type returned by all `rr-reports` generators and packagers.
#[derive(Debug)]
pub enum ReportError {
    Io(io::Error),
    Bwf(rr_bwf::BwfError),
    Storage(rr_storage::StorageError),
    InvalidLogo(String),
    InvalidData(String),
    VerificationFailed(String),
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "report I/O error: {err}"),
            Self::Bwf(err) => write!(f, "BWF metadata error: {err}"),
            Self::Storage(err) => write!(f, "storage/manifest error: {err}"),
            Self::InvalidLogo(msg) => write!(f, "invalid report logo: {msg}"),
            Self::InvalidData(msg) => write!(f, "invalid report data: {msg}"),
            Self::VerificationFailed(msg) => write!(f, "DIT wrap verification failed: {msg}"),
        }
    }
}

impl std::error::Error for ReportError {}

impl From<io::Error> for ReportError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<rr_bwf::BwfError> for ReportError {
    fn from(err: rr_bwf::BwfError) -> Self {
        Self::Bwf(err)
    }
}

impl From<rr_storage::StorageError> for ReportError {
    fn from(err: rr_storage::StorageError) -> Self {
        Self::Storage(err)
    }
}

/// Crate-wide `Result` alias.
pub type Result<T> = std::result::Result<T, ReportError>;

//! Typed error definitions for `rr-reports`.

use std::fmt;

/// Unified error type returned by all `rr-reports` generators.
#[derive(Debug)]
pub enum ReportError {
    InvalidLogo(String),
    InvalidData(String),
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLogo(msg) => write!(f, "invalid report logo: {msg}"),
            Self::InvalidData(msg) => write!(f, "invalid report data: {msg}"),
        }
    }
}

impl std::error::Error for ReportError {}

/// Crate-wide `Result` alias.
pub type Result<T> = std::result::Result<T, ReportError>;

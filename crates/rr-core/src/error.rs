//! Typed error definitions for `rr-core`.

use std::fmt;

/// Result alias of `rr-core`.
pub type Result<T> = std::result::Result<T, CoreError>;

/// Errors of the DSP modules.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreError {
    /// Requested channel count or index is outside valid bounds (`1..=512`).
    InvalidChannelCount { channels: usize, max: usize },
    /// Track or input index is out of bounds.
    IndexOutOfBounds { index: usize, limit: usize },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidChannelCount { channels, max } => {
                write!(f, "invalid channel count {channels} (max {max})")
            }
            Self::IndexOutOfBounds { index, limit } => {
                write!(f, "index {index} out of bounds (limit {limit})")
            }
        }
    }
}

impl std::error::Error for CoreError {}

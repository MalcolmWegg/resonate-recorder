//! Typed error definitions for `rr-playback` (zero panics in production paths).

use std::fmt;

/// Unified result alias for `rr-playback`.
pub type Result<T> = std::result::Result<T, PlaybackError>;

/// Structured error variants returned by playback, show engine, and toolkit operations.
#[derive(Debug)]
pub enum PlaybackError {
    InvalidSampleRate(u32),
    InvalidChannelCount(usize),
    InvalidFftSize(usize),
}

impl fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate(sr) => write!(f, "invalid sample rate: {sr} Hz"),
            Self::InvalidChannelCount(ch) => write!(f, "invalid channel count: {ch}"),
            Self::InvalidFftSize(n) => {
                write!(
                    f,
                    "invalid FFT size {n} (must be power of two in 64..=8192)"
                )
            }
        }
    }
}

impl std::error::Error for PlaybackError {}

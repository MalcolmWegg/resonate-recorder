//! Typed error definitions for `rr-core`.

use std::fmt;

/// Result alias for `rr-core` operations.
pub type Result<T> = std::result::Result<T, CoreError>;

/// Errors returned by audio backends, patchbay, ring buffers, and DSP modules.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreError {
    /// Requested channel count or index is outside valid bounds (`1..=512`).
    InvalidChannelCount { channels: usize, max: usize },
    /// Track or input index is out of bounds.
    IndexOutOfBounds { index: usize, limit: usize },
    /// Sample rate is invalid or unsupported.
    UnsupportedSampleRate(u32),
    /// Buffer frame size is invalid (zero or mismatched).
    InvalidBufferFrames(usize),
    /// Interface sample rate differs from project sample rate (Q10).
    SampleRateMismatch { project_hz: u32, interface_hz: u32 },
    /// Audio backend is unavailable on this platform or missing hardware/driver.
    BackendUnavailable(String),
    /// Device could not be found or opened.
    DeviceNotFound(String),
    /// Stream failed to start, stop, or process.
    StreamError(String),
    /// Ring buffer configuration or capacity is invalid.
    InvalidRingConfig(String),
    /// ASIO shared-memory protocol framing or handshake error.
    AsioProtocolError(String),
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
            Self::UnsupportedSampleRate(sr) => write!(f, "unsupported sample rate {sr} Hz"),
            Self::InvalidBufferFrames(n) => write!(f, "invalid buffer frame count {n}"),
            Self::SampleRateMismatch {
                project_hz,
                interface_hz,
            } => write!(
                f,
                "sample rate mismatch: project={project_hz} Hz, interface={interface_hz} Hz"
            ),
            Self::BackendUnavailable(msg) => write!(f, "audio backend unavailable: {msg}"),
            Self::DeviceNotFound(name) => write!(f, "audio device not found: {name}"),
            Self::StreamError(msg) => write!(f, "audio stream error: {msg}"),
            Self::InvalidRingConfig(msg) => write!(f, "invalid ring buffer config: {msg}"),
            Self::AsioProtocolError(msg) => write!(f, "ASIO worker protocol error: {msg}"),
        }
    }
}

impl std::error::Error for CoreError {}

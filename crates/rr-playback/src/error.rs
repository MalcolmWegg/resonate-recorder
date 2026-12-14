//! Typed error definitions for `rr-playback` (zero panics in production paths).

use std::fmt;

/// Unified result alias for `rr-playback`.
pub type Result<T> = std::result::Result<T, PlaybackError>;

/// Structured error variants returned by playback, show engine, and toolkit operations.
#[derive(Debug)]
pub enum PlaybackError {
    InvalidSampleRate(u32),
    InvalidChannelCount(usize),
    InvalidVarispeed(f64),
    InvalidBpm(f64),
    InvalidConfig(&'static str),
    InvalidLoopRegion { start_frame: u64, end_frame: u64 },
    InvalidFftSize(usize),
    NoAudioLoaded,
    RecordInterlockActive,
    PadOutOfRange { pad: usize, max: usize },
    MarkerNotFound(String),
    PlaylistItemNotFound(String),
    ChannelOutOfRange { channel: usize, total: usize },
    Bwf(rr_bwf::BwfError),
    Timecode(rr_timecode::TimecodeError),
    Storage(rr_storage::StorageError),
    Io(std::io::Error),
}

impl fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate(sr) => write!(f, "invalid sample rate: {sr} Hz"),
            Self::InvalidChannelCount(ch) => write!(f, "invalid channel count: {ch}"),
            Self::InvalidVarispeed(r) => {
                write!(
                    f,
                    "invalid varispeed ratio {r:.4} (valid range: 0.25..=2.00)"
                )
            }
            Self::InvalidBpm(bpm) => write!(f, "invalid BPM value: {bpm:.2}"),
            Self::InvalidConfig(msg) => write!(f, "invalid playback configuration: {msg}"),
            Self::InvalidLoopRegion {
                start_frame,
                end_frame,
            } => write!(
                f,
                "invalid A-B loop region: start={start_frame} >= end={end_frame}"
            ),
            Self::InvalidFftSize(n) => {
                write!(
                    f,
                    "invalid FFT size {n} (must be power of two in 64..=8192)"
                )
            }
            Self::NoAudioLoaded => write!(f, "no audio clip loaded"),
            Self::RecordInterlockActive => {
                write!(
                    f,
                    "take review playback blocked: Record or Auto-Roll is active"
                )
            }
            Self::PadOutOfRange { pad, max } => {
                write!(f, "sample pad index {pad} out of range (max {max})")
            }
            Self::MarkerNotFound(id) => write!(f, "cue marker not found: {id}"),
            Self::PlaylistItemNotFound(id) => write!(f, "playlist item not found: {id}"),
            Self::ChannelOutOfRange { channel, total } => {
                write!(f, "channel {channel} out of range (total {total})")
            }
            Self::Bwf(e) => write!(f, "BWF error: {e}"),
            Self::Timecode(e) => write!(f, "timecode error: {e}"),
            Self::Storage(e) => write!(f, "storage error: {e}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for PlaybackError {}

impl From<rr_bwf::BwfError> for PlaybackError {
    fn from(e: rr_bwf::BwfError) -> Self {
        Self::Bwf(e)
    }
}

impl From<rr_timecode::TimecodeError> for PlaybackError {
    fn from(e: rr_timecode::TimecodeError) -> Self {
        Self::Timecode(e)
    }
}

impl From<rr_storage::StorageError> for PlaybackError {
    fn from(e: rr_storage::StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<std::io::Error> for PlaybackError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

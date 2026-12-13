//! Typed error definitions for `rr-timecode`.

use std::fmt;

/// Result alias for `rr-timecode` operations.
pub type Result<T> = std::result::Result<T, TimecodeError>;

/// Errors produced by timecode math, LTC/MTC codecs, clocks, and BLE adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimecodeError {
    /// Timecode component (hours, minutes, seconds, or frames) is out of range for the rate.
    InvalidTimecode {
        hours: u8,
        minutes: u8,
        seconds: u8,
        frames: u8,
        reason: &'static str,
    },
    /// Invalid drop-frame timecode (frames `00` or `01` on a non-10th minute at 29.97 DF).
    InvalidDropFrame {
        hours: u8,
        minutes: u8,
        seconds: u8,
        frames: u8,
    },
    /// Failed to parse a formatted timecode string (`HH:MM:SS:FF` or `HH:MM:SS;FF`).
    ParseError(String),
    /// Invalid audio sample rate (must be greater than zero).
    InvalidSampleRate(u32),
    /// Invalid or unrecognized framerate string/code.
    InvalidFrameRate(String),
    /// Invalid 80-bit SMPTE 12M LTC frame (sync mismatch or invalid BCD fields).
    InvalidLtcFrame(&'static str),
    /// Output audio buffer was too small for rendered LTC samples.
    BufferTooSmall { required: usize, available: usize },
    /// Invalid MIDI Timecode (MTC) message or out-of-order quarter-frame sequence.
    InvalidMtc(&'static str),
    /// Invalid user-bits encoding or date components.
    InvalidUserBits(&'static str),
    /// Bluetooth LE timecode transport error.
    BleError(String),
}

impl fmt::Display for TimecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTimecode {
                hours,
                minutes,
                seconds,
                frames,
                reason,
            } => write!(
                f,
                "invalid timecode {hours:02}:{minutes:02}:{seconds:02}:{frames:02}: {reason}"
            ),
            Self::InvalidDropFrame {
                hours,
                minutes,
                seconds,
                frames,
            } => write!(
                f,
                "invalid drop-frame timecode {hours:02}:{minutes:02}:{seconds:02};{frames:02} \
                 (frames 00 and 01 are dropped on non-10th minutes)"
            ),
            Self::ParseError(msg) => write!(f, "timecode parse error: {msg}"),
            Self::InvalidSampleRate(sr) => write!(f, "invalid sample rate: {sr} Hz"),
            Self::InvalidFrameRate(s) => write!(f, "invalid framerate: {s}"),
            Self::InvalidLtcFrame(msg) => write!(f, "invalid LTC frame: {msg}"),
            Self::BufferTooSmall {
                required,
                available,
            } => write!(
                f,
                "output buffer too small: need {required} samples, got {available}"
            ),
            Self::InvalidMtc(msg) => write!(f, "invalid MTC data: {msg}"),
            Self::InvalidUserBits(msg) => write!(f, "invalid user bits: {msg}"),
            Self::BleError(msg) => write!(f, "BLE timecode error: {msg}"),
        }
    }
}

impl std::error::Error for TimecodeError {}

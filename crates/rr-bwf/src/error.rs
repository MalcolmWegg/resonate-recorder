//! Typed error definitions for `rr-bwf`.

use std::fmt;
use std::io;

/// Result alias for all `rr-bwf` operations.
pub type Result<T> = std::result::Result<T, BwfError>;

/// Errors produced when reading, writing, re-tagging, or recovering BWF/RF64 files.
#[derive(Debug)]
pub enum BwfError {
    /// Underlying filesystem or I/O error.
    Io(io::Error),
    /// Invalid or unrecognized RIFF/RF64/WAVE container header.
    InvalidHeader(String),
    /// Audio format is unsupported or malformed.
    UnsupportedFormat(String),
    /// Metadata chunk (BEXT, iXML, or cue) failed validation.
    InvalidMetadata(String),
    /// Channel count is outside the supported range (`1..=512`).
    InvalidChannelCount(u16),
    /// Sample rate is zero or unsupported.
    InvalidSampleRate(u32),
    /// Buffer length is not aligned to complete frames or samples.
    InvalidFrameAlignment {
        /// Actual byte or sample count provided.
        actual: usize,
        /// Required multiple (channels or block_align).
        expected_multiple: usize,
    },
    /// Chunk payload exceeds the 32-bit RIFF size limit.
    ChunkTooLarge {
        /// FourCC or chunk description.
        chunk: String,
        /// Actual byte size.
        size: u64,
        /// Maximum permitted byte size.
        max: u64,
    },
    /// XML parsing or serialization failure inside iXML.
    Xml(String),
    /// File is truncated or structurally corrupt.
    CorruptFile(String),
    /// Arithmetic overflow when computing offsets or sizes.
    SizeOverflow(&'static str),
}

impl BwfError {
    /// There is already a file of that name ([`crate::WriterConfig::never_overwrite`]).
    pub fn is_name_taken(&self) -> bool {
        matches!(self, Self::Io(e) if e.kind() == io::ErrorKind::AlreadyExists)
    }
}

impl fmt::Display for BwfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::InvalidHeader(msg) => write!(f, "invalid WAV/RF64 header: {msg}"),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported WAV format: {msg}"),
            Self::InvalidMetadata(msg) => write!(f, "invalid BWF/iXML metadata: {msg}"),
            Self::InvalidChannelCount(ch) => {
                write!(f, "invalid channel count {ch}: expected 1..=512")
            }
            Self::InvalidSampleRate(sr) => write!(f, "invalid sample rate: {sr} Hz"),
            Self::InvalidFrameAlignment {
                actual,
                expected_multiple,
            } => write!(
                f,
                "unaligned audio buffer: length {actual} is not a multiple of {expected_multiple}"
            ),
            Self::ChunkTooLarge { chunk, size, max } => {
                write!(f, "chunk `{chunk}` size {size} exceeds maximum {max}")
            }
            Self::Xml(msg) => write!(f, "iXML error: {msg}"),
            Self::CorruptFile(msg) => write!(f, "corrupt WAV/RF64 file: {msg}"),
            Self::SizeOverflow(ctx) => write!(f, "size calculation overflow in {ctx}"),
        }
    }
}

impl std::error::Error for BwfError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for BwfError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<quick_xml::Error> for BwfError {
    fn from(err: quick_xml::Error) -> Self {
        Self::Xml(err.to_string())
    }
}

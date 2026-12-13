//! RIFF/WAVE chunk primitives and `WAVE_FORMAT_EXTENSIBLE` (`fmt `) encoding/decoding.

use serde::{Deserialize, Serialize};

use crate::error::{BwfError, Result};
use crate::samples::{SampleFormat, SUBFORMAT_IEEE_FLOAT, SUBFORMAT_PCM};

/// FourCC identifiers used in BWF/RF64 containers.
pub const RIFF_ID: [u8; 4] = *b"RIFF";
pub const RF64_ID: [u8; 4] = *b"RF64";
pub const WAVE_ID: [u8; 4] = *b"WAVE";
pub const DS64_ID: [u8; 4] = *b"ds64";
pub const JUNK_ID: [u8; 4] = *b"JUNK";
pub const FMT_ID: [u8; 4] = *b"fmt ";
pub const BEXT_ID: [u8; 4] = *b"bext";
pub const IXML_ID: [u8; 4] = *b"iXML";
pub const CUE_ID: [u8; 4] = *b"cue ";
pub const LIST_ID: [u8; 4] = *b"LIST";
pub const ADTL_ID: [u8; 4] = *b"adtl";
pub const LABL_ID: [u8; 4] = *b"labl";
pub const DATA_ID: [u8; 4] = *b"data";

/// `WAVE_FORMAT_PCM` legacy tag.
pub const WAVE_FORMAT_PCM: u16 = 0x0001;
/// `WAVE_FORMAT_IEEE_FLOAT` legacy tag.
pub const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
/// `WAVE_FORMAT_EXTENSIBLE` tag (always written by Resonate Recorder).
pub const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// Body length of a `WAVE_FORMAT_EXTENSIBLE` `fmt ` chunk.
pub const FMT_EXTENSIBLE_SIZE: usize = 40;
/// Maximum supported channel count (512-channel bitset ceiling).
pub const MAX_CHANNELS: u16 = 512;

/// Compute the default `dwChannelMask` for a given channel count per `docs/BWF_IXML_SPEC.md` §1.5.
pub const fn channel_mask_for_count(channels: u16) -> u32 {
    match channels {
        0 => 0,
        1 => 0x0000_0004,
        2 => 0x0000_0003,
        4 => 0x0000_0033,
        6 => 0x0000_003F,
        8 => 0x0000_063F,
        16 => 0x0000_FFFF,
        32..=u16::MAX => 0xFFFF_FFFF,
        n => (1u32 << n) - 1,
    }
}

/// Round a chunk payload length up to the next even byte boundary (RIFF word alignment).
#[inline]
pub const fn padded_len(len: u64) -> u64 {
    len + (len & 1)
}

/// Total on-disk span (8-byte header + word-aligned payload) for a chunk payload of length `len`.
#[inline]
pub const fn chunk_disk_span(len: u64) -> u64 {
    8 + padded_len(len)
}

/// Write an 8-byte RIFF chunk header + payload + optional 1-byte zero alignment pad.
pub fn write_chunk(out: &mut Vec<u8>, id: [u8; 4], payload: &[u8]) -> Result<()> {
    let size = u32::try_from(payload.len()).map_err(|_| BwfError::ChunkTooLarge {
        chunk: String::from_utf8_lossy(&id).into_owned(),
        size: payload.len() as u64,
        max: u32::MAX as u64,
    })?;
    out.extend_from_slice(&id);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    Ok(())
}

/// Write a zero-filled `JUNK` chunk of exact `body_size` (must be even for alignment).
pub fn write_junk_chunk(out: &mut Vec<u8>, body_size: u32) {
    out.extend_from_slice(&JUNK_ID);
    out.extend_from_slice(&body_size.to_le_bytes());
    let total_zeros = body_size as usize + (body_size as usize & 1);
    out.resize(out.len() + total_zeros, 0);
}

/// Audio stream parameters represented in the `fmt ` chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WavFormat {
    /// Interleaved channel count (`1..=512`).
    pub channels: u16,
    /// Sample rate in Hz (e.g., 48000, 96000, 192000).
    pub sample_rate: u32,
    /// Sample encoding (16-bit PCM, 24-bit PCM, or 32-bit float).
    pub sample_format: SampleFormat,
    /// `WAVE_FORMAT_EXTENSIBLE` speaker channel mask.
    pub channel_mask: u32,
}

impl WavFormat {
    /// Create a validated `WavFormat` with the spec-default channel mask.
    pub fn new(channels: u16, sample_rate: u32, sample_format: SampleFormat) -> Result<Self> {
        let fmt = Self {
            channels,
            sample_rate,
            sample_format,
            channel_mask: channel_mask_for_count(channels),
        };
        fmt.validate()?;
        Ok(fmt)
    }

    /// Validate channel count, sample rate, and derived arithmetic.
    pub fn validate(&self) -> Result<()> {
        if self.channels == 0 || self.channels > MAX_CHANNELS {
            return Err(BwfError::InvalidChannelCount(self.channels));
        }
        if self.sample_rate == 0 {
            return Err(BwfError::InvalidSampleRate(self.sample_rate));
        }
        let _ = self.block_align_checked()?;
        let _ = self.avg_bytes_per_sec_checked()?;
        Ok(())
    }

    /// Bytes per multi-channel interleaved sample frame (`nBlockAlign`).
    pub fn block_align(&self) -> u16 {
        self.channels
            .saturating_mul(self.sample_format.bytes_per_sample() as u16)
    }

    /// Checked `nBlockAlign`.
    pub fn block_align_checked(&self) -> Result<u16> {
        self.channels
            .checked_mul(self.sample_format.bytes_per_sample() as u16)
            .ok_or(BwfError::SizeOverflow("block_align"))
    }

    /// Average bytes per second (`nAvgBytesPerSec`).
    pub fn avg_bytes_per_sec(&self) -> u32 {
        self.sample_rate.saturating_mul(self.block_align() as u32)
    }

    /// Checked `nAvgBytesPerSec`.
    pub fn avg_bytes_per_sec_checked(&self) -> Result<u32> {
        let align = self.block_align_checked()? as u32;
        self.sample_rate
            .checked_mul(align)
            .ok_or(BwfError::SizeOverflow("avg_bytes_per_sec"))
    }

    /// Serialize as a 40-byte `WAVE_FORMAT_EXTENSIBLE` `fmt ` body.
    pub fn to_fmt_bytes(&self) -> Result<[u8; FMT_EXTENSIBLE_SIZE]> {
        self.validate()?;
        let align = self.block_align_checked()?;
        let avg_bps = self.avg_bytes_per_sec_checked()?;
        let bits = self.sample_format.bits_per_sample();

        let mut buf = [0u8; FMT_EXTENSIBLE_SIZE];
        buf[0..2].copy_from_slice(&WAVE_FORMAT_EXTENSIBLE.to_le_bytes());
        buf[2..4].copy_from_slice(&self.channels.to_le_bytes());
        buf[4..8].copy_from_slice(&self.sample_rate.to_le_bytes());
        buf[8..12].copy_from_slice(&avg_bps.to_le_bytes());
        buf[12..14].copy_from_slice(&align.to_le_bytes());
        buf[14..16].copy_from_slice(&bits.to_le_bytes());
        buf[16..18].copy_from_slice(&22u16.to_le_bytes());
        buf[18..20].copy_from_slice(&bits.to_le_bytes());
        buf[20..24].copy_from_slice(&self.channel_mask.to_le_bytes());
        buf[24..40].copy_from_slice(&self.sample_format.subformat_guid());
        Ok(buf)
    }

    /// Parse a `fmt ` chunk body (supports `WAVE_FORMAT_EXTENSIBLE`, `PCM`, and `IEEE_FLOAT`).
    pub fn from_fmt_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 16 {
            return Err(BwfError::InvalidHeader(format!(
                "fmt chunk too short ({} bytes)",
                bytes.len()
            )));
        }
        let format_tag = u16::from_le_bytes([bytes[0], bytes[1]]);
        let channels = u16::from_le_bytes([bytes[2], bytes[3]]);
        let sample_rate = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let bits = u16::from_le_bytes([bytes[14], bytes[15]]);

        let (sample_format, channel_mask) = match format_tag {
            WAVE_FORMAT_PCM => (
                SampleFormat::from_bits(bits, false)?,
                channel_mask_for_count(channels),
            ),
            WAVE_FORMAT_IEEE_FLOAT => (
                SampleFormat::from_bits(bits, true)?,
                channel_mask_for_count(channels),
            ),
            WAVE_FORMAT_EXTENSIBLE => {
                if bytes.len() < FMT_EXTENSIBLE_SIZE {
                    return Err(BwfError::InvalidHeader(format!(
                        "WAVE_FORMAT_EXTENSIBLE fmt chunk too short ({} bytes)",
                        bytes.len()
                    )));
                }
                let mask = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
                let mut guid = [0u8; 16];
                guid.copy_from_slice(&bytes[24..40]);
                let is_float = if guid == SUBFORMAT_PCM {
                    false
                } else if guid == SUBFORMAT_IEEE_FLOAT {
                    true
                } else {
                    return Err(BwfError::UnsupportedFormat(
                        "unknown WAVE_FORMAT_EXTENSIBLE SubFormat GUID".into(),
                    ));
                };
                (SampleFormat::from_bits(bits, is_float)?, mask)
            }
            other => {
                return Err(BwfError::UnsupportedFormat(format!(
                    "unsupported wFormatTag 0x{other:04X}"
                )));
            }
        };

        let fmt = Self {
            channels,
            sample_rate,
            sample_format,
            channel_mask,
        };
        fmt.validate()?;
        Ok(fmt)
    }
}

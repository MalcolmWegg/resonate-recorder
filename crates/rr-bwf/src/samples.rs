//! Audio sample format types and zero-allocation PCM16 / PCM24 / Float32 codecs.

use serde::{Deserialize, Serialize};

use crate::error::{BwfError, Result};

/// Windows `KSDATAFORMAT_SUBTYPE_PCM` GUID (`00000001-0000-0010-8000-00AA00389B71`).
pub const SUBFORMAT_PCM: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// Windows `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` GUID (`00000003-0000-0010-8000-00AA00389B71`).
pub const SUBFORMAT_IEEE_FLOAT: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// Supported BWF WAV sample encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SampleFormat {
    /// 16-bit signed integer little-endian PCM.
    Pcm16,
    /// 24-bit signed integer little-endian packed PCM (3 bytes/sample). Default film format.
    #[default]
    Pcm24,
    /// 32-bit IEEE 754 floating-point little-endian PCM.
    Float32,
}

impl SampleFormat {
    /// Container bit depth written to `fmt.wBitsPerSample`.
    pub const fn bits_per_sample(self) -> u16 {
        match self {
            Self::Pcm16 => 16,
            Self::Pcm24 => 24,
            Self::Float32 => 32,
        }
    }

    /// Bytes occupied by a single channel sample.
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::Pcm16 => 2,
            Self::Pcm24 => 3,
            Self::Float32 => 4,
        }
    }

    /// `WAVE_FORMAT_EXTENSIBLE` SubFormat GUID.
    pub const fn subformat_guid(self) -> [u8; 16] {
        match self {
            Self::Pcm16 | Self::Pcm24 => SUBFORMAT_PCM,
            Self::Float32 => SUBFORMAT_IEEE_FLOAT,
        }
    }

    /// EBU Tech 3285 `CodingHistory` algorithm token (`PCM` or `FLOAT`).
    pub const fn coding_history_alg(self) -> &'static str {
        match self {
            Self::Pcm16 | Self::Pcm24 => "PCM",
            Self::Float32 => "FLOAT",
        }
    }

    /// Reconstruct from `bits_per_sample` and whether the encoding is IEEE float.
    pub fn from_bits(bits: u16, is_float: bool) -> Result<Self> {
        match (bits, is_float) {
            (16, false) => Ok(Self::Pcm16),
            (24, false) => Ok(Self::Pcm24),
            (32, true) => Ok(Self::Float32),
            _ => Err(BwfError::UnsupportedFormat(format!(
                "unsupported bit depth {bits} (float={is_float})"
            ))),
        }
    }
}

/// Quantize a single normalized `f32` (`-1.0..=1.0`) to 16-bit signed PCM.
#[inline]
pub fn f32_to_i16(sample: f32) -> i16 {
    if sample.is_nan() {
        return 0;
    }
    let clamped = sample.clamp(-1.0, 1.0) as f64;
    if clamped < 0.0 {
        (clamped * 32_768.0).round().clamp(-32_768.0, 0.0) as i16
    } else {
        (clamped * 32_767.0).round().clamp(0.0, 32_767.0) as i16
    }
}

/// Quantize a single normalized `f32` (`-1.0..=1.0`) to 24-bit signed integer (`-8_388_608..=8_388_607`).
#[inline]
pub fn f32_to_i24(sample: f32) -> i32 {
    if sample.is_nan() {
        return 0;
    }
    let clamped = sample.clamp(-1.0, 1.0) as f64;
    if clamped < 0.0 {
        (clamped * 8_388_608.0).round().clamp(-8_388_608.0, 0.0) as i32
    } else {
        (clamped * 8_388_607.0).round().clamp(0.0, 8_388_607.0) as i32
    }
}

/// Encode interleaved `f32` samples into `out` (appends into caller-owned buffer).
pub fn encode_f32_into(samples: &[f32], format: SampleFormat, out: &mut Vec<u8>) {
    out.reserve(samples.len().saturating_mul(format.bytes_per_sample()));
    match format {
        SampleFormat::Pcm16 => {
            for &s in samples {
                out.extend_from_slice(&f32_to_i16(s).to_le_bytes());
            }
        }
        SampleFormat::Pcm24 => {
            for &s in samples {
                let bytes = f32_to_i24(s).to_le_bytes();
                out.extend_from_slice(&bytes[..3]);
            }
        }
        SampleFormat::Float32 => {
            for &s in samples {
                out.extend_from_slice(&s.to_le_bytes());
            }
        }
    }
}

/// Decode interleaved raw sample bytes into `out` as normalized `f32` values.
pub fn decode_to_f32_into(bytes: &[u8], format: SampleFormat, out: &mut Vec<f32>) -> Result<()> {
    let bps = format.bytes_per_sample();
    if !bytes.len().is_multiple_of(bps) {
        return Err(BwfError::InvalidFrameAlignment {
            actual: bytes.len(),
            expected_multiple: bps,
        });
    }
    out.reserve(bytes.len() / bps);
    match format {
        SampleFormat::Pcm16 => {
            for &chunk in bytes.as_chunks::<2>().0 {
                out.push(i16::from_le_bytes(chunk) as f32 / 32_768.0);
            }
        }
        SampleFormat::Pcm24 => {
            for &[b0, b1, b2] in bytes.as_chunks::<3>().0 {
                let raw = (b0 as i32) | ((b1 as i32) << 8) | ((b2 as i32) << 16);
                let signed = (raw << 8) >> 8;
                out.push(signed as f32 / 8_388_608.0);
            }
        }
        SampleFormat::Float32 => {
            for &chunk in bytes.as_chunks::<4>().0 {
                out.push(f32::from_le_bytes(chunk));
            }
        }
    }
    Ok(())
}

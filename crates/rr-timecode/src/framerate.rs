//! SMPTE timecode framerates and exact `u128` rational pull-down sample math.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};

/// Supported film & broadcast SMPTE timecode framerates.
///
/// Defaults to `23.976 fps` (`24000/1001`) per `docs/DECISIONS_Q1_Q30.md` Q6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FrameRate {
    /// 23.976 fps (`24000/1001`, non-drop). Film/TV digital production default.
    #[default]
    Fps23_976,
    /// 24.000 fps (`24/1`, non-drop). True cinema.
    Fps24,
    /// 25.000 fps (`25/1`, non-drop). EBU / PAL broadcast.
    Fps25,
    /// 29.97 fps Drop-Frame (`30000/1001`, DF). NTSC broadcast clock-accurate.
    Fps29_97Df,
    /// 29.97 fps Non-Drop-Frame (`30000/1001`, NDF).
    Fps29_97Ndf,
    /// 30.000 fps (`30/1`, non-drop).
    Fps30,
}

impl FrameRate {
    /// All 6 supported framerates in canonical order.
    pub const ALL: [Self; 6] = [
        Self::Fps23_976,
        Self::Fps24,
        Self::Fps25,
        Self::Fps29_97Df,
        Self::Fps29_97Ndf,
        Self::Fps30,
    ];

    /// Exact rational frames-per-second `(numerator, denominator)`.
    pub const fn rational_fps(self) -> (u64, u64) {
        match self {
            Self::Fps23_976 => (24_000, 1_001),
            Self::Fps24 => (24, 1),
            Self::Fps25 => (25, 1),
            Self::Fps29_97Df | Self::Fps29_97Ndf => (30_000, 1_001),
            Self::Fps30 => (30, 1),
        }
    }

    /// Integer nominal frame counter ceiling per second (`24`, `25`, or `30`).
    pub const fn nominal_fps(self) -> u8 {
        match self {
            Self::Fps23_976 | Self::Fps24 => 24,
            Self::Fps25 => 25,
            Self::Fps29_97Df | Self::Fps29_97Ndf | Self::Fps30 => 30,
        }
    }

    /// True only for `29.97 DF`.
    pub const fn is_drop_frame(self) -> bool {
        matches!(self, Self::Fps29_97Df)
    }

    /// True for `1000/1001` NTSC pull-down rates (`23.976`, `29.97 DF`, `29.97 NDF`).
    pub const fn is_pulldown(self) -> bool {
        matches!(self, Self::Fps23_976 | Self::Fps29_97Df | Self::Fps29_97Ndf)
    }

    /// Exact floating-point frames per second (for display and PLL initialization).
    pub fn exact_fps_f64(self) -> f64 {
        let (num, den) = self.rational_fps();
        num as f64 / den as f64
    }

    /// Total distinct timecode frames in one 24-hour cycle.
    pub const fn frames_per_day(self) -> u64 {
        match self {
            Self::Fps23_976 | Self::Fps24 => 24 * 3600 * 24,
            Self::Fps25 => 24 * 3600 * 25,
            Self::Fps29_97Df => 24 * 3600 * 30 - 2 * (1440 - 144),
            Self::Fps29_97Ndf | Self::Fps30 => 24 * 3600 * 30,
        }
    }

    /// Exact rational audio samples per single timecode frame: `(numerator, denominator)`.
    pub fn samples_per_frame_rational(self, sample_rate: u32) -> Result<(u128, u128)> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        let (fps_num, fps_den) = self.rational_fps();
        Ok((
            u128::from(sample_rate) * u128::from(fps_den),
            u128::from(fps_num),
        ))
    }

    /// Exact frame duration in samples as `f64` (e.g. `2002.0` for 23.976 @ 48 kHz).
    pub fn samples_per_frame_f64(self, sample_rate: u32) -> Result<f64> {
        let (num, den) = self.samples_per_frame_rational(sample_rate)?;
        Ok(num as f64 / den as f64)
    }

    /// Nominal SMPTE 12M LTC bit cell period in audio samples (`frame_samples / 80`).
    pub fn ltc_bit_period_samples(self, sample_rate: u32) -> Result<f64> {
        Ok(self.samples_per_frame_f64(sample_rate)? / 80.0)
    }

    /// Exact `u128` sample count for `frame_count` elapsed frames (nearest-sample rounded).
    ///
    /// Guarantees zero cumulative floating-point drift over 12+ hour rolls.
    pub fn samples_for_frame_count(self, frame_count: u64, sample_rate: u32) -> Result<u64> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        let (fps_num, fps_den) = self.rational_fps();
        let numer = u128::from(frame_count) * u128::from(sample_rate) * u128::from(fps_den);
        let denom = u128::from(fps_num);
        let rounded = (numer + denom / 2) / denom;
        u64::try_from(rounded).map_err(|_| TimecodeError::InvalidSampleRate(sample_rate))
    }

    /// Exact `u128` nearest frame count corresponding to `samples` elapsed at `sample_rate`.
    pub fn frame_count_for_samples(self, samples: u64, sample_rate: u32) -> Result<u64> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        let (fps_num, fps_den) = self.rational_fps();
        let numer = u128::from(samples) * u128::from(fps_num);
        let denom = u128::from(sample_rate) * u128::from(fps_den);
        let rounded = (numer + denom / 2) / denom;
        u64::try_from(rounded).map_err(|_| TimecodeError::InvalidSampleRate(sample_rate))
    }

    /// Exact fractional frames elapsed for `samples` using `u128` quotient + remainder
    /// (preserves full precision even over 24-hour rolls).
    pub fn exact_frames_for_samples_f64(self, samples: u64, sample_rate: u32) -> Result<f64> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        let (fps_num, fps_den) = self.rational_fps();
        let numer = u128::from(samples) * u128::from(fps_num);
        let denom = u128::from(sample_rate) * u128::from(fps_den);
        let whole = numer / denom;
        let rem = numer % denom;
        Ok(whole as f64 + (rem as f64 / denom as f64))
    }

    /// iXML 2.10 `<TIMECODE_RATE>` string (e.g., `"24000/1001"`).
    pub const fn ixml_rate_str(self) -> &'static str {
        match self {
            Self::Fps23_976 => "24000/1001",
            Self::Fps24 => "24/1",
            Self::Fps25 => "25/1",
            Self::Fps29_97Df | Self::Fps29_97Ndf => "30000/1001",
            Self::Fps30 => "30/1",
        }
    }

    /// iXML 2.10 `<TIMECODE_FLAG>` string (`"DF"` or `"NDF"`).
    pub const fn ixml_flag_str(self) -> &'static str {
        if self.is_drop_frame() {
            "DF"
        } else {
            "NDF"
        }
    }

    /// Short human-readable cart badge label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fps23_976 => "23.976",
            Self::Fps24 => "24",
            Self::Fps25 => "25",
            Self::Fps29_97Df => "29.97 DF",
            Self::Fps29_97Ndf => "29.97 NDF",
            Self::Fps30 => "30",
        }
    }

    /// Parse from iXML rational string + drop-frame flag or common human labels.
    pub fn parse(s: &str, drop_frame: bool) -> Result<Self> {
        let norm = s.trim().to_ascii_uppercase();
        match norm.as_str() {
            "23.976" | "23.98" | "24000/1001" => Ok(Self::Fps23_976),
            "24" | "24.0" | "24/1" => Ok(Self::Fps24),
            "25" | "25.0" | "25/1" => Ok(Self::Fps25),
            "29.97 DF" | "29.97DF" => Ok(Self::Fps29_97Df),
            "29.97 NDF" | "29.97NDF" => Ok(Self::Fps29_97Ndf),
            "29.97" | "30000/1001" => Ok(if drop_frame {
                Self::Fps29_97Df
            } else {
                Self::Fps29_97Ndf
            }),
            "30" | "30.0" | "30/1" => Ok(Self::Fps30),
            _ => Err(TimecodeError::InvalidFrameRate(s.to_owned())),
        }
    }

    /// Infer the closest `FrameRate` from a measured LTC bit period and DF flag.
    ///
    /// Returns `None` if the measured rate falls outside ±8% of all valid SMPTE rates.
    pub fn detect_from_bit_period(
        bit_period_samples: f64,
        sample_rate: u32,
        drop_frame: bool,
    ) -> Option<Self> {
        if sample_rate == 0 || !bit_period_samples.is_finite() || bit_period_samples <= 0.0 {
            return None;
        }
        let measured_fps = sample_rate as f64 / (80.0 * bit_period_samples);
        let candidates: &[Self] = if drop_frame {
            &[Self::Fps29_97Df]
        } else {
            &[
                Self::Fps23_976,
                Self::Fps24,
                Self::Fps25,
                Self::Fps29_97Ndf,
                Self::Fps30,
            ]
        };

        let mut best: Option<(Self, f64)> = None;
        for &cand in candidates {
            let rel_err = (measured_fps - cand.exact_fps_f64()).abs() / cand.exact_fps_f64();
            if rel_err <= 0.08 {
                let is_better = match best {
                    None => true,
                    Some((_, best_err)) => rel_err < best_err,
                };
                if is_better {
                    best = Some((cand, rel_err));
                }
            }
        }
        best.map(|(rate, _)| rate)
    }
}

impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

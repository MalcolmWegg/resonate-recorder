//! Core SMPTE timecode and frame-event types with exact DF & midnight rollover math.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
pub use crate::user_bits::UserBits;

/// SMPTE wall-clock / frame-indexed timecode (`HH:MM:SS:FF` or `HH:MM:SS;FF`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Timecode {
    pub hours: u8,
    pub minutes: u8,
    pub seconds: u8,
    pub frames: u8,
}

impl Timecode {
    /// Zero timecode (`00:00:00:00`).
    pub const ZERO: Self = Self {
        hours: 0,
        minutes: 0,
        seconds: 0,
        frames: 0,
    };

    /// Construct a `Timecode` from raw components. Call [`Self::validate`] or
    /// [`Self::validated`] to check framerate and drop-frame rules.
    pub const fn new(hours: u8, minutes: u8, seconds: u8, frames: u8) -> Self {
        Self {
            hours,
            minutes,
            seconds,
            frames,
        }
    }

    /// Construct and validate a `Timecode` for `rate`.
    pub fn validated(
        hours: u8,
        minutes: u8,
        seconds: u8,
        frames: u8,
        rate: FrameRate,
    ) -> Result<Self> {
        let tc = Self::new(hours, minutes, seconds, frames);
        tc.validate(rate)?;
        Ok(tc)
    }

    /// Validate range and drop-frame rules against `rate`.
    pub fn validate(self, rate: FrameRate) -> Result<()> {
        let err = |reason| TimecodeError::InvalidTimecode {
            hours: self.hours,
            minutes: self.minutes,
            seconds: self.seconds,
            frames: self.frames,
            reason,
        };
        if self.hours >= 24 {
            return Err(err("hours must be 0..=23"));
        }
        if self.minutes >= 60 {
            return Err(err("minutes must be 0..=59"));
        }
        if self.seconds >= 60 {
            return Err(err("seconds must be 0..=59"));
        }
        if self.frames >= rate.nominal_fps() {
            return Err(err("frames out of range for framerate"));
        }
        if rate.is_drop_frame()
            && self.seconds == 0
            && self.frames < 2
            && !self.minutes.is_multiple_of(10)
        {
            return Err(TimecodeError::InvalidDropFrame {
                hours: self.hours,
                minutes: self.minutes,
                seconds: self.seconds,
                frames: self.frames,
            });
        }
        Ok(())
    }

    /// Return `true` if valid under `rate`.
    pub fn is_valid_for(self, rate: FrameRate) -> bool {
        self.validate(rate).is_ok()
    }

    /// Convert to zero-based frame count since midnight (`00:00:00:00`).
    ///
    /// Implements exact SMPTE 12M drop-frame arithmetic for `29.97 DF`.
    pub fn to_frame_count(self, rate: FrameRate) -> Result<u64> {
        self.validate(rate)?;
        let nominal = u64::from(rate.nominal_fps());
        let total_minutes = u64::from(self.hours) * 60 + u64::from(self.minutes);
        let raw = (total_minutes * 60 + u64::from(self.seconds)) * nominal + u64::from(self.frames);
        if rate.is_drop_frame() {
            let dropped = 2 * (total_minutes - total_minutes / 10);
            Ok(raw - dropped)
        } else {
            Ok(raw)
        }
    }

    /// Convert a zero-based frame count since midnight into a `Timecode` (wraps at 24h).
    pub fn from_frame_count(frame_count: u64, rate: FrameRate) -> Self {
        let fc = frame_count % rate.frames_per_day();
        if rate.is_drop_frame() {
            const FRAMES_PER_10_MIN: u64 = 17_982;
            const FRAMES_PER_NON_10TH_MIN: u64 = 1_798;
            let d = fc / FRAMES_PER_10_MIN;
            let m = fc % FRAMES_PER_10_MIN;
            let extra = if m < 2 {
                18 * d
            } else {
                18 * d + 2 * ((m - 2) / FRAMES_PER_NON_10TH_MIN)
            };
            let adj = fc + extra;
            Self {
                frames: (adj % 30) as u8,
                seconds: ((adj / 30) % 60) as u8,
                minutes: ((adj / 1_800) % 60) as u8,
                hours: ((adj / 108_000) % 24) as u8,
            }
        } else {
            let fps = u64::from(rate.nominal_fps());
            let frames = (fc % fps) as u8;
            let total_secs = fc / fps;
            Self {
                hours: ((total_secs / 3_600) % 24) as u8,
                minutes: ((total_secs / 60) % 60) as u8,
                seconds: (total_secs % 60) as u8,
                frames,
            }
        }
    }

    /// Advance or rewind by `delta` frames, wrapping cleanly across midnight.
    pub fn wrapping_add_frames(self, delta: i64, rate: FrameRate) -> Result<Self> {
        let base = self.to_frame_count(rate)? as i128;
        let per_day = i128::from(rate.frames_per_day());
        let next = (base + i128::from(delta)).rem_euclid(per_day) as u64;
        Ok(Self::from_frame_count(next, rate))
    }

    /// Return the next frame (`+1`), wrapping `23:59:59:FF -> 00:00:00:00`.
    pub fn next_frame(self, rate: FrameRate) -> Result<Self> {
        self.wrapping_add_frames(1, rate)
    }

    /// Subtract `seconds` of elapsed media time (used for Q9 `TC_start - pre_roll` stamping).
    pub fn subtract_seconds(self, seconds: u32, rate: FrameRate) -> Result<Self> {
        let frames = i64::from(seconds) * i64::from(rate.nominal_fps());
        self.wrapping_add_frames(-frames, rate)
    }

    /// Shortest signed frame difference `to - from` across a 24-hour cycle.
    ///
    /// Treats midnight rollover (`23:59:59:FF -> 00:00:00:00`) as `+1`, never `-frames_per_day + 1`.
    pub fn signed_frame_delta(from: Self, to: Self, rate: FrameRate) -> Result<i64> {
        let a = from.to_frame_count(rate)? as i64;
        let b = to.to_frame_count(rate)? as i64;
        let per_day = rate.frames_per_day() as i64;
        let raw = (b - a).rem_euclid(per_day);
        if raw > per_day / 2 {
            Ok(raw - per_day)
        } else {
            Ok(raw)
        }
    }

    /// Compute exact BEXT `TimeReference` sample count since midnight using `u128` arithmetic.
    pub fn to_time_reference(self, rate: FrameRate, sample_rate: u32) -> Result<u64> {
        let fc = self.to_frame_count(rate)?;
        rate.samples_for_frame_count(fc, sample_rate)
    }

    /// Convert a BEXT `TimeReference` sample count back to a `Timecode`.
    pub fn from_time_reference(samples: u64, rate: FrameRate, sample_rate: u32) -> Result<Self> {
        let fc = rate.frame_count_for_samples(samples, sample_rate)?;
        Ok(Self::from_frame_count(fc, rate))
    }

    /// Format as `HH:MM:SS:FF` (NDF) or `HH:MM:SS;FF` (DF).
    pub fn format(self, rate: FrameRate) -> String {
        let sep = if rate.is_drop_frame() { ';' } else { ':' };
        format!(
            "{:02}:{:02}:{:02}{}{:02}",
            self.hours, self.minutes, self.seconds, sep, self.frames
        )
    }

    /// Parse `HH:MM:SS:FF` or `HH:MM:SS;FF` (zero-alloc on the happy path) and validate.
    pub fn parse(s: &str, rate: FrameRate) -> Result<Self> {
        let trimmed = s.trim();
        let mut it = trimmed.split([':', ';']);
        let next_u8 = |it: &mut std::str::Split<'_, [char; 2]>| -> Result<u8> {
            let part = it.next().ok_or_else(|| {
                TimecodeError::ParseError(format!("expected 4 timecode fields, got '{trimmed}'"))
            })?;
            part.parse::<u8>()
                .map_err(|_| TimecodeError::ParseError(format!("invalid field '{part}'")))
        };
        let hours = next_u8(&mut it)?;
        let minutes = next_u8(&mut it)?;
        let seconds = next_u8(&mut it)?;
        let frames = next_u8(&mut it)?;
        if it.next().is_some() {
            return Err(TimecodeError::ParseError(format!(
                "expected 4 timecode fields, got '{trimmed}'"
            )));
        }
        Self::validated(hours, minutes, seconds, frames, rate)
    }
}

impl fmt::Display for Timecode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:02}:{:02}:{:02}:{:02}",
            self.hours, self.minutes, self.seconds, self.frames
        )
    }
}

/// Origin of a received or synthesized timecode frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimecodeSource {
    /// Decoded from SMPTE 12M LTC audio channel.
    Ltc,
    /// Decoded from MIDI Timecode (quarter-frame or full-frame SysEx).
    Mtc,
    /// Generated by internal Time-of-Day free-run clock.
    Tod,
    /// Received over Bluetooth LE (Tentacle Sync / Ambient LockitBT).
    Ble,
    /// Seamless internal free-run fallback after mid-take LTC loss (Q7).
    FreeRunFallback,
}

/// Normalized timecode event produced by any source (LTC, MTC, ToD, BLE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimecodeFrame {
    pub tc: Timecode,
    pub rate: FrameRate,
    pub user_bits: UserBits,
    pub source: TimecodeSource,
    /// Optional hardware audio sample index where this frame started.
    pub sample_position: Option<u64>,
    pub color_frame: bool,
    pub clock_sync: bool,
}

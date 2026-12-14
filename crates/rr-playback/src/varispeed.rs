//! High-quality zero-allocation varispeed resampling (`25%`–`200%`) with fractional source cursor
//! tracking for synchronized LTC output (`docs/PLAYBACK_AND_TOOLKIT.md` §3).

use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};

/// Minimum supported varispeed multiplier (`25%`).
pub const MIN_VARISPEED: f64 = 0.25;
/// Maximum supported varispeed multiplier (`200%`).
pub const MAX_VARISPEED: f64 = 2.00;
/// Half-speed preset (`50%`, e.g., 48 fps overcranked shoot at 24 fps base).
pub const VARISPEED_HALF: f64 = 0.50;
/// Normal 1:1 playback speed (`100%`).
pub const VARISPEED_NORMAL: f64 = 1.00;
/// Double-speed preset (`200%`, e.g., high-speed / slow-motion playback).
pub const VARISPEED_DOUBLE: f64 = 2.00;

/// Validate a varispeed ratio is finite and within `0.25..=2.00`.
pub fn validate_varispeed(ratio: f64) -> Result<f64> {
    if !ratio.is_finite() || !(MIN_VARISPEED..=MAX_VARISPEED).contains(&ratio) {
        return Err(PlaybackError::InvalidVarispeed(ratio));
    }
    Ok(ratio)
}

/// Zero-allocation Catmull-Rom 4-point cubic Hermite interpolation for one channel of an
/// interleaved `f32` audio buffer at fractional frame `frac_frame`.
#[inline]
pub fn sample_interleaved_cubic(
    interleaved: &[f32],
    channels: usize,
    total_frames: usize,
    channel: usize,
    frac_frame: f64,
) -> f32 {
    if channels == 0 || total_frames == 0 || channel >= channels {
        return 0.0;
    }
    let clamped = frac_frame.clamp(0.0, (total_frames.saturating_sub(1)) as f64);
    let idx = clamped.floor() as usize;
    let t = (clamped - idx as f64) as f32;

    let max_idx = total_frames.saturating_sub(1);
    let i0 = idx.saturating_sub(1);
    let i1 = idx.min(max_idx);
    let i2 = (idx + 1).min(max_idx);
    let i3 = (idx + 2).min(max_idx);

    let y0 = interleaved
        .get(i0 * channels + channel)
        .copied()
        .unwrap_or(0.0);
    let y1 = interleaved
        .get(i1 * channels + channel)
        .copied()
        .unwrap_or(0.0);
    let y2 = interleaved
        .get(i2 * channels + channel)
        .copied()
        .unwrap_or(0.0);
    let y3 = interleaved
        .get(i3 * channels + channel)
        .copied()
        .unwrap_or(0.0);

    catmull_rom(y0, y1, y2, y3, t)
}

/// Evaluate 4-point Catmull-Rom spline at `t in [0, 1]`.
#[inline]
pub fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    let a0 = -0.5 * y0 + 1.5 * y1 - 1.5 * y2 + 0.5 * y3;
    let a1 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let a2 = -0.5 * y0 + 0.5 * y2;
    let a3 = y1;
    a0 * t3 + a1 * t2 + a2 * t + a3
}

/// Stateful zero-allocation varispeed reader tracking continuous fractional source position.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VarispeedState {
    pos_frames: f64,
    ratio: f64,
}

impl Default for VarispeedState {
    fn default() -> Self {
        Self {
            pos_frames: 0.0,
            ratio: VARISPEED_NORMAL,
        }
    }
}

impl VarispeedState {
    /// Create a new varispeed state starting at `pos_frames` with `ratio` in `0.25..=2.0`.
    pub fn new(pos_frames: f64, ratio: f64) -> Result<Self> {
        let ratio = validate_varispeed(ratio)?;
        Ok(Self {
            pos_frames: pos_frames.max(0.0),
            ratio,
        })
    }

    /// Current fractional source frame position.
    #[inline]
    pub fn pos_frames(&self) -> f64 {
        self.pos_frames
    }

    /// Current integer source frame index.
    #[inline]
    pub fn frame_index(&self) -> u64 {
        self.pos_frames.max(0.0).floor() as u64
    }

    /// Current varispeed multiplier (`0.25..=2.00`).
    #[inline]
    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    /// Update the varispeed ratio cleanly without jumping position.
    pub fn set_ratio(&mut self, ratio: f64) -> Result<()> {
        self.ratio = validate_varispeed(ratio)?;
        Ok(())
    }

    /// Seek directly to an exact source frame.
    #[inline]
    pub fn seek(&mut self, frame: f64) {
        self.pos_frames = frame.max(0.0);
    }

    /// Render a single frame across up to `out_channels.len()` channels from `interleaved`
    /// and advance the fractional cursor by `ratio`. Returns `false` if past `total_frames`.
    #[inline]
    pub fn render_frame_into(
        &mut self,
        interleaved: &[f32],
        channels: usize,
        total_frames: usize,
        out_channels: &mut [f32],
    ) -> bool {
        if total_frames == 0 || channels == 0 || self.pos_frames >= total_frames as f64 {
            out_channels.fill(0.0);
            return false;
        }
        let n = out_channels.len().min(channels);
        for (ch, slot) in out_channels.iter_mut().take(n).enumerate() {
            *slot =
                sample_interleaved_cubic(interleaved, channels, total_frames, ch, self.pos_frames);
        }
        out_channels[n..].fill(0.0);
        self.pos_frames += self.ratio;
        true
    }
}

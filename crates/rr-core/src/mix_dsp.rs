//! Mix-bus-only conditioning DSP (`docs/AUDIO_PIPELINE.md` §7 + Q47).
//!
//! Applied strictly to the optional internal software Mix L/R bus and Headphone output;
//! recorded ISO tracks stay 100% bit-pure and unprocessed.
//! Includes: Polarity Flip (`Ø`), 80 Hz 2nd-order Butterworth HPF, 0–20 ms Delay Alignment,
//! and `-1.0 dBFS` Mix-Bus True-Peak Safety Limiter.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::bitset::MAX_TRACKS;
use crate::error::{CoreError, Result};
use crate::tone_gen::dbfs_to_linear;

/// Default HPF cutoff frequency (`80 Hz` 2nd-order Butterworth).
pub const DEFAULT_HPF_HZ: f64 = 80.0;
/// Maximum per-channel delay alignment in milliseconds (`20 ms` for Boom vs wireless Lav).
pub const MAX_DELAY_MS: f32 = 20.0;
/// Default Mix-Bus safety limiter ceiling (`-1.0 dBFS`, Q47).
pub const DEFAULT_LIMITER_CEILING_DBFS: f32 = -1.0;

/// Per-channel Mix-bus-only conditioning parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChannelConditioning {
    /// Polarity inversion (`Ø`).
    pub polarity_invert: bool,
    /// 2nd-order Butterworth high-pass cutoff in Hz (`0.0` = off, usually [`DEFAULT_HPF_HZ`]).
    pub hpf_hz: f32,
    /// Delay alignment in milliseconds (`0.0..=20.0 ms`).
    pub delay_ms: f32,
}

impl Default for ChannelConditioning {
    fn default() -> Self {
        Self {
            polarity_invert: false,
            hpf_hz: 0.0,
            delay_ms: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    /// 2nd-order Butterworth high-pass filter (`Q = 1 / sqrt(2)`).
    fn butterworth_hpf(sample_rate: u32, cutoff_hz: f64) -> Self {
        let sr = (sample_rate.max(1)) as f64;
        let fc = cutoff_hz.clamp(10.0, sr * 0.45);
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let alpha = sin_w0 / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (((1.0 + cos_w0) * 0.5) / a0) as f32,
            b1: ((-(1.0 + cos_w0)) / a0) as f32,
            b2: (((1.0 + cos_w0) * 0.5) / a0) as f32,
            a1: ((-2.0 * cos_w0) / a0) as f32,
            a2: ((1.0 - alpha) / a0) as f32,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f32, c: BiquadCoeffs) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

/// Pre-allocated per-channel Mix-bus conditioning bank (zero allocations on RT thread).
pub struct MixConditioningBank {
    channels: usize,
    sample_rate: u32,
    hpf_coeffs: Vec<BiquadCoeffs>,
    max_delay_samples: usize,
    delay_stride: usize,
    delay_buf: Vec<f32>,
    delay_write_pos: Vec<usize>,
    delay_samples: Vec<usize>,
    hpf_state: Vec<BiquadState>,
    params: Vec<ChannelConditioning>,
}

impl MixConditioningBank {
    /// Allocate conditioning DSP buffers for `channels` channels at `sample_rate`.
    pub fn new(channels: usize, sample_rate: u32) -> Result<Self> {
        if channels == 0 || channels > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels,
                max: MAX_TRACKS,
            });
        }
        let max_delay_samples = ((sample_rate as f32) * (MAX_DELAY_MS * 0.001)).ceil() as usize;
        let delay_stride = max_delay_samples + 1;
        Ok(Self {
            channels,
            sample_rate,
            hpf_coeffs: vec![
                BiquadCoeffs::butterworth_hpf(sample_rate, DEFAULT_HPF_HZ);
                channels
            ],
            max_delay_samples,
            delay_stride,
            delay_buf: vec![0.0; channels * delay_stride],
            delay_write_pos: vec![0; channels],
            delay_samples: vec![0; channels],
            hpf_state: vec![BiquadState::default(); channels],
            params: vec![ChannelConditioning::default(); channels],
        })
    }

    /// Update conditioning settings for channel `ch`.
    pub fn set_channel(&mut self, ch: usize, mut cfg: ChannelConditioning) -> Result<()> {
        if ch >= self.channels {
            return Err(CoreError::IndexOutOfBounds {
                index: ch,
                limit: self.channels,
            });
        }
        cfg.delay_ms = cfg.delay_ms.clamp(0.0, MAX_DELAY_MS);
        let delay_smp = (((self.sample_rate as f32) * cfg.delay_ms * 0.001).round() as usize)
            .min(self.max_delay_samples);
        if self.params[ch].hpf_hz != cfg.hpf_hz {
            self.hpf_coeffs[ch] =
                BiquadCoeffs::butterworth_hpf(self.sample_rate, f64::from(cfg.hpf_hz));
            self.hpf_state[ch] = BiquadState::default();
        }
        self.params[ch] = cfg;
        self.delay_samples[ch] = delay_smp;
        Ok(())
    }

    /// Get current conditioning config for channel `ch`.
    pub fn channel(&self, ch: usize) -> Option<ChannelConditioning> {
        self.params.get(ch).copied()
    }

    /// Process one sample for channel `ch` on the RT thread (zero allocations, zero locks).
    #[inline]
    pub fn process_sample(&mut self, ch: usize, input: f32) -> f32 {
        if ch >= self.channels {
            return input;
        }
        let p = self.params[ch];
        let mut x = if p.polarity_invert { -input } else { input };
        if p.hpf_hz > 0.0 {
            x = self.hpf_state[ch].process(x, self.hpf_coeffs[ch]);
        }
        let delay = self.delay_samples[ch];
        if delay > 0 {
            let stride = self.delay_stride;
            let base = ch * stride;
            let w = self.delay_write_pos[ch];
            self.delay_buf[base + w] = x;
            let r = (w + stride - delay) % stride;
            let out = self.delay_buf[base + r];
            self.delay_write_pos[ch] = (w + 1) % stride;
            out
        } else {
            x
        }
    }
}

/// Transparent stereo Mix-Bus safety limiter (`-1.0 dBFS` ceiling, default ON, Q47).
///
/// Zero allocations, zero locks, linked stereo gain reduction so stereo imaging never shifts.
#[derive(Debug, Clone)]
pub struct MixSafetyLimiter {
    enabled: bool,
    ceiling_dbfs: f32,
    ceiling_linear: f32,
    gain: f32,
    release_coeff: f32,
    last_gr_db: f32,
}

impl MixSafetyLimiter {
    /// Create a `-1.0 dBFS` safety limiter enabled by default.
    pub fn new(sample_rate: u32) -> Self {
        let sr = (sample_rate.max(1)) as f32;
        // Smooth 50 ms release envelope
        let release_coeff = (-1.0 / (sr * 0.050)).exp();
        Self {
            enabled: true,
            ceiling_dbfs: DEFAULT_LIMITER_CEILING_DBFS,
            ceiling_linear: dbfs_to_linear(DEFAULT_LIMITER_CEILING_DBFS),
            gain: 1.0,
            release_coeff,
            last_gr_db: 0.0,
        }
    }

    /// Enable or bypass the safety limiter.
    #[inline]
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.gain = 1.0;
            self.last_gr_db = 0.0;
        }
    }

    /// Returns `true` if the safety limiter is active.
    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Set limiter ceiling in dBFS (clamped to `-12.0..=-0.1 dBFS`).
    pub fn set_ceiling_dbfs(&mut self, ceiling_dbfs: f32) {
        self.ceiling_dbfs = ceiling_dbfs.clamp(-12.0, -0.1);
        self.ceiling_linear = dbfs_to_linear(self.ceiling_dbfs);
    }

    /// Current gain reduction in dB (`<= 0.0`).
    #[inline]
    pub fn gain_reduction_db(&self) -> f32 {
        self.last_gr_db
    }

    /// Process a stereo sample pair `(left, right)` on the RT thread.
    #[inline]
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        if !self.enabled {
            return (left, right);
        }
        let peak = left.abs().max(right.abs());
        let target_gain = if peak > self.ceiling_linear {
            self.ceiling_linear / peak
        } else {
            1.0
        };
        if target_gain < self.gain {
            // Instant brickwall attack so peak never exceeds ceiling
            self.gain = target_gain;
        } else {
            self.gain = self.release_coeff * self.gain + (1.0 - self.release_coeff) * target_gain;
        }
        let out_l = (left * self.gain).clamp(-self.ceiling_linear, self.ceiling_linear);
        let out_r = (right * self.gain).clamp(-self.ceiling_linear, self.ceiling_linear);
        self.last_gr_db = if self.gain >= 0.9999 {
            0.0
        } else {
            20.0 * self.gain.max(1e-6).log10()
        };
        (out_l, out_r)
    }
}

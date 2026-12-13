//! Pure-Rust zero-allocation cubic Hermite variable-rate ASRC for unsynced secondary audio devices
//! and independent local WASAPI headphone monitor taps (`docs/AUDIO_PIPELINE.md` §6).

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// Clock synchronization status displayed per device in the Patchbay (`AUDIO_PIPELINE.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ClockSyncState {
    /// Hardware-clocked (Dante/Wordclock/AES) with optional static latency alignment offset.
    ClockLocked { latency_offset_samples: i32 },
    /// Unsynced clock compensated via transparent ASRC (explicitly warns operator of non-phase-coherence).
    UnsyncedAsrc { drift_ppm: f64 },
}

impl ClockSyncState {
    /// Human-readable badge text for the Patchbay UI.
    pub fn badge_label(&self) -> String {
        match *self {
            Self::ClockLocked {
                latency_offset_samples: 0,
            } => "CLOCK LOCKED".to_string(),
            Self::ClockLocked {
                latency_offset_samples,
            } => format!("CLOCK LOCKED ({latency_offset_samples:+} smp)"),
            Self::UnsyncedAsrc { drift_ppm } => {
                format!("UNSYNCED · ASRC {drift_ppm:+.1} ppm (Not Phase-Coherent)")
            }
        }
    }

    /// True if phase-coherent with the master clock.
    #[inline]
    pub fn is_phase_coherent(&self) -> bool {
        matches!(self, Self::ClockLocked { .. })
    }
}

/// Zero-alloc multi-channel 4-point cubic Hermite (Catmull-Rom) fractional resampler.
///
/// Designed for micro-drift compensation (±5000 ppm) and nominal sample-rate ratios
/// with zero heap allocations during [`AsrcResampler::process_interleaved`].
#[derive(Debug, Clone)]
pub struct AsrcResampler {
    channels: usize,
    /// Fractional read cursor relative to the history window `[h0, h1, h2, h3]`.
    frac_pos: f64,
    /// Current input-frames-per-output-frame ratio (`1.0` = nominal lock).
    ratio: f64,
    /// Nominal ratio (`in_rate / out_rate`).
    nominal_ratio: f64,
    /// 4-frame history per channel stored interleaved `[frame * channels + ch]`.
    history: Vec<f32>,
    /// PI servo integral term for drift tracking.
    integral_err: f64,
}

impl AsrcResampler {
    /// Allocate a resampler once outside the RT thread.
    pub fn new(channels: usize, in_rate_hz: f64, out_rate_hz: f64) -> Result<Self> {
        if channels == 0 || channels > 512 {
            return Err(CoreError::InvalidChannelCount { channels, max: 512 });
        }
        if in_rate_hz <= 0.0 || out_rate_hz <= 0.0 {
            return Err(CoreError::UnsupportedSampleRate(0));
        }
        let nominal_ratio = in_rate_hz / out_rate_hz;
        Ok(Self {
            channels,
            frac_pos: 0.0,
            ratio: nominal_ratio,
            nominal_ratio,
            history: vec![0.0; 4 * channels],
            integral_err: 0.0,
        })
    }

    /// Reset internal filter history and servo state (zero allocations).
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.frac_pos = 0.0;
        self.ratio = self.nominal_ratio;
        self.integral_err = 0.0;
    }

    /// Manually set drift adjustment in parts-per-million (`±5000 ppm` clamped).
    #[inline]
    pub fn set_drift_ppm(&mut self, ppm: f64) {
        let clamped = ppm.clamp(-5_000.0, 5_000.0);
        self.ratio = self.nominal_ratio * (1.0 + clamped * 1e-6);
    }

    /// Update drift ratio from ring-buffer fill error (`actual_fill - target_fill`, normalized `-1.0..=1.0`).
    #[inline]
    pub fn update_servo(&mut self, fill_error_norm: f64) {
        let err = fill_error_norm.clamp(-1.0, 1.0);
        self.integral_err = (self.integral_err + err * 1e-5).clamp(-0.005, 0.005);
        let adjust = (err * 5e-4 + self.integral_err).clamp(-0.005, 0.005);
        self.ratio = self.nominal_ratio * (1.0 + adjust);
    }

    /// Current measured drift relative to nominal ratio in ppm.
    #[inline]
    pub fn drift_ppm(&self) -> f64 {
        ((self.ratio / self.nominal_ratio) - 1.0) * 1_000_000.0
    }

    /// Return current [`ClockSyncState`] badge.
    #[inline]
    pub fn sync_state(&self) -> ClockSyncState {
        ClockSyncState::UnsyncedAsrc {
            drift_ppm: self.drift_ppm(),
        }
    }

    /// Resample `input` frames into `output` frames without heap allocations.
    ///
    /// Returns `(input_frames_consumed, output_frames_written)`.
    pub fn process_interleaved(&mut self, input: &[f32], output: &mut [f32]) -> (usize, usize) {
        let ch = self.channels;
        if ch == 0 {
            return (0, 0);
        }
        let in_frames = input.len() / ch;
        let max_out = output.len() / ch;
        let mut in_idx = 0usize;
        let mut out_idx = 0usize;

        while out_idx < max_out {
            while self.frac_pos >= 1.0 {
                if in_idx >= in_frames {
                    return (in_idx, out_idx);
                }
                self.shift_in_frame(&input[in_idx * ch..(in_idx + 1) * ch]);
                in_idx += 1;
                self.frac_pos -= 1.0;
            }

            let t = self.frac_pos as f32;
            let dst_base = out_idx * ch;
            for c in 0..ch {
                let y0 = self.history[c];
                let y1 = self.history[ch + c];
                let y2 = self.history[2 * ch + c];
                let y3 = self.history[3 * ch + c];
                output[dst_base + c] = hermite4(y0, y1, y2, y3, t);
            }
            out_idx += 1;
            self.frac_pos += self.ratio;
        }

        (in_idx, out_idx)
    }

    #[inline]
    fn shift_in_frame(&mut self, frame: &[f32]) {
        let ch = self.channels;
        self.history.copy_within(ch..4 * ch, 0);
        self.history[3 * ch..4 * ch].copy_from_slice(frame);
    }
}

/// 4-point Catmull-Rom cubic Hermite interpolation for `t in [0, 1)`.
#[inline]
fn hermite4(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}

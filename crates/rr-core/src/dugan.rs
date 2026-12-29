//! Dugan-style gain-sharing automixer for the optional software Mix L/R bus (Q46).
//!
//! Strictly operates on the software Mix bus only — recorded ISOs stay 100% raw.
//! Supports per-channel `AUTO / MANUAL / OFF`, `-12..+12 dB` weight/priority trim,
//! and real-time lock-free Gain-Reduction (`dB`) metering.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::MAX_TRACKS;

/// Minimum and maximum per-channel Dugan weight/priority trim in dB (Q46).
pub const MIN_WEIGHT_DB: f32 = -12.0;
pub const MAX_WEIGHT_DB: f32 = 12.0;

/// Subnormal flush threshold to prevent x86 denormal CPU stalls during quiet pauses.
const DENORMAL_FLOOR: f32 = 1e-20;

/// Per-channel Dugan participation mode (Q46).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum DuganMode {
    /// Channel excluded from automix (muted from automixed sum unless handled outside).
    #[default]
    Off = 0,
    /// Unity pass-through (`0 dB` gain reduction, does not pull down auto channels).
    Manual = 1,
    /// Dynamic gain-sharing proportional to weighted speech energy.
    Auto = 2,
}

impl DuganMode {
    #[inline]
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Manual,
            2 => Self::Auto,
            _ => Self::Off,
        }
    }
}

/// Zero-allocation RT Dugan gain-sharing automixer (`1..=512` channels).
pub struct DuganAutomixer {
    channels: usize,
    enabled: AtomicBool,
    modes: Vec<AtomicU8>,
    weights_linear: Vec<AtomicU32>,
    /// Linear smoothed gain stored atomically by RT thread; converted to dB only on UI read.
    gain_linear_meter: Vec<AtomicU32>,
    envelopes: Vec<f32>,
    smoothed_gains: Vec<f32>,
    /// Pre-allocated per-frame scratch caches so RT loop loads each atomic only once.
    mode_scratch: Vec<DuganMode>,
    weight_scratch: Vec<f32>,
    attack_alpha: f32,
    release_alpha: f32,
    gain_smooth_alpha: f32,
}

impl DuganAutomixer {
    /// Pre-allocate automixer state for `channels` at `sample_rate`.
    pub fn new(channels: usize, sample_rate: u32) -> Result<Self> {
        if channels == 0 || channels > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels,
                max: MAX_TRACKS,
            });
        }
        let sr = (sample_rate.max(1)) as f32;
        let attack_alpha = 1.0 - (-1.0 / (sr * 0.005)).exp(); // 5 ms attack
        let release_alpha = 1.0 - (-1.0 / (sr * 0.120)).exp(); // 120 ms release
        let gain_smooth_alpha = 1.0 - (-1.0 / (sr * 0.015)).exp(); // 15 ms gain glide

        let mut modes = Vec::with_capacity(channels);
        let mut weights_linear = Vec::with_capacity(channels);
        let mut gain_linear_meter = Vec::with_capacity(channels);
        for _ in 0..channels {
            modes.push(AtomicU8::new(DuganMode::Manual as u8));
            weights_linear.push(AtomicU32::new(1.0_f32.to_bits()));
            gain_linear_meter.push(AtomicU32::new(1.0_f32.to_bits()));
        }

        Ok(Self {
            channels,
            enabled: AtomicBool::new(false),
            modes,
            weights_linear,
            gain_linear_meter,
            envelopes: vec![0.0; channels],
            smoothed_gains: vec![1.0; channels],
            mode_scratch: vec![DuganMode::Manual; channels],
            weight_scratch: vec![1.0; channels],
            attack_alpha,
            release_alpha,
            gain_smooth_alpha,
        })
    }

    /// Globally enable or bypass the Dugan automixer.
    #[inline]
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// True if Dugan automixing is active.
    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Set per-channel `AUTO / MANUAL / OFF` mode.
    #[inline]
    pub fn set_channel_mode(&self, ch: usize, mode: DuganMode) {
        if let Some(m) = self.modes.get(ch) {
            m.store(mode as u8, Ordering::Relaxed);
        }
    }

    /// Read per-channel mode.
    #[inline]
    pub fn channel_mode(&self, ch: usize) -> DuganMode {
        self.modes
            .get(ch)
            .map(|m| DuganMode::from_u8(m.load(Ordering::Relaxed)))
            .unwrap_or(DuganMode::Off)
    }

    /// Set per-channel weight/priority trim (`-12.0..=+12.0 dB`).
    #[inline]
    pub fn set_channel_weight_db(&self, ch: usize, weight_db: f32) {
        if let Some(w) = self.weights_linear.get(ch) {
            let finite = if weight_db.is_finite() {
                weight_db
            } else {
                0.0
            };
            let clamped = finite.clamp(MIN_WEIGHT_DB, MAX_WEIGHT_DB);
            let lin = 10.0_f32.powf(clamped / 20.0);
            w.store(lin.to_bits(), Ordering::Relaxed);
        }
    }

    /// Read real-time Gain Reduction in dB (`<= 0.0`, `0.0` when unity) for UI GR bar.
    #[inline]
    pub fn gain_reduction_db(&self, ch: usize) -> f32 {
        let smoothed = self
            .gain_linear_meter
            .get(ch)
            .map(|g| f32::from_bits(g.load(Ordering::Relaxed)))
            .unwrap_or(1.0);
        if !smoothed.is_finite() || smoothed >= 0.9999 {
            0.0
        } else if smoothed <= 1e-5 {
            -96.0
        } else {
            20.0 * smoothed.log10()
        }
    }

    /// Compute Dugan gain multipliers for one audio frame into `gains_out` (`len >= active_ch`).
    ///
    /// Zero allocations, zero locks, zero transcendentals (`log10` deferred to UI poll),
    /// and immune to non-finite/subnormal samples.
    #[inline]
    pub fn compute_frame_gains(&mut self, frame_samples: &[f32], gains_out: &mut [f32]) {
        let n = self.channels.min(frame_samples.len()).min(gains_out.len());
        if !self.enabled.load(Ordering::Relaxed) {
            for c in 0..n {
                gains_out[c] = 1.0;
                self.gain_linear_meter[c].store(1.0_f32.to_bits(), Ordering::Relaxed);
            }
            return;
        }

        const NOISE_FLOOR: f32 = 1e-6;
        let mut weighted_sum = 0.0_f32;
        let mut auto_count = 0usize;

        for c in 0..n {
            let mode = DuganMode::from_u8(self.modes[c].load(Ordering::Relaxed));
            self.mode_scratch[c] = mode;
            if mode == DuganMode::Auto {
                let raw = frame_samples[c];
                let x = if raw.is_finite() { raw.abs() } else { 0.0 };
                let env = self.envelopes[c];
                let alpha = if x > env {
                    self.attack_alpha
                } else {
                    self.release_alpha
                };
                let mut new_env = env + alpha * (x - env);
                if new_env < DENORMAL_FLOOR {
                    new_env = 0.0;
                }
                self.envelopes[c] = new_env;
                let weight = f32::from_bits(self.weights_linear[c].load(Ordering::Relaxed));
                self.weight_scratch[c] = weight;
                weighted_sum += (new_env * weight) + NOISE_FLOOR;
                auto_count += 1;
            }
        }

        let gs = self.gain_smooth_alpha;
        let inv_sum = if auto_count > 1 && weighted_sum > 0.0 {
            1.0 / weighted_sum
        } else {
            0.0
        };

        for c in 0..n {
            let target = match self.mode_scratch[c] {
                DuganMode::Off => 0.0,
                DuganMode::Manual => 1.0,
                DuganMode::Auto => {
                    if inv_sum == 0.0 {
                        1.0
                    } else {
                        (((self.envelopes[c] * self.weight_scratch[c]) + NOISE_FLOOR) * inv_sum)
                            .clamp(0.01, 1.0)
                    }
                }
            };
            let mut smoothed = self.smoothed_gains[c] + gs * (target - self.smoothed_gains[c]);
            if smoothed < DENORMAL_FLOOR {
                smoothed = 0.0;
            }
            self.smoothed_gains[c] = smoothed;
            gains_out[c] = smoothed;
            self.gain_linear_meter[c].store(smoothed.to_bits(), Ordering::Relaxed);
        }
    }
}

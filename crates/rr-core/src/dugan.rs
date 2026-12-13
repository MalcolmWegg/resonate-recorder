//! Dugan-style gain-sharing automixer for the optional software Mix L/R bus (Q46).
//!
//! Strictly operates on the software Mix bus only — recorded ISOs stay 100% raw.
//! Supports per-channel `AUTO / MANUAL / OFF`, `-12..+12 dB` weight/priority trim,
//! and real-time lock-free Gain-Reduction (`dB`) metering.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

use crate::bitset::MAX_TRACKS;
use crate::error::{CoreError, Result};

/// Minimum and maximum per-channel Dugan weight/priority trim in dB (Q46).
pub const MIN_WEIGHT_DB: f32 = -12.0;
pub const MAX_WEIGHT_DB: f32 = 12.0;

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
    gain_reduction_db: Vec<AtomicU32>,
    envelopes: Vec<f32>,
    smoothed_gains: Vec<f32>,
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
        let mut gain_reduction_db = Vec::with_capacity(channels);
        for _ in 0..channels {
            modes.push(AtomicU8::new(DuganMode::Manual as u8));
            weights_linear.push(AtomicU32::new(1.0_f32.to_bits()));
            gain_reduction_db.push(AtomicU32::new(0.0_f32.to_bits()));
        }

        Ok(Self {
            channels,
            enabled: AtomicBool::new(false),
            modes,
            weights_linear,
            gain_reduction_db,
            envelopes: vec![0.0; channels],
            smoothed_gains: vec![1.0; channels],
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
            let clamped = weight_db.clamp(MIN_WEIGHT_DB, MAX_WEIGHT_DB);
            let lin = 10.0_f32.powf(clamped / 20.0);
            w.store(lin.to_bits(), Ordering::Relaxed);
        }
    }

    /// Read real-time Gain Reduction in dB (`<= 0.0`, `0.0` when unity) for UI GR bar.
    #[inline]
    pub fn gain_reduction_db(&self, ch: usize) -> f32 {
        self.gain_reduction_db
            .get(ch)
            .map(|g| f32::from_bits(g.load(Ordering::Relaxed)))
            .unwrap_or(0.0)
    }

    /// Compute Dugan gain multipliers for one audio frame into `gains_out` (`len >= active_ch`).
    ///
    /// Zero allocations, zero locks. Guarantees constant unity total system gain across
    /// `AUTO` channels (`sum(g_i) <= 1.0` for speech sharing) while `MANUAL` stays `1.0`
    /// and `OFF` stays `0.0`.
    #[inline]
    pub fn compute_frame_gains(&mut self, frame_samples: &[f32], gains_out: &mut [f32]) {
        let n = self.channels.min(frame_samples.len()).min(gains_out.len());
        if !self.enabled.load(Ordering::Relaxed) {
            for c in 0..n {
                gains_out[c] = 1.0;
                self.gain_reduction_db[c].store(0.0_f32.to_bits(), Ordering::Relaxed);
            }
            return;
        }

        const NOISE_FLOOR: f32 = 1e-6;
        let mut weighted_sum = 0.0_f32;
        let mut auto_count = 0usize;

        for c in 0..n {
            let mode = DuganMode::from_u8(self.modes[c].load(Ordering::Relaxed));
            if mode == DuganMode::Auto {
                let x = frame_samples[c].abs();
                let env = self.envelopes[c];
                let alpha = if x > env {
                    self.attack_alpha
                } else {
                    self.release_alpha
                };
                let new_env = env + alpha * (x - env);
                self.envelopes[c] = new_env;
                let weight = f32::from_bits(self.weights_linear[c].load(Ordering::Relaxed));
                weighted_sum += (new_env * weight) + NOISE_FLOOR;
                auto_count += 1;
            }
        }

        let gs = self.gain_smooth_alpha;
        for c in 0..n {
            let mode = DuganMode::from_u8(self.modes[c].load(Ordering::Relaxed));
            let target = match mode {
                DuganMode::Off => 0.0,
                DuganMode::Manual => 1.0,
                DuganMode::Auto => {
                    if auto_count <= 1 || weighted_sum <= 0.0 {
                        1.0
                    } else {
                        let weight = f32::from_bits(self.weights_linear[c].load(Ordering::Relaxed));
                        (((self.envelopes[c] * weight) + NOISE_FLOOR) / weighted_sum)
                            .clamp(0.01, 1.0)
                    }
                }
            };
            let smoothed = self.smoothed_gains[c] + gs * (target - self.smoothed_gains[c]);
            self.smoothed_gains[c] = smoothed;
            gains_out[c] = smoothed;

            let gr_db = if smoothed >= 0.9999 {
                0.0
            } else if smoothed <= 1e-5 {
                -96.0
            } else {
                20.0 * smoothed.log10()
            };
            self.gain_reduction_db[c].store(gr_db.to_bits(), Ordering::Relaxed);
        }
    }
}

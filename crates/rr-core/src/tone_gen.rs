//! Zero-allocation reference calibration tone generator (`1 kHz @ -20 dBFS` default, Q49).

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

/// Default broadcast calibration frequency (`1000.0 Hz`).
pub const DEFAULT_TONE_FREQ_HZ: f64 = 1_000.0;
/// Default broadcast reference level (`-20.0 dBFS`, linear amplitude `0.1`).
pub const DEFAULT_TONE_DBFS: f32 = -20.0;

/// Configuration for the calibration tone generator (Q49).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ToneConfig {
    pub freq_hz: f64,
    pub level_dbfs: f32,
    /// When `true` (default), automatically disable tone on `REC` start.
    pub auto_off_on_record: bool,
    /// Explicit override (`Hold Tone for Head-of-Roll`) keeping tone active on `REC` start.
    pub hold_for_head_of_roll: bool,
    /// Route tone to headphone monitor output.
    pub route_to_headphones: bool,
    /// Route tone to armed recording tracks.
    pub route_to_armed_tracks: bool,
}

impl Default for ToneConfig {
    fn default() -> Self {
        Self {
            freq_hz: DEFAULT_TONE_FREQ_HZ,
            level_dbfs: DEFAULT_TONE_DBFS,
            auto_off_on_record: true,
            hold_for_head_of_roll: false,
            route_to_headphones: true,
            route_to_armed_tracks: true,
        }
    }
}

/// Phase-continuous zero-alloc sine oscillator for head-of-roll calibration tone.
#[derive(Debug, Clone)]
pub struct ToneGenerator {
    config: ToneConfig,
    sample_rate: f64,
    phase: f64,
    phase_inc: f64,
    amplitude: f32,
    active: bool,
}

impl ToneGenerator {
    /// Create a new generator at `sample_rate` (initially inactive).
    pub fn new(sample_rate: u32, config: ToneConfig) -> Self {
        let sr = (sample_rate.max(1)) as f64;
        let amplitude = dbfs_to_linear(config.level_dbfs);
        Self {
            phase_inc: TAU * config.freq_hz / sr,
            sample_rate: sr,
            phase: 0.0,
            amplitude,
            config,
            active: false,
        }
    }

    /// Enable or disable tone output.
    #[inline]
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// Returns `true` when tone is actively generating.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Current configuration.
    #[inline]
    pub fn config(&self) -> ToneConfig {
        self.config
    }

    /// Update configuration and recompute phase increment + amplitude.
    pub fn set_config(&mut self, config: ToneConfig) {
        self.config = config;
        self.phase_inc = TAU * config.freq_hz / self.sample_rate;
        self.amplitude = dbfs_to_linear(config.level_dbfs);
    }

    /// Q49 hook invoked when `REC` starts: auto-disables tone unless `hold_for_head_of_roll` is set.
    #[inline]
    pub fn on_record_start(&mut self) {
        if self.active && self.config.auto_off_on_record && !self.config.hold_for_head_of_roll {
            self.active = false;
        }
    }

    /// Generate the next mono sample (`0.0` if inactive). Zero allocations.
    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let s = (self.phase.sin() as f32) * self.amplitude;
        self.phase += self.phase_inc;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        s
    }

    /// Fill an interleaved buffer with tone on every channel where `channel_mask(ch)` is true.
    #[inline]
    pub fn write_interleaved<F>(&mut self, buf: &mut [f32], channels: usize, mut channel_mask: F)
    where
        F: FnMut(usize) -> bool,
    {
        if !self.active || channels == 0 {
            return;
        }
        let frames = buf.len() / channels;
        for f in 0..frames {
            let sample = self.next_sample();
            let base = f * channels;
            for ch in 0..channels {
                if channel_mask(ch) {
                    buf[base + ch] = sample;
                }
            }
        }
    }
}

/// Convert dBFS (`<= 0.0`) to linear amplitude (`0.0..=1.0`).
#[inline]
pub fn dbfs_to_linear(dbfs: f32) -> f32 {
    if dbfs <= -120.0 {
        0.0
    } else {
        10.0_f32.powf(dbfs / 20.0)
    }
}

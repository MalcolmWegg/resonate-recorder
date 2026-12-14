//! Built-in Thumper sub-bass pulse generator (Bus E, Q16: `50 Hz` sine burst with accented
//! downbeat) and 4-beep Count-In / Click synthesizer (Q18: PA + Earwig default).

use std::f64::consts::{PI, TAU};

use rr_core::dbfs_to_linear;
use serde::{Deserialize, Serialize};

use crate::bpm::BeatGrid;
use crate::error::{PlaybackError, Result};

/// Q16 default Thumper fundamental frequency (`50 Hz`).
pub const DEFAULT_THUMPER_FREQ_HZ: f64 = 50.0;
/// Minimum configurable Thumper frequency (`30 Hz`).
pub const MIN_THUMPER_FREQ_HZ: f64 = 30.0;
/// Maximum configurable Thumper frequency (`70 Hz`).
pub const MAX_THUMPER_FREQ_HZ: f64 = 70.0;
/// Minimum configurable Thumper decay (`30 ms`).
pub const MIN_THUMPER_DECAY_MS: f32 = 30.0;
/// Maximum configurable Thumper decay (`250 ms`).
pub const MAX_THUMPER_DECAY_MS: f32 = 250.0;

/// Configuration for Bus E Thumper sub-bass pulse generator (Q16).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThumperConfig {
    pub enabled: bool,
    /// Fundamental sine frequency in Hz (`30..=70 Hz`, default `50 Hz`).
    pub freq_hz: f64,
    /// Frequency offset added on Beat 1 downbeat (e.g., `+6 Hz` -> `56 Hz`).
    pub accent_freq_offset_hz: f64,
    /// Gain boost in dB on Beat 1 downbeat (e.g., `+3.0 dB`).
    pub accent_gain_db: f32,
    /// Exponential decay time constant in ms (`30..=250 ms`, default `90 ms`).
    pub decay_ms: f32,
    /// Smooth raised-cosine attack in ms (`2..=15 ms`, default `4 ms`) to prevent clicks.
    pub attack_ms: f32,
    /// Output level of regular beats in dBFS (default `-6.0 dBFS`).
    pub level_dbfs: f32,
}

impl Default for ThumperConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            freq_hz: DEFAULT_THUMPER_FREQ_HZ,
            accent_freq_offset_hz: 6.0,
            accent_gain_db: 3.0,
            decay_ms: 90.0,
            attack_ms: 4.0,
            level_dbfs: -6.0,
        }
    }
}

impl ThumperConfig {
    /// Validate Thumper ranges per Q16.
    pub fn validate(&self) -> Result<()> {
        if !self.freq_hz.is_finite()
            || !(MIN_THUMPER_FREQ_HZ..=MAX_THUMPER_FREQ_HZ).contains(&self.freq_hz)
        {
            return Err(PlaybackError::InvalidConfig(
                "thumper freq_hz must be within 30..=70 Hz",
            ));
        }
        if !self.decay_ms.is_finite()
            || !(MIN_THUMPER_DECAY_MS..=MAX_THUMPER_DECAY_MS).contains(&self.decay_ms)
        {
            return Err(PlaybackError::InvalidConfig(
                "thumper decay_ms must be within 30..=250 ms",
            ));
        }
        if !self.attack_ms.is_finite() || !(1.0..=20.0).contains(&self.attack_ms) {
            return Err(PlaybackError::InvalidConfig(
                "thumper attack_ms must be within 1..=20 ms",
            ));
        }
        Ok(())
    }
}

/// Zero-allocation sample-accurate Thumper synthesizer locked to a [`BeatGrid`].
#[derive(Debug, Clone)]
pub struct ThumperGenerator {
    config: ThumperConfig,
    sample_rate: f64,
    phase: f64,
    phase_inc: f64,
    env_sample: usize,
    attack_samples: usize,
    decay_coeff: f32,
    current_amp: f32,
    env_active: bool,
    last_global_beat: Option<i64>,
}

impl ThumperGenerator {
    /// Create a new Thumper generator for `sample_rate`.
    pub fn new(sample_rate: u32, config: ThumperConfig) -> Result<Self> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        config.validate()?;
        let sr = sample_rate as f64;
        let mut gen = Self {
            config,
            sample_rate: sr,
            phase: 0.0,
            phase_inc: TAU * config.freq_hz / sr,
            env_sample: 0,
            attack_samples: ((config.attack_ms as f64 * 0.001) * sr).round().max(1.0) as usize,
            decay_coeff: Self::compute_decay_coeff(config.decay_ms, sr),
            current_amp: 0.0,
            env_active: false,
            last_global_beat: None,
        };
        gen.apply_config(config)?;
        Ok(gen)
    }

    #[inline]
    fn compute_decay_coeff(decay_ms: f32, sr: f64) -> f32 {
        let tau_samples = (decay_ms as f64 * 0.001 * sr).max(1.0);
        // Reach ~-30 dB over decay_ms (`exp(-3.5 / tau_samples)` per sample).
        (-3.5 / tau_samples).exp() as f32
    }

    /// Update configuration safely.
    pub fn apply_config(&mut self, config: ThumperConfig) -> Result<()> {
        config.validate()?;
        self.config = config;
        self.attack_samples = ((config.attack_ms as f64 * 0.001) * self.sample_rate)
            .round()
            .max(1.0) as usize;
        self.decay_coeff = Self::compute_decay_coeff(config.decay_ms, self.sample_rate);
        Ok(())
    }

    /// Current Thumper configuration.
    #[inline]
    pub fn config(&self) -> ThumperConfig {
        self.config
    }

    /// Reset beat tracking and envelope (call on seek or stop).
    #[inline]
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.env_sample = 0;
        self.current_amp = 0.0;
        self.env_active = false;
        self.last_global_beat = None;
    }

    /// Manually trigger a beat pulse (`is_downbeat = true` applies Q16 Beat-1 pitch & level accent).
    #[inline]
    pub fn trigger_beat(&mut self, is_downbeat: bool) {
        let freq = if is_downbeat {
            self.config.freq_hz + self.config.accent_freq_offset_hz
        } else {
            self.config.freq_hz
        };
        let level_db = if is_downbeat {
            (self.config.level_dbfs + self.config.accent_gain_db).min(-0.5)
        } else {
            self.config.level_dbfs
        };
        self.phase = 0.0;
        self.phase_inc = TAU * freq / self.sample_rate;
        self.env_sample = 0;
        self.current_amp = dbfs_to_linear(level_db);
        self.env_active = true;
    }

    /// Generate the next Thumper sample synchronized to `timeline_frame` on `grid`. Zero-alloc.
    #[inline]
    pub fn next_sample_for_grid(&mut self, timeline_frame: f64, grid: &BeatGrid) -> f32 {
        if !self.config.enabled {
            return 0.0;
        }
        let pos = grid.position_at_frame(timeline_frame);
        let should_fire = match self.last_global_beat {
            None => pos.global_beat >= 0 && pos.beat_frac < 0.05,
            Some(prev) => pos.global_beat != prev && pos.global_beat >= 0,
        };
        if should_fire {
            self.trigger_beat(pos.beat == 1);
        }
        self.last_global_beat = Some(pos.global_beat);
        self.next_pulse_sample()
    }

    /// Advance the active pulse envelope by one sample. Zero-alloc.
    #[inline]
    pub fn next_pulse_sample(&mut self) -> f32 {
        if !self.env_active {
            return 0.0;
        }
        let env = if self.env_sample < self.attack_samples {
            let frac = (self.env_sample as f64) / (self.attack_samples as f64);
            (0.5 * (1.0 - (PI * frac).cos())) as f32
        } else {
            self.current_amp *= self.decay_coeff;
            if self.current_amp < 1e-5 {
                self.env_active = false;
                return 0.0;
            }
            1.0
        };
        self.env_sample += 1;
        let out = (self.phase.sin() as f32) * self.current_amp * env;
        self.phase += self.phase_inc;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        out
    }
}

/// Configuration for the 4-beep audible Count-In and optional metronome Click (Q18).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CountInConfig {
    pub enabled: bool,
    pub beats: u8,
    /// Q18 default: route count-in to Bus A (PA Speaker) = `true`.
    pub route_to_pa: bool,
    /// Q18 default: route count-in to Bus B (Actor Earwig / IFB) = `true`.
    pub route_to_earwig: bool,
    /// Route ongoing click track to Bus B (Earwig) during song playback.
    pub click_to_earwig: bool,
    /// Explicitly allow ongoing click on Bus A (PA Speaker) — `false` by default!
    pub click_to_pa: bool,
    pub level_dbfs: f32,
}

impl Default for CountInConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            beats: 4,
            route_to_pa: true,
            route_to_earwig: true,
            click_to_earwig: true,
            click_to_pa: false,
            level_dbfs: -14.0,
        }
    }
}

/// Zero-allocation short percussive sine click/beep synthesizer for count-in & metronome.
#[derive(Debug, Clone)]
pub struct ClickBeepSynth {
    sample_rate: f64,
    phase: f64,
    phase_inc: f64,
    amp: f32,
    decay_coeff: f32,
    active: bool,
}

impl ClickBeepSynth {
    /// Create a new click/beep synthesizer.
    pub fn new(sample_rate: u32) -> Result<Self> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        let sr = sample_rate as f64;
        let tau = (0.025 * sr).max(1.0);
        Ok(Self {
            sample_rate: sr,
            phase: 0.0,
            phase_inc: TAU * 1000.0 / sr,
            amp: 0.0,
            decay_coeff: (-3.5 / tau).exp() as f32,
            active: false,
        })
    }

    /// Trigger a short click beep (`accent = true` -> 1600 Hz, otherwise 1000 Hz).
    #[inline]
    pub fn trigger(&mut self, accent: bool, level_dbfs: f32) {
        let freq = if accent { 1_600.0 } else { 1_000.0 };
        self.phase = 0.0;
        self.phase_inc = TAU * freq / self.sample_rate;
        self.amp = dbfs_to_linear(level_dbfs);
        self.active = true;
    }

    /// Reset active beep state.
    #[inline]
    pub fn reset(&mut self) {
        self.active = false;
        self.amp = 0.0;
    }

    /// Generate one click/beep sample. Zero-alloc.
    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let out = (self.phase.sin() as f32) * self.amp;
        self.phase += self.phase_inc;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        self.amp *= self.decay_coeff;
        if self.amp < 1e-5 {
            self.active = false;
        }
        out
    }
}

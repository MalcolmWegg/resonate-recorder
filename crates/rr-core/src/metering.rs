//! Lock-free 60fps peak/RMS metering with `-20 dBFS` broadcast ballistics, `2s` peak hold,
//! red clip latch (`> -0.5 dBFS`, Q14 auto-clear on REC), expanded broadcast scale (Q13),
//! and Pre-Fader / Post-Fader tap selection (Q50).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

use crate::bitset::MAX_TRACKS;
use crate::error::{CoreError, Result};

/// Broadcast reference level (`-20 dBFS`).
pub const REFERENCE_LEVEL_DBFS: f32 = -20.0;
/// Red clip latch threshold (`-0.5 dBFS`, `docs/MIXER_JUDGMENT.md` §6).
pub const CLIP_THRESHOLD_DBFS: f32 = -0.5;
/// Linear amplitude corresponding to `-0.5 dBFS` (`10^(-0.5/20)`).
pub const CLIP_THRESHOLD_LINEAR: f32 = 0.944_060_86;
/// Yellow warning band lower threshold (`-12 dBFS`).
pub const WARNING_THRESHOLD_DBFS: f32 = -12.0;
/// Default peak hold duration (`2.0 seconds`).
pub const DEFAULT_PEAK_HOLD_SECS: f32 = 2.0;
/// Default RMS integration window (`300 ms`).
pub const DEFAULT_RMS_WINDOW_MS: f32 = 300.0;
/// Floor in dBFS for digital silence.
pub const FLOOR_DBFS: f32 = -96.0;

/// Global meter tap selection (Q50: Pre-Fader default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum MeterTap {
    /// Raw digital input level hitting ISO WAVs (default).
    #[default]
    PreFader = 0,
    /// Post-fader level feeding the software Mix bus.
    PostFader = 1,
}

/// Visual meter zone derived from dBFS level (`docs/MIXER_JUDGMENT.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeterZone {
    Normal,
    Warning,
    Hot,
    Clip,
}

/// Immutable per-channel meter reading polled at 60fps by the UI bridge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChannelMeterSnapshot {
    pub peak_dbfs: f32,
    pub rms_dbfs: f32,
    pub peak_hold_dbfs: f32,
    pub clipped: bool,
    /// Normalized position (`0.0..=1.0`) on the Q13 expanded broadcast scale.
    pub scale_pos: f32,
    pub zone: MeterZone,
}

/// Convert linear peak/RMS (`>= 0.0`) to dBFS clamped at [`FLOOR_DBFS`].
#[inline]
pub fn linear_to_dbfs(linear: f32) -> f32 {
    if linear <= 1e-5 {
        FLOOR_DBFS
    } else {
        (20.0 * linear.log10()).clamp(FLOOR_DBFS, 0.0)
    }
}

/// Q13 Expanded upper-range broadcast meter scale (`-60..0 dBFS`).
///
/// Maps `-24..0 dBFS` across the upper `60%` (`0.40..=1.00`) and `-60..-24 dBFS`
/// across the lower `40%` (`0.00..=0.40`).
#[inline]
pub fn broadcast_scale_norm(dbfs: f32) -> f32 {
    if dbfs <= -60.0 {
        0.0
    } else if dbfs < -24.0 {
        ((dbfs + 60.0) / 36.0) * 0.40
    } else if dbfs >= 0.0 {
        1.0
    } else {
        0.40 + ((dbfs + 24.0) / 24.0) * 0.60
    }
}

/// Classify a dBFS reading into broadcast color zones (`MIXER_JUDGMENT.md` §6).
#[inline]
pub fn meter_zone(dbfs: f32, clipped: bool) -> MeterZone {
    if clipped || dbfs > CLIP_THRESHOLD_DBFS {
        MeterZone::Clip
    } else if dbfs >= -3.0 {
        MeterZone::Hot
    } else if dbfs >= WARNING_THRESHOLD_DBFS {
        MeterZone::Warning
    } else {
        MeterZone::Normal
    }
}

#[derive(Debug)]
struct AtomicChannelMeter {
    peak_bits: AtomicU32,
    rms_bits: AtomicU32,
    hold_bits: AtomicU32,
    clipped: AtomicBool,
}

impl Default for AtomicChannelMeter {
    fn default() -> Self {
        Self {
            peak_bits: AtomicU32::new(0.0_f32.to_bits()),
            rms_bits: AtomicU32::new(0.0_f32.to_bits()),
            hold_bits: AtomicU32::new(0.0_f32.to_bits()),
            clipped: AtomicBool::new(false),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ChannelBallistics {
    rms_sq: f32,
    peak_env: f32,
    hold_linear: f32,
    hold_samples_left: u32,
}

/// Zero-allocation, lock-free multi-channel meter bank (`1..=512` channels).
pub struct MeterBank {
    channels: usize,
    rms_alpha: f32,
    peak_decay_per_frame: f32,
    hold_decay_per_frame: f32,
    hold_duration_samples: u32,
    tap: AtomicU8,
    state: Vec<ChannelBallistics>,
    published: Vec<AtomicChannelMeter>,
}

impl MeterBank {
    /// Allocate a meter bank for `channels` channels at `sample_rate`.
    pub fn new(channels: usize, sample_rate: u32) -> Result<Self> {
        if channels == 0 || channels > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels,
                max: MAX_TRACKS,
            });
        }
        let sr = (sample_rate.max(1)) as f32;
        let rms_tau = DEFAULT_RMS_WINDOW_MS * 0.001;
        let rms_alpha = 1.0 - (-1.0 / (sr * rms_tau)).exp();
        // ~20 dB/sec smooth peak fallback (~0.999952 per sample at 48kHz)
        let peak_decay_per_frame = 10.0_f32.powf(-20.0 / (20.0 * sr));
        let hold_decay_per_frame = 10.0_f32.powf(-12.0 / (20.0 * sr));
        let hold_duration_samples = (sr * DEFAULT_PEAK_HOLD_SECS) as u32;

        let mut published = Vec::with_capacity(channels);
        for _ in 0..channels {
            published.push(AtomicChannelMeter::default());
        }

        Ok(Self {
            channels,
            rms_alpha,
            peak_decay_per_frame,
            hold_decay_per_frame,
            hold_duration_samples,
            tap: AtomicU8::new(MeterTap::PreFader as u8),
            state: vec![ChannelBallistics::default(); channels],
            published,
        })
    }

    /// Configured channel count.
    #[inline]
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Current meter tap (Q50).
    #[inline]
    pub fn tap(&self) -> MeterTap {
        if self.tap.load(Ordering::Relaxed) == MeterTap::PostFader as u8 {
            MeterTap::PostFader
        } else {
            MeterTap::PreFader
        }
    }

    /// Set global Pre-Fader / Post-Fader meter tap (Q50).
    #[inline]
    pub fn set_tap(&self, tap: MeterTap) {
        self.tap.store(tap as u8, Ordering::Relaxed);
    }

    /// Process an interleaved audio block on the RT thread (zero allocations, zero locks).
    #[inline]
    pub fn process_interleaved(&mut self, samples: &[f32], frames: usize) {
        let ch = self.channels;
        if ch == 0 || frames == 0 || samples.len() < frames * ch {
            return;
        }
        let rms_a = self.rms_alpha;
        let rms_one_minus = 1.0 - rms_a;
        let peak_decay = self.peak_decay_per_frame;
        let hold_decay = self.hold_decay_per_frame;
        let hold_dur = self.hold_duration_samples;

        for c in 0..ch {
            let st = &mut self.state[c];
            let mut block_clip = false;
            for f in 0..frames {
                let s = samples[f * ch + c];
                let abs_s = s.abs();
                if abs_s > CLIP_THRESHOLD_LINEAR {
                    block_clip = true;
                }
                st.rms_sq = rms_one_minus * st.rms_sq + rms_a * (s * s);
                if abs_s >= st.peak_env {
                    st.peak_env = abs_s;
                } else {
                    st.peak_env *= peak_decay;
                }
                if abs_s >= st.hold_linear {
                    st.hold_linear = abs_s;
                    st.hold_samples_left = hold_dur;
                } else if st.hold_samples_left > 0 {
                    st.hold_samples_left -= 1;
                } else {
                    st.hold_linear *= hold_decay;
                }
            }

            let pub_ch = &self.published[c];
            pub_ch
                .peak_bits
                .store(st.peak_env.to_bits(), Ordering::Relaxed);
            pub_ch
                .rms_bits
                .store(st.rms_sq.sqrt().to_bits(), Ordering::Relaxed);
            pub_ch
                .hold_bits
                .store(st.hold_linear.to_bits(), Ordering::Relaxed);
            if block_clip {
                pub_ch.clipped.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Read a lock-free snapshot for channel `ch` (`None` if out of range).
    #[inline]
    pub fn snapshot_channel(&self, ch: usize) -> Option<ChannelMeterSnapshot> {
        let m = self.published.get(ch)?;
        let peak = f32::from_bits(m.peak_bits.load(Ordering::Relaxed));
        let rms = f32::from_bits(m.rms_bits.load(Ordering::Relaxed));
        let hold = f32::from_bits(m.hold_bits.load(Ordering::Relaxed));
        let clipped = m.clipped.load(Ordering::Relaxed);
        let peak_dbfs = linear_to_dbfs(peak);
        let rms_dbfs = linear_to_dbfs(rms);
        let peak_hold_dbfs = linear_to_dbfs(hold);
        Some(ChannelMeterSnapshot {
            peak_dbfs,
            rms_dbfs,
            peak_hold_dbfs,
            clipped,
            scale_pos: broadcast_scale_norm(peak_dbfs),
            zone: meter_zone(peak_dbfs, clipped),
        })
    }

    /// Fill `out` with snapshots for `0..out.len().min(channels)`.
    pub fn snapshot_all_into(&self, out: &mut Vec<ChannelMeterSnapshot>) {
        out.clear();
        for c in 0..self.channels {
            if let Some(s) = self.snapshot_channel(c) {
                out.push(s);
            }
        }
    }

    /// Clear clip latch on a single channel (click / hotkey).
    #[inline]
    pub fn clear_clip(&self, ch: usize) {
        if let Some(m) = self.published.get(ch) {
            m.clipped.store(false, Ordering::Relaxed);
        }
    }

    /// Clear all clip latches (Q14: called automatically on every new `REC` start and on `Alt+C`).
    #[inline]
    pub fn clear_all_clips(&self) {
        for m in &self.published {
            m.clipped.store(false, Ordering::Relaxed);
        }
    }
}

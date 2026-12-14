//! Musical Beat/Bar Grid math and zero-allocation Tap Tempo (`docs/PLAYBACK_AND_TOOLKIT.md` §5).
//! Offline Auto-BPM and song-section detection live in [`crate::bpm_analysis`].

use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};

pub use crate::bpm_analysis::{detect_bpm, detect_song_sections, BpmEstimate};

/// Minimum allowed tempo (BPM).
pub const MIN_BPM: f64 = 40.0;
/// Maximum allowed tempo (BPM).
pub const MAX_BPM: f64 = 240.0;
/// Default grid tempo (BPM).
pub const DEFAULT_BPM: f64 = 120.0;
/// Timeout in seconds after which Tap Tempo resets its averaging window.
pub const TAP_TEMPO_TIMEOUT_SECS: f64 = 2.5;

/// 1-based musical Bar/Beat position derived from a [`BeatGrid`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BarBeatPosition {
    /// 1-based bar number (`Bar 1, 2, 3...`).
    pub bar: u32,
    /// 1-based beat within the bar (`1..=beats_per_bar`).
    pub beat: u8,
    /// Fractional progress within the current beat (`0.0..1.0`).
    pub beat_frac: f64,
    /// Zero-based global beat index relative to downbeat (`negative` if before downbeat).
    pub global_beat: i64,
}

/// Musical BPM & Downbeat Grid shared by Cue Markers, A–B Loops, Pre-Roll, Click, and Thumper.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BeatGrid {
    pub bpm: f64,
    pub beats_per_bar: u8,
    pub downbeat_offset_secs: f64,
    pub sample_rate: u32,
}

impl BeatGrid {
    /// Construct and validate a beat grid.
    pub fn new(
        bpm: f64,
        beats_per_bar: u8,
        downbeat_offset_secs: f64,
        sample_rate: u32,
    ) -> Result<Self> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        if !bpm.is_finite() || !(MIN_BPM..=MAX_BPM).contains(&bpm) {
            return Err(PlaybackError::InvalidBpm(bpm));
        }
        if beats_per_bar == 0 || beats_per_bar > 16 {
            return Err(PlaybackError::InvalidConfig(
                "beats_per_bar must be within 1..=16",
            ));
        }
        Ok(Self {
            bpm,
            beats_per_bar,
            downbeat_offset_secs: downbeat_offset_secs.max(0.0),
            sample_rate,
        })
    }

    /// Exact fractional samples per beat.
    #[inline]
    pub fn frames_per_beat(&self) -> f64 {
        (self.sample_rate as f64) * 60.0 / self.bpm
    }

    /// Exact fractional samples per bar.
    #[inline]
    pub fn frames_per_bar(&self) -> f64 {
        self.frames_per_beat() * (self.beats_per_bar as f64)
    }

    /// Downbeat offset expressed in fractional samples.
    #[inline]
    pub fn downbeat_offset_frames(&self) -> f64 {
        self.downbeat_offset_secs * (self.sample_rate as f64)
    }

    /// Compute 1-based Bar/Beat position at `frame`.
    #[inline]
    pub fn position_at_frame(&self, frame: f64) -> BarBeatPosition {
        let fpb = self.frames_per_beat();
        let rel = (frame - self.downbeat_offset_frames()) / fpb;
        let global_beat = rel.floor() as i64;
        let beat_frac = (rel - (global_beat as f64)).clamp(0.0, 0.999_999);
        let bpb = self.beats_per_bar as i64;
        let bar_idx = global_beat.div_euclid(bpb);
        let beat_idx = global_beat.rem_euclid(bpb) as u8;
        BarBeatPosition {
            bar: if bar_idx >= 0 {
                (bar_idx + 1) as u32
            } else {
                0
            },
            beat: beat_idx + 1,
            beat_frac,
            global_beat,
        }
    }

    /// Convert a 1-based `(bar, beat)` coordinate to a sample frame index.
    pub fn frame_for_bar_beat(&self, bar: u32, beat: u8) -> u64 {
        let b0 = bar.saturating_sub(1) as u64;
        let bt0 = beat
            .saturating_sub(1)
            .min(self.beats_per_bar.saturating_sub(1)) as u64;
        let total_beats = b0 * (self.beats_per_bar as u64) + bt0;
        let f = self.downbeat_offset_frames() + (total_beats as f64) * self.frames_per_beat();
        f.max(0.0).round() as u64
    }

    /// Snap `frame` to the nearest beat boundary.
    pub fn snap_to_beat(&self, frame: u64) -> u64 {
        let fpb = self.frames_per_beat();
        let off = self.downbeat_offset_frames();
        let beats = ((frame as f64 - off) / fpb).round().max(0.0);
        (off + beats * fpb).max(0.0).round() as u64
    }

    /// Snap `frame` to the nearest bar downbeat boundary.
    pub fn snap_to_bar(&self, frame: u64) -> u64 {
        let fpbar = self.frames_per_bar();
        let off = self.downbeat_offset_frames();
        let bars = ((frame as f64 - off) / fpbar).round().max(0.0);
        (off + bars * fpbar).max(0.0).round() as u64
    }

    /// Compute start frame `bars` before `target_frame` (e.g., 2-bar or 4-bar pre-roll).
    pub fn pre_roll_bars_from(&self, target_frame: u64, bars: u32) -> u64 {
        let delta = (self.frames_per_bar() * (bars as f64)).round() as u64;
        target_frame.saturating_sub(delta)
    }

    /// Nudge the downbeat offset by `delta_secs` (positive or negative, clamped >= 0).
    pub fn nudge_downbeat(&mut self, delta_secs: f64) {
        self.downbeat_offset_secs = (self.downbeat_offset_secs + delta_secs).max(0.0);
    }

    /// Align Bar 1 Beat 1 directly to `frame`.
    pub fn set_downbeat_frame(&mut self, frame: u64) {
        self.downbeat_offset_secs = (frame as f64) / (self.sample_rate as f64);
    }
}

/// Zero-allocation fixed-window Tap Tempo estimator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapTempo {
    taps: [f64; 8],
    count: usize,
    last_bpm: Option<f64>,
}

impl Default for TapTempo {
    fn default() -> Self {
        Self {
            taps: [0.0; 8],
            count: 0,
            last_bpm: None,
        }
    }
}

impl TapTempo {
    /// Reset accumulated tap history.
    pub fn reset(&mut self) {
        self.count = 0;
        self.last_bpm = None;
    }

    /// Record a tap at `timestamp_secs` and return the updated BPM once >= 2 taps exist.
    pub fn tap(&mut self, timestamp_secs: f64) -> Option<f64> {
        if !timestamp_secs.is_finite() {
            return self.last_bpm;
        }
        if self.count > 0 {
            let prev = self.taps[self.count - 1];
            if timestamp_secs <= prev || (timestamp_secs - prev) > TAP_TEMPO_TIMEOUT_SECS {
                self.count = 0;
            }
        }
        if self.count < self.taps.len() {
            self.taps[self.count] = timestamp_secs;
            self.count += 1;
        } else {
            self.taps.copy_within(1.., 0);
            self.taps[self.taps.len() - 1] = timestamp_secs;
        }

        if self.count < 2 {
            return None;
        }
        let span = self.taps[self.count - 1] - self.taps[0];
        let intervals = (self.count - 1) as f64;
        let avg_period = span / intervals;
        if avg_period <= 0.0 {
            return None;
        }
        let bpm = (60.0 / avg_period).clamp(MIN_BPM, MAX_BPM);
        self.last_bpm = Some(bpm);
        Some(bpm)
    }

    /// Most recently estimated BPM.
    pub fn current_bpm(&self) -> Option<f64> {
        self.last_bpm
    }
}

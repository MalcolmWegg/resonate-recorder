//! Take Review Player (Confidence Check) with waveform scrub, 512ch Mix/ISO soloing (Q11),
//! and a hard safety interlock that immediately yields if Record or Auto-Roll triggers
//! (`docs/PLAYBACK_AND_TOOLKIT.md` §1, `docs/MIXER_JUDGMENT.md` §6).

use std::path::Path;

use rr_bwf::{BwfMetadata, BwfReader};
use rr_core::{dbfs_to_linear, ChannelBitset, SoloMode, MAX_TRACKS};
use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};

/// Transport state of [`TakeReviewPlayer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TakePlayerState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// Summary metadata of the currently loaded take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadedTakeInfo {
    pub sample_rate: u32,
    pub channels: usize,
    pub total_frames: u64,
    pub duration_secs: f64,
    pub metadata: Option<BwfMetadata>,
}

/// Confidence-check multitrack BWF take player with hard Record/Auto-Roll interlock.
pub struct TakeReviewPlayer {
    state: TakePlayerState,
    record_interlock: bool,
    sample_rate: u32,
    channels: usize,
    total_frames: usize,
    pcm: Vec<f32>,
    metadata: Option<BwfMetadata>,
    cursor_frame: usize,
    solo_mode: SoloMode,
    solo_mask: ChannelBitset,
    mute_mask: ChannelBitset,
    channel_gains: Vec<f32>,
    channel_pans: Vec<f32>,
    /// Precomputed constant-power `gain * pan_l` / `gain * pan_r` (avoids `sqrt()` in RT loop).
    channel_gain_l: Vec<f32>,
    channel_gain_r: Vec<f32>,
    master_gain: f32,
}

impl Default for TakeReviewPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl TakeReviewPlayer {
    /// Create an empty Take Review Player (exclusive solo by default per Q11).
    pub fn new() -> Self {
        Self {
            state: TakePlayerState::Stopped,
            record_interlock: false,
            sample_rate: 48_000,
            channels: 0,
            total_frames: 0,
            pcm: Vec::new(),
            metadata: None,
            cursor_frame: 0,
            solo_mode: SoloMode::Exclusive,
            solo_mask: ChannelBitset::empty(),
            mute_mask: ChannelBitset::empty(),
            channel_gains: Vec::new(),
            channel_pans: Vec::new(),
            channel_gain_l: Vec::new(),
            channel_gain_r: Vec::new(),
            master_gain: 1.0,
        }
    }

    /// Load a Poly or Mono BWF WAV file from disk into memory for zero-alloc scrubbing & playback.
    pub fn load_bwf(&mut self, path: impl AsRef<Path>) -> Result<LoadedTakeInfo> {
        let mut reader = BwfReader::open(path)?;
        let meta = reader.metadata().clone();
        let channels = meta.format.channels as usize;
        if channels == 0 || channels > MAX_TRACKS {
            return Err(PlaybackError::InvalidChannelCount(channels));
        }
        let sample_rate = meta.format.sample_rate;
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        let total_frames = meta.frame_count as usize;
        let mut pcm = Vec::with_capacity(total_frames.saturating_mul(channels));
        while reader.read_frames_f32(8192, &mut pcm)? > 0 {}
        self.install_pcm(sample_rate, channels, pcm, Some(meta))
    }

    /// Load an in-memory interleaved PCM buffer directly.
    pub fn load_pcm(
        &mut self,
        sample_rate: u32,
        channels: usize,
        interleaved: Vec<f32>,
    ) -> Result<LoadedTakeInfo> {
        self.install_pcm(sample_rate, channels, interleaved, None)
    }

    fn install_pcm(
        &mut self,
        sample_rate: u32,
        channels: usize,
        pcm: Vec<f32>,
        metadata: Option<BwfMetadata>,
    ) -> Result<LoadedTakeInfo> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        if channels == 0 || channels > MAX_TRACKS {
            return Err(PlaybackError::InvalidChannelCount(channels));
        }
        let total_frames = pcm.len() / channels;
        self.state = TakePlayerState::Stopped;
        self.sample_rate = sample_rate;
        self.channels = channels;
        self.total_frames = total_frames;
        self.pcm = pcm;
        self.metadata = metadata.clone();
        self.cursor_frame = 0;
        self.solo_mask = ChannelBitset::empty();
        self.mute_mask = ChannelBitset::empty();
        self.channel_gains = vec![1.0; channels];
        self.channel_pans = (0..channels)
            .map(|ch| {
                if channels >= 2 && ch == 0 {
                    -1.0
                } else if channels >= 2 && ch == 1 {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        self.channel_gain_l = vec![0.0; channels];
        self.channel_gain_r = vec![0.0; channels];
        for ch in 0..channels {
            self.recompute_channel_lr(ch);
        }

        Ok(LoadedTakeInfo {
            sample_rate,
            channels,
            total_frames: total_frames as u64,
            duration_secs: total_frames as f64 / sample_rate as f64,
            metadata,
        })
    }

    #[inline]
    fn recompute_channel_lr(&mut self, ch: usize) {
        let g = self.channel_gains[ch];
        let pan = self.channel_pans[ch];
        self.channel_gain_l[ch] = g * ((1.0 - pan) * 0.5).sqrt();
        self.channel_gain_r[ch] = g * ((1.0 + pan) * 0.5).sqrt();
    }

    /// Hard Interlock hook: immediately aborts playback whenever Record or Auto-Roll activates.
    #[inline]
    pub fn set_record_interlock(&mut self, active: bool) {
        self.record_interlock = active;
        if active {
            self.state = TakePlayerState::Stopped;
        }
    }

    /// Returns `true` when Record/Auto-Roll interlock is blocking Take Review playback.
    #[inline]
    pub fn is_record_interlock_active(&self) -> bool {
        self.record_interlock
    }

    /// Current transport state.
    #[inline]
    pub fn state(&self) -> TakePlayerState {
        self.state
    }

    /// Start or resume playback (refuses with `RecordInterlockActive` if recording/auto-rolling).
    pub fn play(&mut self) -> Result<()> {
        if self.record_interlock {
            self.state = TakePlayerState::Stopped;
            return Err(PlaybackError::RecordInterlockActive);
        }
        if self.channels == 0 || self.total_frames == 0 {
            return Err(PlaybackError::NoAudioLoaded);
        }
        if self.cursor_frame >= self.total_frames {
            self.cursor_frame = 0;
        }
        self.state = TakePlayerState::Playing;
        Ok(())
    }

    /// Pause playback while keeping the current scrub cursor.
    #[inline]
    pub fn pause(&mut self) {
        if self.state == TakePlayerState::Playing {
            self.state = TakePlayerState::Paused;
        }
    }

    /// Stop playback and rewind cursor to frame 0.
    #[inline]
    pub fn stop(&mut self) {
        self.state = TakePlayerState::Stopped;
        self.cursor_frame = 0;
    }

    /// Scrub directly to `frame` (clamped to `0..=total_frames`).
    #[inline]
    pub fn seek_frame(&mut self, frame: u64) {
        self.cursor_frame = (frame as usize).min(self.total_frames);
    }

    /// Scrub to a position in seconds.
    #[inline]
    pub fn seek_secs(&mut self, secs: f64) {
        let frame = (secs.max(0.0) * self.sample_rate as f64).round() as u64;
        self.seek_frame(frame);
    }

    /// Current cursor position in sample frames.
    #[inline]
    pub fn cursor_frame(&self) -> u64 {
        self.cursor_frame as u64
    }

    /// Current cursor position in seconds.
    #[inline]
    pub fn cursor_secs(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.cursor_frame as f64 / self.sample_rate as f64
        }
    }

    /// Set Exclusive (default, Q11) vs. Additive solo behavior.
    #[inline]
    pub fn set_solo_mode(&mut self, mode: SoloMode) {
        self.solo_mode = mode;
    }

    /// Toggle solo on channel `ch` (0-based), honoring [`SoloMode`].
    pub fn toggle_solo(&mut self, ch: usize) -> Result<()> {
        if ch >= self.channels {
            return Err(PlaybackError::ChannelOutOfRange {
                channel: ch,
                total: self.channels,
            });
        }
        let was_solo = self.solo_mask.contains(ch);
        if self.solo_mode == SoloMode::Exclusive {
            self.solo_mask = ChannelBitset::empty();
            if !was_solo {
                self.solo_mask.set(ch);
            }
        } else {
            self.solo_mask.set_value(ch, !was_solo);
        }
        Ok(())
    }

    /// Clear all soloed channels (Q11 1-tap `CLEAR SOLOS`).
    #[inline]
    pub fn clear_solos(&mut self) {
        self.solo_mask = ChannelBitset::empty();
    }

    /// Set mute state for channel `ch`.
    pub fn set_mute(&mut self, ch: usize, muted: bool) -> Result<()> {
        if ch >= self.channels {
            return Err(PlaybackError::ChannelOutOfRange {
                channel: ch,
                total: self.channels,
            });
        }
        self.mute_mask.set_value(ch, muted);
        Ok(())
    }

    /// Set per-channel playback trim in dB.
    pub fn set_channel_gain_db(&mut self, ch: usize, gain_db: f32) -> Result<()> {
        if ch >= self.channels {
            return Err(PlaybackError::ChannelOutOfRange {
                channel: ch,
                total: self.channels,
            });
        }
        self.channel_gains[ch] = dbfs_to_linear(gain_db.clamp(-60.0, 18.0));
        self.recompute_channel_lr(ch);
        Ok(())
    }

    /// Set per-channel stereo pan (`-1.0` = hard L, `0.0` = center, `+1.0` = hard R).
    pub fn set_channel_pan(&mut self, ch: usize, pan: f32) -> Result<()> {
        if ch >= self.channels {
            return Err(PlaybackError::ChannelOutOfRange {
                channel: ch,
                total: self.channels,
            });
        }
        self.channel_pans[ch] = pan.clamp(-1.0, 1.0);
        self.recompute_channel_lr(ch);
        Ok(())
    }

    /// Set master review output gain in dB.
    #[inline]
    pub fn set_master_gain_db(&mut self, gain_db: f32) {
        self.master_gain = dbfs_to_linear(gain_db.clamp(-60.0, 12.0));
    }

    /// Zero-allocation stereo confidence-check render (precomputed L/R gains, zero `sqrt()` in
    /// hot loop). Immediately zeroes output if Record/Auto-Roll interlock is asserted.
    pub fn render_stereo(&mut self, out_l: &mut [f32], out_r: &mut [f32]) -> usize {
        let frames = out_l.len().min(out_r.len());
        out_l[..frames].fill(0.0);
        out_r[..frames].fill(0.0);
        if self.record_interlock {
            self.state = TakePlayerState::Stopped;
            return 0;
        }
        if self.state != TakePlayerState::Playing || self.channels == 0 {
            return 0;
        }

        let any_solo = self.solo_mask.any();
        let mut rendered = 0usize;
        for i in 0..frames {
            if self.cursor_frame >= self.total_frames {
                self.state = TakePlayerState::Stopped;
                break;
            }
            let base = self.cursor_frame * self.channels;
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            for ch in 0..self.channels {
                let audible = if any_solo {
                    self.solo_mask.contains(ch)
                } else {
                    !self.mute_mask.contains(ch)
                };
                if !audible {
                    continue;
                }
                let s = self.pcm.get(base + ch).copied().unwrap_or(0.0);
                sum_l += s * self.channel_gain_l[ch];
                sum_r += s * self.channel_gain_r[ch];
            }
            out_l[i] = (sum_l * self.master_gain).clamp(-1.0, 1.0);
            out_r[i] = (sum_r * self.master_gain).clamp(-1.0, 1.0);
            self.cursor_frame += 1;
            rendered += 1;
        }
        rendered
    }

    /// Generate downsampled `(min, max)` waveform peak pairs across `buckets` for UI scrub bar.
    pub fn compute_waveform_peaks(
        &self,
        channel: usize,
        buckets: usize,
    ) -> Result<Vec<(f32, f32)>> {
        if self.channels == 0 || self.total_frames == 0 {
            return Err(PlaybackError::NoAudioLoaded);
        }
        if channel >= self.channels {
            return Err(PlaybackError::ChannelOutOfRange {
                channel,
                total: self.channels,
            });
        }
        let buckets = buckets.max(1);
        let mut peaks = Vec::with_capacity(buckets);
        for b in 0..buckets {
            let f0 = (b * self.total_frames) / buckets;
            let f1 = (((b + 1) * self.total_frames) / buckets)
                .max(f0 + 1)
                .min(self.total_frames);
            let mut mn = 0.0f32;
            let mut mx = 0.0f32;
            for f in f0..f1 {
                let s = self
                    .pcm
                    .get(f * self.channels + channel)
                    .copied()
                    .unwrap_or(0.0);
                mn = mn.min(s);
                mx = mx.max(s);
            }
            peaks.push((mn, mx));
        }
        Ok(peaks)
    }
}

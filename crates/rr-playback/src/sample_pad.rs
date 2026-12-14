//! Instant one-tap WAV Cue Sample Pad grid with per-pad fade-in/out, loop toggle, solo,
//! color coding, and zero-allocation stereo rendering (`docs/PLAYBACK_AND_TOOLKIT.md` §3).

use std::path::Path;

use rr_bwf::BwfReader;
use rr_core::dbfs_to_linear;
use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};
use crate::markers::{evaluate_fade_curve, FadeConfig};

/// Default number of pads in a 4x4 on-set Sample Pad grid.
pub const DEFAULT_PAD_COUNT: usize = 16;
/// Maximum supported pads in one Sample Pad bank.
pub const MAX_PAD_COUNT: usize = 32;

/// Serializable configuration metadata for a single Sample Pad slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SamplePadSlotConfig {
    pub name: String,
    pub color: String,
    pub gain_db: f32,
    pub fade: FadeConfig,
    pub loop_enabled: bool,
    pub solo: bool,
}

impl Default for SamplePadSlotConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            color: "#38BDF8".to_string(),
            gain_db: 0.0,
            fade: FadeConfig {
                fade_in_ms: 5.0,
                fade_out_ms: 15.0,
                ..FadeConfig::default()
            },
            loop_enabled: false,
            solo: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PadVoiceState {
    Idle,
    Playing,
    FadingOut,
}

#[derive(Debug, Clone)]
struct SamplePadSlot {
    config: SamplePadSlotConfig,
    pcm: Vec<f32>,
    channels: usize,
    total_frames: usize,
    state: PadVoiceState,
    cursor: usize,
    fade_pos: usize,
    fade_len: usize,
    gain_linear: f32,
}

impl SamplePadSlot {
    fn empty() -> Self {
        Self {
            config: SamplePadSlotConfig::default(),
            pcm: Vec::new(),
            channels: 0,
            total_frames: 0,
            state: PadVoiceState::Idle,
            cursor: 0,
            fade_pos: 0,
            fade_len: 0,
            gain_linear: 1.0,
        }
    }
}

/// Polyphonic instant-trigger WAV Cue Sample Pad bank.
pub struct SamplePadBank {
    sample_rate: u32,
    slots: Vec<SamplePadSlot>,
}

impl SamplePadBank {
    /// Create a Sample Pad bank with `pad_count` slots (`1..=32`).
    pub fn new(sample_rate: u32, pad_count: usize) -> Result<Self> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        if pad_count == 0 || pad_count > MAX_PAD_COUNT {
            return Err(PlaybackError::InvalidConfig(
                "pad_count must be within 1..=32",
            ));
        }
        Ok(Self {
            sample_rate,
            slots: (0..pad_count).map(|_| SamplePadSlot::empty()).collect(),
        })
    }

    /// Number of pad slots in the bank.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` if the bank has zero slots.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Load a WAV/BWF cue from disk into `pad_idx`.
    pub fn load_wav(
        &mut self,
        pad_idx: usize,
        path: impl AsRef<Path>,
        config: SamplePadSlotConfig,
    ) -> Result<()> {
        let mut reader = BwfReader::open(path)?;
        let meta = reader.metadata().clone();
        let channels = meta.format.channels as usize;
        if channels == 0 {
            return Err(PlaybackError::InvalidChannelCount(channels));
        }
        let mut pcm = Vec::with_capacity((meta.frame_count as usize).saturating_mul(channels));
        while reader.read_frames_f32(4096, &mut pcm)? > 0 {}
        self.load_pcm(pad_idx, channels, pcm, config)
    }

    /// Load an in-memory PCM buffer into `pad_idx`.
    pub fn load_pcm(
        &mut self,
        pad_idx: usize,
        channels: usize,
        pcm: Vec<f32>,
        config: SamplePadSlotConfig,
    ) -> Result<()> {
        let max = self.slots.len();
        let slot = self
            .slots
            .get_mut(pad_idx)
            .ok_or(PlaybackError::PadOutOfRange { pad: pad_idx, max })?;
        if channels == 0 {
            return Err(PlaybackError::InvalidChannelCount(channels));
        }
        slot.total_frames = pcm.len() / channels;
        slot.channels = channels;
        slot.pcm = pcm;
        slot.gain_linear = dbfs_to_linear(config.gain_db.clamp(-60.0, 12.0));
        slot.config = config;
        slot.state = PadVoiceState::Idle;
        slot.cursor = 0;
        Ok(())
    }

    /// Trigger a pad from the beginning with its configured fade-in.
    pub fn trigger(&mut self, pad_idx: usize) -> Result<()> {
        let max = self.slots.len();
        let slot = self
            .slots
            .get_mut(pad_idx)
            .ok_or(PlaybackError::PadOutOfRange { pad: pad_idx, max })?;
        if slot.total_frames == 0 {
            return Err(PlaybackError::NoAudioLoaded);
        }
        slot.cursor = 0;
        slot.fade_pos = 0;
        slot.fade_len = ((slot.config.fade.fade_in_ms as f64 * 0.001) * self.sample_rate as f64)
            .round() as usize;
        slot.state = PadVoiceState::Playing;
        Ok(())
    }

    /// Stop a playing pad using its configured fade-out curve.
    pub fn stop_pad(&mut self, pad_idx: usize) -> Result<()> {
        let max = self.slots.len();
        let slot = self
            .slots
            .get_mut(pad_idx)
            .ok_or(PlaybackError::PadOutOfRange { pad: pad_idx, max })?;
        if slot.state == PadVoiceState::Playing {
            slot.fade_len = ((slot.config.fade.fade_out_ms as f64 * 0.001)
                * self.sample_rate as f64)
                .round()
                .max(1.0) as usize;
            slot.fade_pos = 0;
            slot.state = PadVoiceState::FadingOut;
        }
        Ok(())
    }

    /// Toggle solo on a pad slot.
    pub fn toggle_solo(&mut self, pad_idx: usize) -> Result<bool> {
        let max = self.slots.len();
        let slot = self
            .slots
            .get_mut(pad_idx)
            .ok_or(PlaybackError::PadOutOfRange { pad: pad_idx, max })?;
        slot.config.solo = !slot.config.solo;
        Ok(slot.config.solo)
    }

    /// Toggle looping on a pad slot.
    pub fn set_loop(&mut self, pad_idx: usize, enabled: bool) -> Result<()> {
        let max = self.slots.len();
        let slot = self
            .slots
            .get_mut(pad_idx)
            .ok_or(PlaybackError::PadOutOfRange { pad: pad_idx, max })?;
        slot.config.loop_enabled = enabled;
        Ok(())
    }

    /// Fade out all active pads gracefully.
    pub fn stop_all(&mut self) {
        let sr = self.sample_rate as f64;
        for slot in &mut self.slots {
            if slot.state == PadVoiceState::Playing {
                slot.fade_len = ((slot.config.fade.fade_out_ms as f64 * 0.001) * sr)
                    .round()
                    .max(1.0) as usize;
                slot.fade_pos = 0;
                slot.state = PadVoiceState::FadingOut;
            }
        }
    }

    /// Hard-mute all pads immediately (Panic Cut).
    #[inline]
    pub fn panic_mute_all(&mut self) {
        for slot in &mut self.slots {
            slot.state = PadVoiceState::Idle;
            slot.cursor = 0;
        }
    }

    /// Returns `true` if `pad_idx` is currently producing audio.
    pub fn is_pad_active(&self, pad_idx: usize) -> bool {
        self.slots
            .get(pad_idx)
            .is_some_and(|s| s.state != PadVoiceState::Idle)
    }

    /// Inspect pad metadata config.
    pub fn slot_config(&self, pad_idx: usize) -> Option<&SamplePadSlotConfig> {
        self.slots.get(pad_idx).map(|s| &s.config)
    }

    /// Zero-allocation polyphonic stereo mix of all active pads.
    pub fn render_stereo(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let frames = out_l.len().min(out_r.len());
        out_l[..frames].fill(0.0);
        out_r[..frames].fill(0.0);
        let any_solo = self.slots.iter().any(|s| s.config.solo);

        for slot in &mut self.slots {
            if slot.state == PadVoiceState::Idle || slot.total_frames == 0 || slot.channels == 0 {
                continue;
            }
            let audible = !any_solo || slot.config.solo;
            for i in 0..frames {
                if slot.cursor >= slot.total_frames {
                    if slot.config.loop_enabled && slot.state == PadVoiceState::Playing {
                        slot.cursor = 0;
                    } else {
                        slot.state = PadVoiceState::Idle;
                        break;
                    }
                }
                let env = match slot.state {
                    PadVoiceState::Playing => {
                        if slot.fade_len == 0 || slot.fade_pos >= slot.fade_len {
                            1.0
                        } else {
                            let t = (slot.fade_pos as f32) / (slot.fade_len as f32);
                            slot.fade_pos += 1;
                            evaluate_fade_curve(slot.config.fade.curve, t)
                        }
                    }
                    PadVoiceState::FadingOut => {
                        if slot.fade_pos >= slot.fade_len {
                            slot.state = PadVoiceState::Idle;
                            break;
                        }
                        let t = 1.0 - (slot.fade_pos as f32) / (slot.fade_len as f32);
                        slot.fade_pos += 1;
                        evaluate_fade_curve(slot.config.fade.curve, t)
                    }
                    PadVoiceState::Idle => break,
                };
                if audible {
                    let base = slot.cursor * slot.channels;
                    let l = slot.pcm.get(base).copied().unwrap_or(0.0);
                    let r = if slot.channels >= 2 {
                        slot.pcm.get(base + 1).copied().unwrap_or(l)
                    } else {
                        l
                    };
                    let g = env * slot.gain_linear;
                    out_l[i] = (out_l[i] + l * g).clamp(-1.0, 1.0);
                    out_r[i] = (out_r[i] + r * g).clamp(-1.0, 1.0);
                }
                slot.cursor += 1;
            }
        }
    }
}

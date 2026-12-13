//! Arbitrary 512-channel Input -> Track Patchbay, contiguous armed Poly WAV packing,
//! LTC input channel safety exclusion (`docs/MIXER_JUDGMENT.md` §4 & §7), and Diagonal Quick-Patch.

use serde::{Deserialize, Serialize};

use crate::asrc::ClockSyncState;
use crate::bitset::{ChannelBitset, MAX_TRACKS};
use crate::error::{CoreError, Result};

/// Role of a logical recording track (`MIX` vs `ISO`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrackRole {
    Mix,
    #[default]
    Iso,
}

/// Visual color group for high-stress 64+ channel scanning (`MIXER_JUDGMENT.md` §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrackColorGroup {
    MixGold,
    BoomGreen,
    #[default]
    LavCyan,
    PlantPurple,
    AuxSlate,
}

/// Logical recording track definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackSlot {
    /// 1-based logical track index (`1..=512`).
    pub track_number: u16,
    /// Optional 0-based physical/virtual input channel patched into this track.
    pub input_channel: Option<usize>,
    /// Human-readable actor/track label (e.g., `"Mix L"`, `"Boom 1"`, `"Lav Sarah"`).
    pub name: String,
    pub role: TrackRole,
    pub color: TrackColorGroup,
    pub armed: bool,
    /// Q12 Stereo link flag (when set on track `i`, links with `i + 1`).
    pub stereo_linked_next: bool,
}

/// Contiguous packed mapping for Polyphonic WAV recording (`MIXER_JUDGMENT.md` §7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmedTrackEntry {
    /// 0-based logical track slot index.
    pub logical_track_index: usize,
    /// 1-based track number for iXML `CHANNEL_INDEX`.
    pub channel_index: u16,
    /// 1-based contiguous packed position for iXML `INTERLEAVE_INDEX`.
    pub interleave_index: u16,
    /// 0-based physical input channel feeding this packed slot.
    pub input_channel: usize,
    pub name: String,
    pub role: TrackRole,
}

/// Immutable compiled layout snapshot used on the RT/storage boundary to pack armed tracks
/// contiguously with zero allocations.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ArmedLayout {
    pub entries: Vec<ArmedTrackEntry>,
    pub ltc_input_channel: Option<usize>,
    pub allow_record_ltc_aux: bool,
}

impl ArmedLayout {
    /// Number of contiguous channels in the recorded Poly WAV.
    #[inline]
    pub fn armed_count(&self) -> usize {
        self.entries.len()
    }

    /// Pack one interleaved multi-channel input block into contiguous armed Poly WAV frames.
    ///
    /// Zero allocations. Returns number of frames packed.
    #[inline]
    pub fn pack_interleaved(
        &self,
        raw_input: &[f32],
        input_channels: usize,
        packed_out: &mut [f32],
    ) -> usize {
        let out_ch = self.entries.len();
        if out_ch == 0 || input_channels == 0 {
            return 0;
        }
        let frames = (raw_input.len() / input_channels).min(packed_out.len() / out_ch);
        for f in 0..frames {
            let in_base = f * input_channels;
            let out_base = f * out_ch;
            for (slot_idx, entry) in self.entries.iter().enumerate() {
                let sample = if entry.input_channel < input_channels {
                    raw_input[in_base + entry.input_channel]
                } else {
                    0.0
                };
                packed_out[out_base + slot_idx] = sample;
            }
        }
        frames
    }
}

/// Secondary/aggregate capture device clock metadata (`AUDIO_PIPELINE.md` §6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateDeviceSlot {
    pub device_id: String,
    pub name: String,
    pub input_offset: usize,
    pub channel_count: usize,
    pub clock_sync: ClockSyncState,
}

/// Arbitrary Input -> Logical Track Patchbay supporting up to 512 tracks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Patchbay {
    tracks: Vec<TrackSlot>,
    ltc_input_channel: Option<usize>,
    /// Explicit override allowing the LTC input channel to be recorded as an Aux track.
    allow_record_ltc_aux: bool,
    devices: Vec<AggregateDeviceSlot>,
}

impl Patchbay {
    /// Create a patchbay with `track_count` (`1..=512`) tracks pre-patched 1:1 diagonally.
    pub fn new(track_count: usize) -> Result<Self> {
        if track_count == 0 || track_count > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels: track_count,
                max: MAX_TRACKS,
            });
        }
        let mut tracks = Vec::with_capacity(track_count);
        for i in 0..track_count {
            let is_mix = i < 2;
            tracks.push(TrackSlot {
                track_number: (i + 1) as u16,
                input_channel: Some(i),
                name: if i == 0 {
                    "Mix L".to_string()
                } else if i == 1 {
                    "Mix R".to_string()
                } else {
                    format!("Track {}", i + 1)
                },
                role: if is_mix {
                    TrackRole::Mix
                } else {
                    TrackRole::Iso
                },
                color: if is_mix {
                    TrackColorGroup::MixGold
                } else {
                    TrackColorGroup::LavCyan
                },
                armed: true,
                stereo_linked_next: false,
            });
        }
        Ok(Self {
            tracks,
            ltc_input_channel: None,
            allow_record_ltc_aux: false,
            devices: Vec::new(),
        })
    }

    /// Number of configured logical tracks.
    #[inline]
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    /// Access all track definitions.
    pub fn tracks(&self) -> &[TrackSlot] {
        &self.tracks
    }

    /// Patch physical `input_ch` into `logical_track` (`0`-based).
    pub fn set_patch(&mut self, logical_track: usize, input_ch: Option<usize>) -> Result<()> {
        let limit = self.tracks.len();
        let slot = self
            .tracks
            .get_mut(logical_track)
            .ok_or(CoreError::IndexOutOfBounds {
                index: logical_track,
                limit,
            })?;
        slot.input_channel = input_ch;
        Ok(())
    }

    /// WildTrax-parity Diagonal Quick-Patch (`Alt+Click`): patches `start_in + k -> start_track + k`.
    pub fn diagonal_quick_patch(
        &mut self,
        start_track: usize,
        start_input: usize,
        count: usize,
    ) -> Result<()> {
        if start_track >= self.tracks.len() {
            return Err(CoreError::IndexOutOfBounds {
                index: start_track,
                limit: self.tracks.len(),
            });
        }
        let n = count.min(self.tracks.len() - start_track);
        for k in 0..n {
            self.tracks[start_track + k].input_channel = Some(start_input + k);
        }
        Ok(())
    }

    /// Arm or disarm a track (honoring Q12 stereo link when linked with its partner).
    pub fn set_armed(&mut self, track_idx: usize, armed: bool) -> Result<()> {
        if track_idx >= self.tracks.len() {
            return Err(CoreError::IndexOutOfBounds {
                index: track_idx,
                limit: self.tracks.len(),
            });
        }
        self.tracks[track_idx].armed = armed;
        if self.tracks[track_idx].stereo_linked_next && track_idx + 1 < self.tracks.len() {
            self.tracks[track_idx + 1].armed = armed;
        } else if track_idx > 0 && self.tracks[track_idx - 1].stereo_linked_next {
            self.tracks[track_idx - 1].armed = armed;
        }
        Ok(())
    }

    /// Link or unlink adjacent stereo pair `(track_idx, track_idx + 1)` (Q12).
    pub fn set_stereo_link(&mut self, track_idx: usize, linked: bool) -> Result<()> {
        if track_idx + 1 >= self.tracks.len() {
            return Err(CoreError::IndexOutOfBounds {
                index: track_idx + 1,
                limit: self.tracks.len(),
            });
        }
        self.tracks[track_idx].stereo_linked_next = linked;
        if linked {
            let armed = self.tracks[track_idx].armed;
            self.tracks[track_idx + 1].armed = armed;
        }
        Ok(())
    }

    /// Assign an input channel as the SMPTE LTC timecode source (`MIXER_JUDGMENT.md` §4).
    ///
    /// By default, this input channel is automatically excluded from recording and muted
    /// in the headphone monitor unless `set_allow_record_ltc_aux(true)` is explicitly set.
    pub fn set_ltc_input_channel(&mut self, input_channel: Option<usize>) {
        self.ltc_input_channel = input_channel;
    }

    /// Current assigned LTC input channel.
    #[inline]
    pub fn ltc_input_channel(&self) -> Option<usize> {
        self.ltc_input_channel
    }

    /// Explicit override to allow recording the LTC channel as an Aux track.
    pub fn set_allow_record_ltc_aux(&mut self, allow: bool) {
        self.allow_record_ltc_aux = allow;
    }

    /// Returns `true` if `input_channel` must be muted from headphone monitoring (LTC safety).
    #[inline]
    pub fn is_input_ltc_muted(&self, input_channel: usize) -> bool {
        self.ltc_input_channel == Some(input_channel)
    }

    /// Compute the bitset of effectively armed logical tracks.
    pub fn armed_bitset(&self) -> ChannelBitset {
        let mut bs = ChannelBitset::empty();
        for entry in self.compile_armed_layout().entries {
            bs.set(entry.logical_track_index);
        }
        bs
    }

    /// Compile the contiguous armed Poly WAV layout (`MIXER_JUDGMENT.md` §4 & §7).
    pub fn compile_armed_layout(&self) -> ArmedLayout {
        let mut entries = Vec::new();
        let mut interleave_idx: u16 = 1;
        for (idx, track) in self.tracks.iter().enumerate() {
            if !track.armed {
                continue;
            }
            let Some(in_ch) = track.input_channel else {
                continue;
            };
            if self.ltc_input_channel == Some(in_ch) && !self.allow_record_ltc_aux {
                continue;
            }
            entries.push(ArmedTrackEntry {
                logical_track_index: idx,
                channel_index: track.track_number,
                interleave_index: interleave_idx,
                input_channel: in_ch,
                name: track.name.clone(),
                role: track.role,
            });
            interleave_idx = interleave_idx.saturating_add(1);
        }
        ArmedLayout {
            entries,
            ltc_input_channel: self.ltc_input_channel,
            allow_record_ltc_aux: self.allow_record_ltc_aux,
        }
    }

    /// Register a secondary/aggregate device for clock-sync telemetry.
    pub fn register_device(&mut self, device: AggregateDeviceSlot) {
        self.devices.push(device);
    }

    /// List registered aggregate devices and their clock-sync status.
    pub fn devices(&self) -> &[AggregateDeviceSlot] {
        &self.devices
    }

    /// Q42 Dante Name Sync: fill empty/default (`Track N`) labels unless `overwrite_all` is true.
    pub fn sync_external_names(&mut self, names: &[(usize, String)], overwrite_all: bool) {
        for (idx, new_name) in names {
            if new_name.trim().is_empty() {
                continue;
            }
            if let Some(slot) = self.tracks.get_mut(*idx) {
                let is_default = slot.name.trim().is_empty()
                    || slot.name == format!("Track {}", slot.track_number);
                if overwrite_all || is_default {
                    slot.name = new_name.clone();
                }
            }
        }
    }
}

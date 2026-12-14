//! Named cue markers, A–B loop regions, fade curves, and offline word-jump transcript index
//! (`docs/PLAYBACK_AND_TOOLKIT.md` §3 & §5).

use std::f32::consts::FRAC_PI_2;

use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};

/// Configurable fade-in / fade-out shaping curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FadeCurve {
    Linear,
    #[default]
    EqualPower,
    SCurve,
}

/// Evaluate a fade gain in `0.0..=1.0` for normalized progress `t in 0.0..=1.0`.
#[inline]
pub fn evaluate_fade_curve(curve: FadeCurve, t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    match curve {
        FadeCurve::Linear => x,
        FadeCurve::EqualPower => (x * FRAC_PI_2).sin(),
        FadeCurve::SCurve => x * x * (3.0 - 2.0 * x),
    }
}

/// Fade-in / fade-out envelope parameters for show playback or sample pads.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FadeConfig {
    pub fade_in_ms: f32,
    pub fade_out_ms: f32,
    pub curve: FadeCurve,
}

impl Default for FadeConfig {
    fn default() -> Self {
        Self {
            fade_in_ms: 15.0,
            fade_out_ms: 25.0,
            curve: FadeCurve::EqualPower,
        }
    }
}

/// Named playback cue marker (`Intro`, `Verse 1`, `Chorus`, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CueMarker {
    pub id: String,
    pub name: String,
    pub frame: u64,
    pub color: String,
    pub hotkey: Option<String>,
    pub auto_detected: bool,
}

impl CueMarker {
    /// Construct a user-created cue marker.
    pub fn new(id: impl Into<String>, name: impl Into<String>, frame: u64) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            frame,
            color: "#38BDF8".to_string(),
            hotkey: None,
            auto_detected: false,
        }
    }
}

/// Seamless A–B loop region with configurable de-click crossfade length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbLoop {
    pub start_frame: u64,
    pub end_frame: u64,
    pub enabled: bool,
    pub crossfade_samples: usize,
}

impl Default for AbLoop {
    fn default() -> Self {
        Self {
            start_frame: 0,
            end_frame: 0,
            enabled: false,
            crossfade_samples: 256,
        }
    }
}

impl AbLoop {
    /// Construct and validate a new A–B loop region.
    pub fn new(start_frame: u64, end_frame: u64, crossfade_samples: usize) -> Result<Self> {
        if start_frame >= end_frame {
            return Err(PlaybackError::InvalidLoopRegion {
                start_frame,
                end_frame,
            });
        }
        Ok(Self {
            start_frame,
            end_frame,
            enabled: true,
            crossfade_samples,
        })
    }

    /// Validate that `start_frame < end_frame` when enabled.
    pub fn validate(&self) -> Result<()> {
        if self.enabled && self.start_frame >= self.end_frame {
            return Err(PlaybackError::InvalidLoopRegion {
                start_frame: self.start_frame,
                end_frame: self.end_frame,
            });
        }
        Ok(())
    }

    /// Length of the loop region in frames.
    #[inline]
    pub fn len_frames(&self) -> u64 {
        self.end_frame.saturating_sub(self.start_frame)
    }
}

/// Ordered bank of cue markers for a loaded song or playback session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkerBank {
    markers: Vec<CueMarker>,
}

impl MarkerBank {
    /// Insert or replace a cue marker and keep the bank sorted chronologically.
    pub fn upsert(&mut self, marker: CueMarker) {
        if let Some(existing) = self.markers.iter_mut().find(|m| m.id == marker.id) {
            *existing = marker;
        } else {
            self.markers.push(marker);
        }
        self.markers.sort_by_key(|m| m.frame);
    }

    /// Remove a cue marker by ID.
    pub fn remove(&mut self, id: &str) -> Result<CueMarker> {
        let idx = self
            .markers
            .iter()
            .position(|m| m.id == id)
            .ok_or_else(|| PlaybackError::MarkerNotFound(id.to_string()))?;
        Ok(self.markers.remove(idx))
    }

    /// Rename an existing cue marker.
    pub fn rename(&mut self, id: &str, new_name: impl Into<String>) -> Result<()> {
        let marker = self
            .markers
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| PlaybackError::MarkerNotFound(id.to_string()))?;
        marker.name = new_name.into();
        Ok(())
    }

    /// Borrow all cue markers in chronological order.
    pub fn markers(&self) -> &[CueMarker] {
        &self.markers
    }

    /// Look up a marker by ID.
    pub fn get(&self, id: &str) -> Option<&CueMarker> {
        self.markers.iter().find(|m| m.id == id)
    }

    /// Look up a marker bound to a keyboard/MIDI/Stream Deck hotkey label.
    pub fn find_by_hotkey(&self, hotkey: &str) -> Option<&CueMarker> {
        self.markers.iter().find(|m| {
            m.hotkey
                .as_deref()
                .is_some_and(|h| h.eq_ignore_ascii_case(hotkey))
        })
    }

    /// Return the next marker strictly after `frame`.
    pub fn next_after(&self, frame: u64) -> Option<&CueMarker> {
        self.markers.iter().find(|m| m.frame > frame)
    }

    /// Return the previous marker strictly before `frame`.
    pub fn prev_before(&self, frame: u64) -> Option<&CueMarker> {
        self.markers.iter().rev().find(|m| m.frame < frame)
    }

    /// Compute the pre-rolled start frame for jumping to `id`.
    pub fn jump_frame_with_preroll(&self, id: &str, pre_roll_frames: u64) -> Result<u64> {
        let marker = self
            .get(id)
            .ok_or_else(|| PlaybackError::MarkerNotFound(id.to_string()))?;
        Ok(marker.frame.saturating_sub(pre_roll_frames))
    }
}

/// Word-level lyric/dialogue timestamp produced by offline background transcription (Whisper).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordTimestamp {
    pub word: String,
    pub start_frame: u64,
    pub end_frame: u64,
    pub confidence: f32,
}

/// Offline searchable word-jump index (`docs/PLAYBACK_AND_TOOLKIT.md` §5).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WordJumpIndex {
    words: Vec<WordTimestamp>,
}

impl WordJumpIndex {
    /// Build a sorted word-jump index from offline transcription timestamps.
    pub fn new(mut words: Vec<WordTimestamp>) -> Self {
        words.sort_by_key(|w| w.start_frame);
        Self { words }
    }

    /// Borrow all indexed words.
    pub fn words(&self) -> &[WordTimestamp] {
        &self.words
    }

    /// Case-insensitive search returning all matching word entries in chronological order.
    pub fn search(&self, query: &str) -> Vec<&WordTimestamp> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.words
            .iter()
            .filter(|w| w.word.to_ascii_lowercase().contains(&needle))
            .collect()
    }

    /// Compute playback jump frame for the first occurrence of `query`, minus `pre_roll_frames`.
    pub fn jump_frame_for_word(&self, query: &str, pre_roll_frames: u64) -> Option<u64> {
        self.search(query)
            .first()
            .map(|w| w.start_frame.saturating_sub(pre_roll_frames))
    }
}

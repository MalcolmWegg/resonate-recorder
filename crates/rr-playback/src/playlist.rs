//! Sequential Review & Show Playback Playlist (`docs/PLAYBACK_AND_TOOLKIT.md` §3, Q17).
//!
//! Stores ordered playback entries with custom titles, color coding, per-song LTC Start Offset
//! (e.g., Song 1 = `01:00:00:00`, Song 2 = `02:00:00:00`), optional BPM override, and cue markers.

use std::path::PathBuf;

use rr_timecode::{FrameRate, Timecode};
use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};
use crate::markers::CueMarker;

/// One track/take entry in a [`ReviewPlaylist`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaylistItem {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    pub color: String,
    /// Per-song LTC Start Offset (Q17).
    pub ltc_start_offset: Timecode,
    pub frame_rate: FrameRate,
    pub bpm_override: Option<f64>,
    pub markers: Vec<CueMarker>,
    pub notes: String,
}

impl PlaylistItem {
    /// Construct a playlist item with standard defaults (`23.976 fps`, `01:00:00:00` LTC).
    pub fn new(id: impl Into<String>, title: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            path: path.into(),
            color: "#22C55E".to_string(),
            ltc_start_offset: Timecode::new(1, 0, 0, 0),
            frame_rate: FrameRate::Fps23_976,
            bpm_override: None,
            markers: Vec::new(),
            notes: String::new(),
        }
    }

    /// Set the Q17 per-song LTC start offset hour (e.g., `hour = 2` -> `02:00:00:00`).
    pub fn with_ltc_hour(mut self, hour: u8) -> Result<Self> {
        self.ltc_start_offset = Timecode::validated(hour, 0, 0, 0, self.frame_rate)?;
        Ok(self)
    }
}

/// Ordered sequential playlist for client/director review sessions or multi-song music video shoots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewPlaylist {
    pub name: String,
    pub items: Vec<PlaylistItem>,
    pub current_index: Option<usize>,
    pub auto_advance: bool,
    pub loop_playlist: bool,
}

impl Default for ReviewPlaylist {
    fn default() -> Self {
        Self {
            name: "Default Playlist".to_string(),
            items: Vec::new(),
            current_index: None,
            auto_advance: true,
            loop_playlist: false,
        }
    }
}

impl ReviewPlaylist {
    /// Create a new named playlist.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Append an item (auto-selecting index 0 if the playlist was empty).
    pub fn add_item(&mut self, item: PlaylistItem) {
        self.items.push(item);
        if self.current_index.is_none() {
            self.current_index = Some(0);
        }
    }

    /// Remove an item by ID and adjust `current_index` cleanly.
    pub fn remove_item(&mut self, id: &str) -> Result<PlaylistItem> {
        let idx = self
            .items
            .iter()
            .position(|it| it.id == id)
            .ok_or_else(|| PlaybackError::PlaylistItemNotFound(id.to_string()))?;
        let removed = self.items.remove(idx);
        self.current_index = if self.items.is_empty() {
            None
        } else {
            let cur = self.current_index.unwrap_or(0);
            Some(cur.min(self.items.len() - 1))
        };
        Ok(removed)
    }

    /// Move item from `from_idx` to `to_idx`, preserving active item selection.
    pub fn reorder(&mut self, from_idx: usize, to_idx: usize) -> Result<()> {
        if from_idx >= self.items.len() || to_idx >= self.items.len() {
            return Err(PlaybackError::InvalidConfig(
                "playlist reorder index out of bounds",
            ));
        }
        let active_id = self.current().map(|it| it.id.clone());
        let item = self.items.remove(from_idx);
        self.items.insert(to_idx, item);
        if let Some(aid) = active_id {
            self.current_index = self.items.iter().position(|it| it.id == aid);
        }
        Ok(())
    }

    /// Select an item by ID.
    pub fn select_by_id(&mut self, id: &str) -> Result<&PlaylistItem> {
        let idx = self
            .items
            .iter()
            .position(|it| it.id == id)
            .ok_or_else(|| PlaybackError::PlaylistItemNotFound(id.to_string()))?;
        self.current_index = Some(idx);
        self.items
            .get(idx)
            .ok_or_else(|| PlaybackError::PlaylistItemNotFound(id.to_string()))
    }

    /// Borrow the currently selected playlist item.
    pub fn current(&self) -> Option<&PlaylistItem> {
        self.current_index.and_then(|i| self.items.get(i))
    }

    /// Advance to the next item (honoring `loop_playlist`). Returns `None` at end without loop.
    pub fn next_item(&mut self) -> Option<&PlaylistItem> {
        if self.items.is_empty() {
            return None;
        }
        let next = match self.current_index {
            None => 0,
            Some(i) if i + 1 < self.items.len() => i + 1,
            Some(_) if self.loop_playlist => 0,
            Some(_) => return None,
        };
        self.current_index = Some(next);
        self.items.get(next)
    }

    /// Step back to the previous item (honoring `loop_playlist`).
    pub fn prev_item(&mut self) -> Option<&PlaylistItem> {
        if self.items.is_empty() {
            return None;
        }
        let prev = match self.current_index {
            None => 0,
            Some(i) if i > 0 => i - 1,
            Some(_) if self.loop_playlist => self.items.len() - 1,
            Some(_) => return None,
        };
        self.current_index = Some(prev);
        self.items.get(prev)
    }

    /// Serialize playlist to pretty JSON for project folder persistence.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|_| PlaybackError::InvalidConfig("failed to serialize playlist JSON"))
    }

    /// Deserialize playlist from JSON.
    pub fn from_json(json: &str) -> Result<Self> {
        serde_json::from_str(json)
            .map_err(|_| PlaybackError::InvalidConfig("failed to parse playlist JSON"))
    }
}

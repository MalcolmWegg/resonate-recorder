//! WildTrax-parity Session Snapshots + Recall Safe, Custom Note Banks, and Batch Metadata Editing
//! (`docs/PLAYBACK_AND_TOOLKIT.md` §4.2).

use std::path::PathBuf;

use rr_bwf::{retag_file, RetagMode, RetagUpdate};
use serde::{Deserialize, Serialize};

use crate::error::Result;

/// Recall-Safe protection mask preventing accidental overwrite of live settings on snapshot recall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecallSafeMask {
    pub protect_track_names: bool,
    pub protect_routing: bool,
    pub protect_slate_metadata: bool,
    pub protect_meter_layout: bool,
}

/// Partial or full cart session snapshot (e.g., `"Cast A"`, `"Cast B"`, `"Unit 2"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub id: String,
    pub name: String,
    pub track_names: Vec<String>,
    /// Physical input channel index per logical track (`None` = unpatched).
    pub input_routing: Vec<Option<usize>>,
    pub scene: String,
    pub roll: String,
    pub meter_layout_preset: String,
}

/// Apply `snapshot` onto `live`, skipping any category protected by `recall_safe`.
pub fn recall_snapshot(
    live: &mut SessionSnapshot,
    snapshot: &SessionSnapshot,
    recall_safe: RecallSafeMask,
) {
    if !recall_safe.protect_track_names {
        live.track_names = snapshot.track_names.clone();
    }
    if !recall_safe.protect_routing {
        live.input_routing = snapshot.input_routing.clone();
    }
    if !recall_safe.protect_slate_metadata {
        live.scene = snapshot.scene.clone();
        live.roll = snapshot.roll.clone();
    }
    if !recall_safe.protect_meter_layout {
        live.meter_layout_preset = snapshot.meter_layout_preset.clone();
    }
}

/// Reusable 1-tap production Note Bank (`"Plane overhead"`, `"HVAC hum"`, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteBank {
    pub entries: Vec<String>,
}

impl Default for NoteBank {
    fn default() -> Self {
        Self {
            entries: vec![
                "Plane overhead".into(),
                "HVAC hum".into(),
                "Clothing rustle".into(),
                "Generator noise".into(),
                "RF hit".into(),
                "Wild line / alt".into(),
            ],
        }
    }
}

impl NoteBank {
    pub fn add_note(&mut self, note: impl Into<String>) {
        let trimmed = note.into().trim().to_string();
        if !trimmed.is_empty() && !self.entries.contains(&trimmed) {
            self.entries.push(trimmed);
        }
    }

    pub fn remove_note(&mut self, note: &str) {
        self.entries.retain(|n| n != note);
    }
}

/// Apply a single [`RetagUpdate`] across multiple selected BWF takes in-place (preserving audio bit-for-bit).
pub fn batch_retag_takes(
    paths: &[PathBuf],
    update: &RetagUpdate,
) -> Result<Vec<(PathBuf, RetagMode)>> {
    let mut results = Vec::with_capacity(paths.len());
    for p in paths {
        let mode = retag_file(p, update.clone())?;
        results.push((p.clone(), mode));
    }
    Ok(results)
}

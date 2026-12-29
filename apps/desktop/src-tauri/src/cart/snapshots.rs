//! Snapshots of the cart: what each track is called, where it comes from and how it sounds in
//! the mix. The screens keep them (`kept.ts`), so in STRICT NDA mode they are on the drive.
//! Scene, roll, timecode and the outputs are not in them: an old snapshot must never bring back
//! a wrong slate.

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::audio::bus_matrix_types::TrackMixSendDto;
use crate::audio::monitor_commands::TrackDspPatchDto;
use crate::cart::cart_setup::TrackSetup;
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::stay_alive::lock;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    pub tracks: Vec<TrackSetup>,
    pub sends: Vec<TrackMixSendDto>,
}

/// What a recall leaves alone.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecallSafe {
    /// Names and which tracks are armed.
    pub names: bool,
    pub inputs: bool,
    /// Trim, low cut, phase, automixer, links, faders and sends.
    pub sound: bool,
    /// These tracks altogether (0-based).
    pub tracks: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recalled {
    /// How it was, for UNDO.
    pub before: Snapshot,
    /// What could not be brought back, and why.
    pub left: Vec<String>,
}

impl DesktopEngine {
    pub fn snapshot(&self) -> Snapshot {
        let cart = self.cart_setup();
        Snapshot {
            tracks: cart.tracks,
            sends: cart.outputs.sends,
        }
    }

    pub fn recall(&mut self, snap: &Snapshot, safe: &RecallSafe) -> Result<Recalled, String> {
        if self.is_recording() {
            return Err("A snapshot cannot be recalled while recording".into());
        }
        if snap.tracks.is_empty() {
            return Err("There is nothing in this snapshot".into());
        }
        let before = self.snapshot();
        let mut left = Vec::new();
        for (i, saved) in snap.tracks.iter().enumerate() {
            // The timecode track and the slate track belong to the clock and the talkback mic.
            let own = |t: &crate::cart::types::TrackDto| t.ltc_channel || t.slate;
            let Some(track) = self.state.tracks.get_mut(i).filter(|t| !own(t)) else {
                continue;
            };
            if safe.tracks.contains(&i) || saved.slate {
                continue;
            }
            if !safe.names {
                if !saved.name.trim().is_empty() {
                    track.name.clone_from(&saved.name);
                }
                track.armed = saved.armed;
            }
            let input = track.input_source;
            if !safe.inputs && input != saved.input_source {
                if let Err(e) = self.patch_track(i, saved.input_source) {
                    left.push(format!("Track {} keeps its input: {e}", i + 1));
                }
            }
            if !safe.sound {
                self.recall_sound(i, saved, &mut left);
                if let Some(send) = snap.sends.iter().find(|s| s.index == i) {
                    self.recall_send(send);
                }
            }
        }
        self.bump_state_rev();
        Ok(Recalled { before, left })
    }

    fn recall_sound(&mut self, index: usize, saved: &TrackSetup, left: &mut Vec<String>) {
        let mode = saved.automix.clone();
        let patch = TrackDspPatchDto {
            index,
            gain_db: Some(saved.gain_db),
            hpf_hz: Some(saved.hpf_hz),
            phase_invert: Some(saved.phase_invert),
            dugan_mode: mode.filter(|m| matches!(m.as_str(), "OFF" | "AUTO" | "MANUAL")),
            dugan_weight_db: Some(saved.automix_weight_db),
            stereo_linked_next: None,
        };
        let link = TrackDspPatchDto {
            index,
            stereo_linked_next: saved.stereo_linked_next,
            ..Default::default()
        };
        for p in [patch, link] {
            if let Err(e) = self.set_track_dsp(p) {
                left.push(format!("Track {}: {e}", index + 1));
            }
        }
    }

    fn recall_send(&mut self, send: &TrackMixSendDto) {
        if let Ok(mut out) = self.audio_out.mixer.lock() {
            if let Some(s) = out.state.track_sends.get_mut(send.index) {
                *s = send.clone();
            }
        }
        if let Some(t) = self.state.tracks.get_mut(send.index) {
            t.mute = send.mute;
        }
    }
}

#[tauri::command]
pub fn get_snapshot(engine: State<'_, SharedEngine>) -> Snapshot {
    lock(&engine.0).snapshot()
}

#[tauri::command]
pub fn recall_snapshot(
    engine: State<'_, SharedEngine>,
    snapshot: Snapshot,
    safe: RecallSafe,
) -> Result<Recalled, String> {
    lock(&engine.0).recall(&snapshot, &safe)
}

#[cfg(test)]
#[path = "snapshots_tests.rs"]
mod tests;

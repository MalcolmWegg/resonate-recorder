//! What the operator sets: folders, format, slate and tracks.

use super::DesktopEngine;
use crate::cart::types::{FullStateDto, TakeDto};
use crate::takes::persistence_bridge::save_manifest_to_disk;
use crate::takes::recorder_bridge::{bytes_per_sec, StoragePathsDto};
use crate::takes::take_journal::BANNER_FOLDER;
use crate::takes::take_parts::first_stem;
use crate::timecode::tc_clock::is_valid_fps_label;
use rr_storage::{scene_step_letter, scene_step_number};

impl DesktopEngine {
    /// What a take takes up per second on each drive with the present settings.
    pub(crate) fn recording_bytes_per_sec(&self) -> u64 {
        bytes_per_sec(
            self.effective_sample_rate(),
            self.state.bit_depth,
            self.armed_count(),
        )
    }

    pub fn refresh_drives(&mut self) {
        let bps = self.recording_bytes_per_sec();
        // Each drive its own count: a card is handed over on the strength of it.
        let count = |ok: fn(&TakeDto) -> bool| self.state.takes.iter().filter(|t| ok(t)).count();
        let read_back = [
            count(|t| t.sha256.is_some()),
            count(|t| t.mirror_verified == Some(true)),
        ];
        let mut drives = self.recorder.build_drive_dtos(read_back, bps);
        for d in &mut drives {
            if self.is_ejected(std::path::Path::new(&d.path)) {
                d.status = "EJECTED".into();
            }
        }
        self.state.drives = drives;
    }

    pub fn get_storage_paths(&self) -> StoragePathsDto {
        self.recorder.storage_paths()
    }

    pub fn set_storage_paths(
        &mut self,
        primary_dir: String,
        backup_dir: Option<String>,
    ) -> Result<StoragePathsDto, String> {
        let before = self.recorder_primary_dir();
        let updated = self.recorder.set_storage_paths(primary_dir, backup_dir)?;
        self.clear_banner(BANNER_FOLDER);
        if updated.primary_dir != before {
            // Another folder has a take log of its own, even if that one is still empty.
            self.state.takes.clear();
        }
        // The folder knows the show: scene, take, roll and take list. Format, frame rate and
        // track names belong to this cart, whose interface is open and whose timecode runs.
        let s = &self.state;
        let (rate, bits, fps) = (s.sample_rate, s.bit_depth, s.fps.clone());
        let names: Vec<String> = s.tracks.iter().map(|t| t.name.clone()).collect();
        self.read_show(std::path::Path::new(&updated.primary_dir));
        self.state.sample_rate = rate;
        self.state.bit_depth = bits;
        self.state.fps = fps;
        for (track, name) in self.state.tracks.iter_mut().zip(names) {
            track.name = name;
        }
        self.find_backup_copies();
        self.recovered_takes = self.recover_interrupted_takes();
        self.refresh_drives();
        // Scene, take, roll and take list may all be different now.
        self.bump_state_rev();
        Ok(updated)
    }

    /// The take log knows only the main file. Without the other one an edit after a restart
    /// would leave the backup copy with the old tags.
    pub(crate) fn find_backup_copies(&mut self) {
        let folders = self.recorder.storage_paths();
        let Some(backup) = folders.backup_dir else {
            return;
        };
        for t in &mut self.state.takes {
            if t.backup_path.is_none() {
                let backup = std::path::Path::new(&backup);
                let main = t.file_path.as_deref().map(std::path::Path::new);
                let same = main.and_then(|f| f.strip_prefix(&folders.primary_dir).ok());
                let begun = || t.moving.as_ref().and_then(|m| m.find(backup));
                t.backup_path = same
                    .map(|rel| backup.join(rel))
                    // Both drives can have a second part of one name, begun at different times.
                    .filter(|_| {
                        t.mirror_verified == Some(true) || first_stem(&t.filename).is_none()
                    })
                    .filter(|p| p.is_file())
                    .or_else(begun)
                    .map(|p| p.to_string_lossy().into_owned());
            }
        }
    }

    /// Update project sample rate / bit depth / frame rate. Refused while recording.
    pub fn set_audio_format(
        &mut self,
        sample_rate: u32,
        bit_depth: u16,
        fps: &str,
    ) -> Result<(), String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change audio format while recording".into());
        }
        if !matches!(sample_rate, 44_100 | 48_000 | 96_000 | 192_000) {
            return Err(format!("Unsupported sample rate {sample_rate} Hz"));
        }
        if !matches!(bit_depth, 16 | 24 | 32) {
            return Err(format!("Unsupported bit depth {bit_depth}"));
        }
        if !is_valid_fps_label(fps) {
            return Err(format!("Unsupported frame rate '{fps}'"));
        }
        self.state.sample_rate = sample_rate;
        self.state.bit_depth = bit_depth;
        self.state.fps = fps.trim().to_owned();
        // A new frame rate sets the time of day from the computer clock again.
        self.clock.resync();
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        save_manifest_to_disk(&self.state, &pdir);
        self.refresh_drives();
        Ok(())
    }

    /// Update scene/take/roll/notes/wild from the UI. Roll/scene/take are locked while rolling.
    pub fn set_slate(
        &mut self,
        scene: Option<String>,
        take: Option<u32>,
        roll: Option<String>,
        notes: Option<String>,
        wild_armed: Option<bool>,
    ) -> Result<(), String> {
        let rolling = self.is_recording();
        let changes_identity = scene.as_deref().is_some_and(|s| s != self.state.scene)
            || take.is_some_and(|t| t.max(1) != self.state.take)
            || roll.as_deref().is_some_and(|r| r != self.state.roll)
            || wild_armed.is_some_and(|w| w != self.state.wild_armed);
        if rolling && changes_identity {
            return Err("Live-Roll Lock: scene/take/roll cannot change while recording".into());
        }
        if let Some(s) = scene {
            let s = s.trim();
            if !s.is_empty() {
                self.state.scene = s.to_owned();
            }
        }
        if let Some(t) = take {
            self.state.take = t.max(1);
        }
        if let Some(r) = roll {
            let r = r.trim();
            if !r.is_empty() && r != self.state.roll {
                let closed = std::mem::replace(&mut self.state.roll, r.to_owned());
                self.roll_closed(&closed);
            }
        }
        if let Some(n) = notes {
            self.state.notes = n;
        }
        if let Some(w) = wild_armed {
            self.state.wild_armed = w;
        }
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        save_manifest_to_disk(&self.state, &pdir);
        Ok(())
    }

    /// Apply the UI's arm/solo/PFL flags for all tracks at once. Arms are locked while rolling.
    pub fn sync_tracks(
        &mut self,
        armed: &[bool],
        solo: &[bool],
        pfl: &[bool],
    ) -> Result<(), String> {
        let arm_changed = self
            .state
            .tracks
            .iter()
            .zip(armed.iter())
            .any(|(t, &a)| !t.ltc_channel && t.armed != a);
        if self.is_recording() && arm_changed {
            return Err("Live-Roll Lock: cannot change track Arm while recording".into());
        }
        for (i, t) in self.state.tracks.iter_mut().enumerate() {
            if let Some(&a) = armed.get(i) {
                t.armed = a && !t.ltc_channel;
            }
            if let Some(&s) = solo.get(i) {
                t.solo = s;
            }
            if let Some(&p) = pfl.get(i) {
                t.pfl = p;
            }
        }
        self.refresh_drives();
        Ok(())
    }

    pub fn step_scene(&mut self, mode: &str) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change scene while recording".into());
        }
        match mode {
            "letter" => {
                self.state.scene = scene_step_letter(&self.state.scene);
                self.state.take = 1;
            }
            "number" => {
                self.state.scene = scene_step_number(&self.state.scene);
                self.state.take = 1;
            }
            "prev" => {
                let digits: String = self
                    .state
                    .scene
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u32>() {
                    if n > 1 {
                        self.state.scene = (n - 1).to_string();
                        self.state.take = 1;
                    }
                }
            }
            other => return Err(format!("Unknown scene step '{other}'")),
        }
        let pdir = std::path::PathBuf::from(self.recorder.storage_paths().primary_dir);
        save_manifest_to_disk(&self.state, &pdir);
        Ok(&self.state)
    }

    pub fn set_track_arm(&mut self, index: usize, armed: bool) -> Result<&FullStateDto, String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change track Arm while recording".into());
        }
        if let Some(track) = self.state.tracks.get_mut(index) {
            if track.ltc_channel {
                return Err("LTC input channel is excluded from recording".into());
            }
            let linked = track.stereo_linked_next;
            track.armed = armed;
            if linked {
                if let Some(next) = self.state.tracks.get_mut(index + 1) {
                    if !next.ltc_channel {
                        next.armed = armed;
                    }
                }
            }
        }
        self.refresh_drives();
        Ok(&self.state)
    }

    pub fn set_track_solo(&mut self, index: usize, additive: bool) -> &FullStateDto {
        let currently_solo = self.state.tracks.get(index).is_some_and(|t| t.solo);
        if !additive && self.state.monitor.solo_mode == "EXCLUSIVE" {
            for t in &mut self.state.tracks {
                t.solo = false;
            }
        }
        if let Some(track) = self.state.tracks.get_mut(index) {
            let next_val = !currently_solo;
            let linked = track.stereo_linked_next;
            track.solo = next_val;
            if linked {
                if let Some(next) = self.state.tracks.get_mut(index + 1) {
                    next.solo = next_val;
                }
            }
        }
        &self.state
    }
}

//! How many tracks the cart has, and whether one of them listens to timecode. An interface with
//! 64 inputs needs all 64 tracks to be recorded, so the timecode track can be given back.

use tauri::State;

use crate::cart::cart_setup::CartSetup;
use crate::cart::commands::{lock_engine, SharedEngine};
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::seed::{build_default_tracks, plain_name, TIMECODE_TRACK};
use crate::cart::types::FullStateDto;

/// As many as the operator can choose. The input tap and the headphone mix end at 64 inputs.
pub const TRACK_COUNTS: [usize; 4] = [16, 32, 48, 64];

impl DesktopEngine {
    /// More tracks come unarmed, each from the input with its number. Fewer take the last ones
    /// away with their names and patch.
    pub fn set_track_count(&mut self, count: usize) -> Result<(), String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change the tracks while recording".into());
        }
        if !TRACK_COUNTS.contains(&count) {
            return Err(format!(
                "{count} tracks cannot be chosen (16, 32, 48 or 64)"
            ));
        }
        let gone = self.state.tracks.get(count..).unwrap_or_default();
        if let Some(t) = gone.iter().find(|t| t.slate) {
            return Err(format!(
                "Track {} records SLATE. Choose another slate track first (I/O Patch, Outputs)",
                t.number
            ));
        }
        self.resize_tracks(count);
        Ok(())
    }

    fn resize_tracks(&mut self, count: usize) {
        let mic = self.audio.talkback.get();
        let have = self.state.tracks.len();
        self.state.tracks.truncate(count);
        let more = build_default_tracks(count).into_iter().skip(have);
        self.state.tracks.extend(more.map(|mut t| {
            // The talkback mic is not for tracks.
            t.input_source = t.input_source.filter(|_| t.input_source != mic);
            t
        }));
        if let Some(last) = self.state.tracks.last_mut() {
            last.stereo_linked_next = false;
        }
        if let Ok(mut mixer) = self.audio_out.mixer.lock() {
            mixer.set_track_count(count);
            for (i, t) in self.state.tracks.iter().enumerate().skip(have) {
                mixer.set_track_input_source(i, t.input_source);
            }
        }
        self.publish_monitor();
        self.refresh_drives();
        self.bump_state_rev();
    }

    /// `false`: track 16 records like the others and no input is listened to for timecode.
    pub fn set_timecode_track(&mut self, on: bool) -> Result<(), String> {
        if self.is_recording() {
            return Err("Live-Roll Lock: cannot change the timecode track while recording".into());
        }
        let sends = self.audio_out.snapshot().track_sends;
        let muted = sends.get(TIMECODE_TRACK).is_some_and(|s| s.mute);
        let Some(t) = self.state.tracks.get_mut(TIMECODE_TRACK) else {
            return Err("there is no such track".into());
        };
        if t.ltc_channel == on {
            return Ok(());
        }
        if t.slate {
            return Err(format!(
                "Track {} records SLATE. Choose another slate track first (I/O Patch, Outputs)",
                t.number
            ));
        }
        let usual = build_default_tracks(TIMECODE_TRACK + 1).pop();
        let usual = usual.map(|u| u.name).unwrap_or_default();
        let (from, to) = if on {
            (plain_name(TIMECODE_TRACK), usual)
        } else {
            (usual, plain_name(TIMECODE_TRACK))
        };
        if t.name == from {
            t.name = to;
        }
        t.ltc_channel = on;
        t.role = if on { "AUX" } else { "ISO" }.into();
        t.color_group = if on { "ltc" } else { "lav" }.into();
        (t.armed, t.solo, t.pfl) = (false, false, false);
        t.stereo_linked_next = false;
        t.mute = on || muted;
        t.dugan_mode = "OFF".into();
        if let Some(before) = self.state.tracks.get_mut(TIMECODE_TRACK - 1).filter(|_| on) {
            before.stereo_linked_next = false;
        }
        self.update_tc();
        self.publish_monitor();
        self.refresh_drives();
        self.bump_state_rev();
        Ok(())
    }

    /// As many tracks as the saved cart has, before the rest of it is put back.
    pub(super) fn make_room_for(&mut self, cart: &CartSetup) {
        let count = cart.tracks.len();
        if count != self.state.tracks.len() && TRACK_COUNTS.contains(&count) {
            self.resize_tracks(count);
        }
        let saved = cart.tracks.get(TIMECODE_TRACK).and_then(|t| t.timecode);
        if let Some(on) = saved {
            // Only refused for a slate track, and that one is put back after this.
            let _ = self.set_timecode_track(on);
        }
    }
}

#[tauri::command]
pub fn set_track_count(
    engine: State<'_, SharedEngine>,
    count: usize,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.set_track_count(count)?;
    Ok(guard.state.clone())
}

#[tauri::command]
pub fn set_timecode_track(
    engine: State<'_, SharedEngine>,
    on: bool,
) -> Result<FullStateDto, String> {
    let mut guard = lock_engine(&engine)?;
    guard.set_timecode_track(on)?;
    Ok(guard.state.clone())
}

#[cfg(test)]
#[path = "track_count_tests.rs"]
mod tests;

//! SLATE, PRIVATE LINE and the talkback mic (decision Q62), from the screen, the companion page,
//! a Stream Deck, a pedal or a console.

use serde::Deserialize;
use tauri::State;

use crate::audio::bus_matrix::OutputMatrixStateDto;
use crate::audio::input_route;
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::TrackDto;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkKey {
    Slate,
    PrivateLine,
}

impl DesktopEngine {
    /// Open or close the mic. Refused with the reason when nobody, or the wrong people, would
    /// hear it: the operator must not talk to nobody, or in public, without knowing.
    pub fn set_talk(&mut self, key: TalkKey, on: bool) -> Result<(), String> {
        let inputs = if self.audio.live_active {
            self.audio.active_channels
        } else {
            0
        };
        // A track of its own records SLATE: that is somebody who hears it.
        let armed = |t: &TrackDto| t.armed && !t.ltc_channel;
        let own = self.state.tracks.iter().any(|t| t.slate && armed(t));
        let any = self.state.tracks.iter().any(armed);
        let mut mixer = self
            .audio_out
            .mixer
            .lock()
            .map_err(|_| "the output mixer stopped".to_owned())?;
        let out = &mut mixer.state;
        let recorded = key == TalkKey::Slate && (own || (any && out.slate_on_tracks));
        if on {
            let problem = match out.talkback_input {
                _ if !out.enabled && !recorded => Some("HW OUT is off".to_owned()),
                Some(_) if inputs == 0 => Some("no audio interface is open".to_owned()),
                Some(ch) if ch >= inputs => Some(format!(
                    "the talkback mic is IN {}, and this interface has {inputs} inputs",
                    ch + 1
                )),
                // SLATE is a tone while no mic is chosen.
                _ if key == TalkKey::Slate => None,
                None => Some("no talkback mic is chosen (I/O Patch, Outputs)".to_owned()),
                Some(_) => out.private_line_problem(),
            };
            if let Some(why) = problem {
                let name = match key {
                    TalkKey::Slate => "SLATE",
                    TalkKey::PrivateLine => "PRIVATE LINE",
                };
                return Err(format!("{name} not opened: {why}"));
            }
        }
        // Never both: what is said in private must not also go to the mix.
        let (slate, private) = match key {
            TalkKey::Slate => (on, out.private_line_active && !on),
            TalkKey::PrivateLine => (out.slate_active && !on, on),
        };
        self.audio.talkback.open(slate, private);
        out.slate_active = slate;
        out.private_line_active = private;
        self.state.monitor.slate_active = slate;
        self.state.monitor.private_line_active = private;
        Ok(())
    }

    /// A short tone on all tracks, on the mix, the IFBs and the headphones, to line up a camera
    /// that was started late.
    pub fn sync_beep(&mut self) -> Result<(), String> {
        if !self.audio.live_active {
            return Err("no audio interface is open".into());
        }
        self.audio.talkback.beep();
        if let Ok(mut mixer) = self.audio_out.mixer.lock() {
            mixer.beep();
        }
        Ok(())
    }

    pub(crate) fn toggle_talk(&mut self, key: TalkKey) -> Result<(), String> {
        let now = self.audio_out.snapshot();
        let on = match key {
            TalkKey::Slate => now.slate_active,
            TalkKey::PrivateLine => now.private_line_active,
        };
        self.set_talk(key, !on)
    }

    /// Choose the input of the talkback mic (`None` = no mic). It must not feed any track.
    pub fn set_talkback_input(&mut self, input: Option<usize>) -> Result<(), String> {
        if self.is_recording() {
            return Err("Cannot change I/O routing while recording".into());
        }
        if let Some(ch) = input {
            let user = |t: &&TrackDto| t.input_source == input && !t.slate;
            if let Some(t) = self.state.tracks.iter().find(user) {
                return Err(format!(
                    "IN {} feeds track {} ({}). Unpatch that track first, or pick another input",
                    ch + 1,
                    t.number,
                    t.name
                ));
            }
        }
        self.reserve_talkback(input);
        // The slate track goes with the mic.
        match self.state.tracks.iter().find(|t| t.slate).map(|t| t.index) {
            Some(i) if input.is_some() => self.patch(i, input, true),
            Some(i) => self.patch(i, None, false),
            None => Ok(()),
        }
    }

    /// The track that records SLATE (`None` = no track). It loses the input it had.
    pub fn set_slate_track(&mut self, index: Option<usize>) -> Result<(), String> {
        if self.is_recording() {
            return Err("Cannot change I/O routing while recording".into());
        }
        let mic = self.audio.talkback.get();
        if let Some(i) = index {
            let track = self.state.tracks.get(i).ok_or("there is no such track")?;
            if track.ltc_channel {
                return Err("the timecode track cannot record SLATE".into());
            }
            if mic.is_none() {
                return Err("choose a talkback mic first".into());
            }
        }
        let before = self.state.tracks.iter().find(|t| t.slate).map(|t| t.index);
        if let Some(old) = before.filter(|_| before != index) {
            self.patch(old, None, false)?;
        }
        if let Some(i) = index {
            self.patch(i, mic, true)?;
            if let Some(t) = self.state.tracks.get_mut(i).filter(|_| before != index) {
                t.name = "SLATE".into();
                t.armed = true;
            }
        }
        self.bump_state_rev();
        Ok(())
    }

    pub(crate) fn reserve_talkback(&mut self, input: Option<usize>) {
        self.audio.talkback.set(input);
        if let Ok(mut mixer) = self.audio_out.mixer.lock() {
            mixer.state.talkback_input = input;
            mixer.state.slate_active = false;
            mixer.state.private_line_active = false;
        }
    }

    /// Let the capture worker know whether SLATE is to be kept.
    pub(crate) fn keep_slate(&self) {
        let mic = self.audio.talkback.get();
        let kept = |t: &TrackDto| t.slate && mic.is_some() && t.input_source == mic;
        self.audio
            .talkback
            .keep_slate(self.state.tracks.iter().any(kept));
    }

    /// Patch a track to a hardware input (`None` = unpatched). The talkback mic is not for tracks.
    pub fn patch_track(&mut self, index: usize, route: Option<usize>) -> Result<(), String> {
        let slate = self.state.tracks.get(index).is_some_and(|t| t.slate);
        if let Some(ch) = route.filter(|_| !slate && route == self.audio.talkback.get()) {
            return Err(format!(
                "IN {} is the talkback mic. To record SLATE choose a track beside the mic, for anything else choose another talkback input (I/O Patch, Outputs)",
                ch + 1
            ));
        }
        self.patch(index, route, slate && route == self.audio.talkback.get())
    }

    fn patch(&mut self, index: usize, route: Option<usize>, slate: bool) -> Result<(), String> {
        crate::takes::take_ops_bridge::set_track_input_state(&mut self.state, index, route)?;
        // The mix, IFB and headphones follow the patch (unpatched = silent).
        if let Ok(mut mixer) = self.audio_out.mixer.lock() {
            mixer.set_track_input_source(index, route);
        }
        if let Some(t) = self.state.tracks.get_mut(index) {
            t.slate = slate;
        }
        self.keep_slate();
        Ok(())
    }
}

#[tauri::command]
pub fn set_talk(
    engine: State<'_, SharedEngine>,
    key: TalkKey,
    active: bool,
) -> Result<OutputMatrixStateDto, String> {
    let mut g = crate::system::stay_alive::lock(&engine.0);
    g.set_talk(key, active)?;
    Ok(g.audio_out.snapshot())
}

#[tauri::command]
pub fn sync_beep(engine: State<'_, SharedEngine>) -> Result<(), String> {
    crate::system::stay_alive::lock(&engine.0).sync_beep()
}

/// `input` = 0-based hardware input, -1 = no talkback mic.
#[tauri::command]
pub fn set_talkback_input(
    engine: State<'_, SharedEngine>,
    input: i64,
) -> Result<OutputMatrixStateDto, String> {
    let mut g = crate::system::stay_alive::lock(&engine.0);
    g.set_talkback_input(input_route::from_wire(input))?;
    Ok(g.audio_out.snapshot())
}

/// `index` of the track that records SLATE, -1 = none.
#[tauri::command]
pub fn set_slate_track(engine: State<'_, SharedEngine>, index: i64) -> Result<(), String> {
    let mut g = crate::system::stay_alive::lock(&engine.0);
    g.set_slate_track(input_route::from_wire(index))
}

#[cfg(test)]
#[path = "talk_commands_tests.rs"]
mod tests;

//! SLATE, PRIVATE LINE and the talkback mic (decision Q62), from the screen, the companion page,
//! a Stream Deck, a pedal or a console.

use serde::Deserialize;
use tauri::State;

use crate::bus_matrix::OutputMatrixStateDto;
use crate::commands::SharedEngine;
use crate::engine_bridge::DesktopEngine;
use crate::input_route;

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
        let mut mixer = self
            .audio_out
            .mixer
            .lock()
            .map_err(|_| "the output mixer stopped".to_owned())?;
        let out = &mut mixer.state;
        if on {
            let problem = match out.talkback_input {
                _ if !out.enabled => Some("HW OUT is off".to_owned()),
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
        out.slate_active = slate;
        out.private_line_active = private;
        self.state.monitor.slate_active = slate;
        self.state.monitor.private_line_active = private;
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
            if let Some(t) = self.state.tracks.iter().find(|t| t.input_source == input) {
                return Err(format!(
                    "IN {} feeds track {} ({}). Unpatch that track first, or pick another input",
                    ch + 1,
                    t.number,
                    t.name
                ));
            }
        }
        self.reserve_talkback(input);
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

    /// Patch a track to a hardware input (`None` = unpatched). The talkback mic is not for tracks.
    pub fn patch_track(&mut self, index: usize, route: Option<usize>) -> Result<(), String> {
        if let Some(ch) = route.filter(|_| route == self.audio.talkback.get()) {
            return Err(format!(
                "IN {} is the talkback mic, which is never recorded. Choose another talkback input first (I/O Patch, Outputs)",
                ch + 1
            ));
        }
        crate::take_ops_bridge::set_track_input_state(&mut self.state, index, route)?;
        // The mix, IFB and headphones follow the patch (unpatched = silent).
        if let Ok(mut mixer) = self.audio_out.mixer.lock() {
            mixer.set_track_input_source(index, route);
        }
        Ok(())
    }
}

#[tauri::command]
pub fn set_talk(
    engine: State<'_, SharedEngine>,
    key: TalkKey,
    active: bool,
) -> Result<OutputMatrixStateDto, String> {
    let mut g = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    g.set_talk(key, active)?;
    Ok(g.audio_out.snapshot())
}

/// `input` = 0-based hardware input, -1 = no talkback mic.
#[tauri::command]
pub fn set_talkback_input(
    engine: State<'_, SharedEngine>,
    input: i64,
) -> Result<OutputMatrixStateDto, String> {
    let mut g = engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())?;
    g.set_talkback_input(input_route::from_wire(input))?;
    Ok(g.audio_out.snapshot())
}

#[cfg(test)]
#[path = "talk_commands_tests.rs"]
mod tests;

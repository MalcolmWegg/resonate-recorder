//! MIDI ports: controller and timecode.

use super::super::midi_port;
use super::{shares_port, Worker};
use crate::system::app_settings;
use rr_control::{MidiMessage, SurfaceState};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Time between two looks for a controller that is not there.
pub(super) const LOOK_AGAIN: Duration = Duration::from_secs(2);

impl Worker {
    pub(super) fn close_midi(&mut self) {
        for action in self.midi.router.let_go() {
            self.act(action);
        }
        if self.settings.midi.mackie || self.midi.output.is_some() {
            // An empty cart: all lights out, all faders down, no names.
            let lights = self
                .midi
                .surface
                .feedback(&SurfaceState::default(), u64::MAX);
            if let Some(out) = &mut self.midi.output {
                for message in lights {
                    let _ = out.send(&message);
                }
            }
        }
        self.midi.surface.forget();
        self.midi.input = None;
        self.midi.output = None;
    }

    /// Open what is not open, and see whether a controller was unplugged.
    pub(super) fn look(&mut self) {
        self.looked = Some(Instant::now());
        let (midi, mtc) = (self.settings.midi.on, self.settings.mtc.on);
        if !midi && !mtc {
            return;
        }
        let (inputs, outputs) = midi_port::names();
        if midi {
            self.look_for_controller(&inputs, &outputs);
        }
        if mtc {
            self.look_for_timecode(&inputs);
        }
    }

    /// Windows opens a MIDI port only once, so a controller that also sends timecode shares it.
    pub(super) fn look_for_timecode(&mut self, inputs: &[String]) {
        let (connected, problem) = match &self.settings.mtc.input {
            None => (false, Some("choose where it comes from".to_owned())),
            Some(name) if !inputs.contains(name) => {
                self.mtc_port = None;
                (false, Some(format!("{name} is not plugged in")))
            }
            Some(_) if shares_port(&self.settings) => (self.midi.input.is_some(), None),
            Some(_) if self.mtc_port.is_some() => (true, None),
            Some(name) => match midi_port::open_input(name, None, Some(Arc::clone(&self.mtc))) {
                Ok(open) => {
                    self.mtc_port = Some(open);
                    (true, None)
                }
                Err(e) => (false, Some(e)),
            },
        };
        self.tell(
            |s| &mut s.mtc,
            |h| (h.connected, h.problem) = (connected, problem),
        );
    }

    pub(super) fn look_for_controller(&mut self, inputs: &[String], outputs: &[String]) {
        let s = self.settings.midi.clone();
        let gone = |name: &Option<String>, open: bool, there: &[String]| {
            open && !name.as_ref().is_some_and(|n| there.contains(n))
        };
        if gone(&s.input, self.midi.input.is_some(), inputs)
            || gone(&s.output, self.midi.output.is_some(), outputs)
        {
            self.close_midi();
        }
        let mut problem = None;
        match &s.input {
            None => problem = Some("choose the controller".to_owned()),
            Some(name) if self.midi.input.is_none() => {
                let timecode = shares_port(&self.settings).then(|| Arc::clone(&self.mtc));
                match midi_port::open_input(name, Some(self.midi.raw.0.clone()), timecode) {
                    Ok(open) => self.midi.input = Some(open),
                    Err(e) => problem = Some(e),
                }
            }
            Some(_) => {}
        }
        if let (true, Some(name), None) = (s.mackie, &s.output, &self.midi.output) {
            match midi_port::open_output(name) {
                Ok(open) => {
                    self.midi.surface.forget();
                    self.midi.output = Some(open);
                }
                Err(e) => problem = problem.or(Some(e)),
            }
        }
        let connected = self.midi.input.is_some();
        self.tell(
            |s| &mut s.midi,
            |h| (h.connected, h.problem) = (connected, problem),
        );
    }

    pub(super) fn midi_came(&mut self, raw: &[u8]) {
        let Ok(res) = self.midi.router.handle_bytes(raw) else {
            return;
        };
        if !matches!(raw.first(), Some(0xF1 | 0xF8..)) {
            let bytes: Vec<String> = raw.iter().take(8).map(|b| format!("{b:02X}")).collect();
            self.tell(|s| &mut s.midi, |h| h.heard = Some(bytes.join(" ")));
        }
        if res.learned.is_some() {
            let keys = self.midi.router.keys().to_vec();
            self.settings.midi.keys.clone_from(&keys);
            // What cannot be saved is shown by the settings banner.
            let _ = app_settings::update(|s| s.bridges.midi.keys = keys);
            if let Ok(mut s) = self.status.lock() {
                s.learning = None;
            }
        }
        if let Some(action) = res.action {
            self.act(action);
        } else if let Some(rest) = res.unused.filter(|_| self.settings.midi.mackie) {
            self.surface_key(&rest);
        }
    }

    pub(super) fn surface_key(&mut self, msg: &MidiMessage) {
        let ms = self.began.elapsed().as_millis() as u64;
        let action = self.midi.surface.handle(msg, &self.midi.shown, ms);
        if let Some(action) = action {
            self.act(action);
        }
    }
}

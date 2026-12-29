//! The thread that runs the bridges.

use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{never, select, tick, unbounded, Receiver, Sender};
use midir::{MidiInputConnection, MidiOutputConnection};
use rr_control::{
    ControlAction, ControlStatus, MackieSurface, MidiMessage, MidiRouter, StripState, SurfaceState,
};

use super::console::Console;
use super::osc::Osc;
use super::radio::Radio;
use super::{midi_port, serial, BridgeSettings, BridgeStatus, Health, Order};
use crate::audio::bus_matrix_types::TrackMixSendPatchDto;
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::remote::control_playback_bridge::build_control_status;
use crate::system::app_settings;
use crate::system::stay_alive::{lock, Rounds};
use crate::timecode::mtc_in::{self, SharedMtc};

/// How often faders move and lights change.
const BEAT: Duration = Duration::from_millis(50);
/// How often the screen follows a moving fader.
const REDRAW: Duration = Duration::from_millis(200);
/// Time between two looks for a controller that is not there.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

pub(super) struct Worker {
    engine: Arc<Mutex<DesktopEngine>>,
    inbox: Receiver<Order>,
    status: Arc<Mutex<BridgeStatus>>,
    settings: BridgeSettings,
    osc: Osc,
    radio: Radio,
    console: Console,
    midi: Midi,
    mtc: SharedMtc,
    /// The port of the timecode, if it is not the controller's.
    mtc_port: Option<MidiInputConnection<()>>,
    serial: Option<serial::Watched>,
    /// Where faders were moved to since the last beat.
    faders: BTreeMap<usize, f32>,
    actions: (Sender<ControlAction>, Receiver<ControlAction>),
    /// A fader was moved and the screen does not show it yet.
    to_redraw: bool,
    redrawn: Instant,
    began: Instant,
    looked: Option<Instant>,
}

struct Midi {
    router: MidiRouter,
    surface: MackieSurface,
    shown: SurfaceState,
    raw: (Sender<Vec<u8>>, Receiver<Vec<u8>>),
    input: Option<MidiInputConnection<()>>,
    output: Option<MidiOutputConnection>,
}

impl Worker {
    pub(super) fn new(
        engine: Arc<Mutex<DesktopEngine>>,
        inbox: Receiver<Order>,
        status: Arc<Mutex<BridgeStatus>>,
    ) -> Self {
        let mtc = Arc::clone(&lock(&engine).mtc);
        Self {
            engine,
            mtc,
            mtc_port: None,
            inbox,
            status,
            settings: BridgeSettings::default(),
            osc: Osc::default(),
            radio: Radio::default(),
            console: Console::default(),
            midi: Midi {
                router: MidiRouter::default(),
                surface: MackieSurface::default(),
                shown: SurfaceState::default(),
                raw: unbounded(),
                input: None,
                output: None,
            },
            serial: None,
            faders: BTreeMap::new(),
            actions: unbounded(),
            to_redraw: false,
            redrawn: Instant::now(),
            began: Instant::now(),
            looked: None,
        }
    }

    pub(super) fn run(&mut self, settings: BridgeSettings) {
        let (engine, mut rounds) = (Arc::clone(&self.engine), Rounds::default());
        rounds.run(&engine, || self.set_up(settings));
        let beats = tick(BEAT);
        let (inbox, raw, osc, actions) = (
            self.inbox.clone(),
            self.midi.raw.1.clone(),
            self.osc.heard.1.clone(),
            self.actions.1.clone(),
        );
        // A key that fails, or a controller that sends nonsense, costs only itself.
        let mut round = || {
            let s = &self.settings;
            let any =
                s.osc.on || s.midi.on || s.mtc.on || s.serial.on || s.radio.on || s.console.on;
            // Nothing to do while all is off.
            let beat = if any { beats.clone() } else { never() };
            select! {
                recv(inbox) -> order => match order {
                    Ok(Order::Settings(settings)) => self.set_up(*settings),
                    Ok(Order::Learn(key)) => self.midi.router.learn(key),
                    Ok(Order::ConsoleNames) => self.console.take_all(&self.engine),
                    Ok(Order::End(done)) => {
                        self.close_midi();
                        self.mtc_port = None;
                        self.osc.server = None;
                        self.serial = None;
                        let _ = done.send(());
                        return ControlFlow::Break(());
                    }
                    #[cfg(test)]
                    Ok(Order::Fail) => panic!("a fault"),
                    Err(_) => return ControlFlow::Break(()),
                },
                recv(raw) -> raw => if let Ok(raw) = raw { self.midi_came(&raw) },
                recv(osc) -> event => if let Ok(event) = event {
                    self.tell(|s| &mut s.osc, |h| h.heard = Some(in_words(&event.action)));
                    self.act(event.action);
                },
                recv(actions) -> action => if let Ok(action) = action { self.act(action) },
                recv(beat) -> _ => self.beat(),
            }
            ControlFlow::Continue(())
        };
        while rounds.run(&engine, &mut round) != Some(ControlFlow::Break(())) {
            std::thread::sleep(rounds.rest());
        }
    }

    fn tell(&self, whose: fn(&mut BridgeStatus) -> &mut Health, f: impl FnOnce(&mut Health)) {
        if let Ok(mut s) = self.status.lock() {
            f(whose(&mut s));
        }
    }

    fn set_up(&mut self, new: BridgeSettings) {
        let old = std::mem::replace(&mut self.settings, new);
        let new = self.settings.clone();
        let first = self.looked.is_none();
        if first || old.osc != new.osc {
            let health = self.osc.open(&new.osc);
            self.tell(|s| &mut s.osc, |h| *h = health);
        }
        let ports = |m: &super::MidiSettings| (m.on, m.input.clone(), m.output.clone(), m.mackie);
        if first || old.mtc != new.mtc {
            self.mtc_port = None;
            mtc_in::lock(&self.mtc).switch(new.mtc.on);
            self.tell(|s| &mut s.mtc, |h| *h = Health::default());
        }
        if first || ports(&old.midi) != ports(&new.midi) || shares_port(&old) != shares_port(&new) {
            self.close_midi();
            self.tell(|s| &mut s.midi, |h| *h = Health::default());
        }
        if old.midi.keys != new.midi.keys {
            let learning = self.midi.router.learning();
            self.midi.router = MidiRouter::new(new.midi.keys.clone());
            self.midi.router.learn(learning);
        }
        if first || old.serial != new.serial {
            self.serial = None;
            let watched = new.serial.on.then(|| {
                let to = self.actions.0.clone();
                serial::watch(new.serial.clone(), to)
            });
            let problem = watched.as_ref().and_then(|w| w.as_ref().err().cloned());
            self.serial = watched.and_then(Result::ok);
            self.tell(
                |s| &mut s.serial,
                |h| {
                    *h = Health {
                        problem,
                        ..Health::default()
                    }
                },
            );
        }
        if first || old.radio != new.radio {
            self.radio.set_up(&new.radio);
        }
        if first || old.console != new.console {
            self.console.set_up(&new.console, self.actions.0.clone());
            // Let go what the old connection held.
            self.console.follow(&self.engine);
        }
        self.look();
    }

    fn close_midi(&mut self) {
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
    fn look(&mut self) {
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
    fn look_for_timecode(&mut self, inputs: &[String]) {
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

    fn look_for_controller(&mut self, inputs: &[String], outputs: &[String]) {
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

    fn midi_came(&mut self, raw: &[u8]) {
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

    fn surface_key(&mut self, msg: &MidiMessage) {
        let ms = self.began.elapsed().as_millis() as u64;
        let action = self.midi.surface.handle(msg, &self.midi.shown, ms);
        if let Some(action) = action {
            self.act(action);
        }
    }

    fn act(&mut self, action: ControlAction) {
        match action {
            // A hand on a fader sends hundreds a second. The next beat takes the last one.
            ControlAction::SetTrackGain { track, gain_db } => {
                self.faders.insert(track, gain_db);
            }
            other => {
                // First where the faders are, then the key.
                self.move_faders();
                SharedEngine::act(&self.engine, other);
            }
        }
    }

    fn move_faders(&mut self) {
        let moved = std::mem::take(&mut self.faders);
        let due = self.redrawn.elapsed() > REDRAW;
        if moved.is_empty() && !(self.to_redraw && due) {
            return;
        }
        let mut g = lock(&self.engine);
        self.to_redraw |= !moved.is_empty();
        for (track, gain_db) in moved {
            // A strip without a track does nothing.
            let _ = g.set_mix_send(&TrackMixSendPatchDto {
                fader_db: Some(gain_db),
                ..TrackMixSendPatchDto::of(track)
            });
        }
        if self.to_redraw && due {
            // The screen reads everything again: not for every step of a fader.
            g.bump_state_rev();
            (self.to_redraw, self.redrawn) = (false, Instant::now());
        }
    }

    fn beat(&mut self) {
        self.move_faders();
        if self.looked.is_none_or(|t| t.elapsed() > LOOK_AGAIN) {
            self.look();
        }
        let (status, shown) = what_to_show(&lock(&self.engine));
        if self.settings.mtc.on {
            let heard = mtc_in::lock(&self.mtc).heard(Instant::now());
            self.tell(|s| &mut s.mtc, |h| h.heard = heard);
        }
        if let Some(port) = &self.serial {
            if let Ok(mut t) = port.tally.lock() {
                *t = (
                    status.recording,
                    status.slate_active,
                    status.private_line_active,
                );
            }
            if let Ok(h) = port.health.lock() {
                self.tell(|s| &mut s.serial, |shown| shown.clone_from(&h));
            }
        }
        self.console.follow(&self.engine);
        self.osc.tell(&status);
        self.midi.shown = shown;
        if self.radio.look(&self.engine, &self.midi.shown.strips) {
            if let Ok(mut s) = self.status.lock() {
                s.radio = self.radio.status();
                s.radio_tracks = self.radio.tracks().to_vec();
            }
        }
        if self.console.look(&self.engine) {
            if let Ok(mut s) = self.status.lock() {
                s.console = self.console.status();
                s.console_colors = self.console.colors().to_vec();
            }
        }
        self.show_on_surface();
    }

    fn show_on_surface(&mut self) {
        let midi = &mut self.midi;
        let Some(out) = &mut midi.output else {
            return;
        };
        let ms = self.began.elapsed().as_millis() as u64;
        for message in midi.surface.feedback(&midi.shown, ms) {
            if out.send(&message).is_err() {
                // Gone or stuck: `look` opens it again and tells it everything.
                midi.output = None;
                return;
            }
        }
    }
}

/// The controller and the timecode come through the same port.
fn shares_port(s: &BridgeSettings) -> bool {
    s.midi.on && s.mtc.on && s.mtc.input.is_some() && s.mtc.input == s.midi.input
}

fn what_to_show(engine: &DesktopEngine) -> (ControlStatus, SurfaceState) {
    let status = build_control_status(engine);
    let sends = engine.audio_out.snapshot().track_sends;
    let strips = engine.state.tracks.iter().map(|t| {
        let send = sends.get(t.index);
        StripState {
            name: t.name.clone(),
            fader_db: send.map_or(0.0, |s| s.fader_db),
            armed: t.armed,
            solo: t.solo,
            mute: send.map_or(t.mute, |s| s.mute),
        }
    });
    let shown = SurfaceState {
        recording: status.recording,
        timecode: status.timecode.clone(),
        strips: strips.collect(),
    };
    (status, shown)
}

fn in_words(action: &ControlAction) -> String {
    format!("{action:?}")
}

#[cfg(test)]
#[path = "bridges_tests.rs"]
mod tests;

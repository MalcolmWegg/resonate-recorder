//! The console, by way of Mixing Station: names, colours, the patch, dead lines, changes in a
//! take, headphones and keys. Each can be switched off. A thread of its own listens
//! (`console_wire`); this part brings what it hears to the recorder.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use rr_control::{ConsoleChannel, ConsolePort, ConsoleWants, ControlAction};
use serde::{Deserialize, Serialize};

use super::console_wire::{listen, KeyKind, KeyStatus, Lights, Listening, Order};
use super::dead_lines::{DeadLines, Line, BANNER_DEAD_LINE};
use super::Health;
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::seed::{build_default_tracks, plain_name};
use crate::cart::types::TrackDto;
use crate::system::screen;
use crate::system::stay_alive::lock;

const LOOK_AGAIN: Duration = Duration::from_secs(1);

pub type Channels = BTreeMap<usize, ConsoleChannel>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConsoleSettings {
    pub on: bool,
    /// Of the computer Mixing Station runs on: `address` or `address:port`.
    pub address: String,
    pub names: bool,
    pub colors: bool,
    /// The output port of the console that goes to the recorder. `None` = the channels come in
    /// order, without looking at the patch.
    pub port: Option<usize>,
    /// The output of that port that is input 1.
    pub first_output: usize,
    /// In order: the console channel that comes in at input 1.
    pub first: usize,
    /// Tell when the console has sound and the recorder gets none.
    pub dead_lines: bool,
    /// Note in the take when a preamp is changed while it rolls.
    pub changes: bool,
    /// A channel listened to on the console is also heard in the cart's headphones.
    pub follow_solo: bool,
    /// A talkback key of the console is SLATE.
    pub talk_slate: bool,
    /// The mute groups (from 1) that soft keys switch as keys of the recorder. 0 = none.
    pub rec_group: usize,
    pub circle_group: usize,
    pub false_group: usize,
    pub wild_group: usize,
}

impl Default for ConsoleSettings {
    fn default() -> Self {
        Self {
            on: false,
            address: "127.0.0.1".into(),
            names: true,
            colors: true,
            port: None,
            first_output: 1,
            first: 1,
            dead_lines: true,
            changes: true,
            follow_solo: false,
            talk_slate: false,
            rec_group: 0,
            circle_group: 0,
            false_group: 0,
            wild_group: 0,
        }
    }
}

impl ConsoleSettings {
    /// A group can only be one key: the first one gets it.
    fn keys(&self) -> Vec<(KeyKind, usize)> {
        let mut taken = BTreeSet::from([0]);
        let all = [
            (KeyKind::Rec, self.rec_group),
            (KeyKind::Circle, self.circle_group),
            (KeyKind::FalseTake, self.false_group),
            (KeyKind::Wild, self.wild_group),
        ];
        let free = all.into_iter().filter(|(_, group)| taken.insert(*group));
        free.collect()
    }

    fn wants(&self) -> ConsoleWants {
        ConsoleWants {
            groups: self.keys().iter().map(|(_, group)| *group).collect(),
            port: self.port,
            levels: self.dead_lines,
            inputs: self.changes,
            solo: self.follow_solo,
            talkback: self.talk_slate,
        }
    }
}

/// What the console sends to a track, for the settings page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchLine {
    pub input: usize,
    pub track: String,
    /// `None` = nothing that is a channel.
    pub channel: Option<usize>,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStatus {
    pub health: Health,
    pub model: Option<String>,
    /// How many input channels it has, and how many of them have a name.
    pub inputs: usize,
    pub named: usize,
    pub keys: Vec<KeyStatus>,
    /// Where it gives out sound, to choose one.
    pub ports: Vec<ConsolePort>,
    pub patch: Vec<PatchLine>,
    #[serde(skip)]
    pub(super) channels: Arc<Channels>,
    /// The channel each output of the chosen port gives out.
    #[serde(skip)]
    pub(super) outputs: Arc<Vec<Option<usize>>>,
    #[serde(skip)]
    pub(super) levels: Vec<f32>,
    #[serde(skip)]
    pub(super) talks: Option<bool>,
}

/// The colour a track has on the console.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackColor {
    pub track: usize,
    pub color: &'static str,
}

#[derive(Default)]
pub struct Console {
    listening: Option<Listening>,
    settings: ConsoleSettings,
    lights: Arc<Lights>,
    act: Option<Sender<ControlAction>>,
    looked: Option<Instant>,
    /// Names that came from the console: they follow it until somebody types another.
    filled: BTreeMap<usize, String>,
    shown: Vec<TrackColor>,
    patch: Vec<PatchLine>,
    dead: DeadLines,
    dead_told: Option<String>,
    /// The channels as they were when the recorder was told last.
    seen: Arc<Channels>,
    model: Option<String>,
    /// The tracks that are listened to there.
    soloed: BTreeSet<usize>,
    /// The talkback key as it was, and whether SLATE is held because of it.
    talked: Option<bool>,
    slating: bool,
}

impl Console {
    pub fn set_up(&mut self, new: &ConsoleSettings, act: Sender<ControlAction>) {
        self.listening = None;
        self.settings = new.clone();
        self.looked = None;
        self.patch.clear();
        self.act = Some(act.clone());
        if new.on {
            self.listening = Some(listen(Order {
                address: new.address.clone(),
                wants: new.wants(),
                keys: new.keys(),
                lights: Arc::clone(&self.lights),
                act,
            }));
        }
    }

    pub fn status(&self) -> ConsoleStatus {
        let status = self.listening.as_ref().and_then(|l| l.status.lock().ok());
        let mut status = status.map(|s| s.clone()).unwrap_or_default();
        status.patch.clone_from(&self.patch);
        status
    }

    pub fn colors(&self) -> &[TrackColor] {
        &self.shown
    }

    /// Often: what must not wait for a second.
    pub fn follow(&mut self, engine: &Mutex<DesktopEngine>) {
        let status = self.status();
        let mut g = lock(engine);
        self.show_lights(&g);
        if !Arc::ptr_eq(&self.seen, &status.channels) {
            if status.model.is_some() && status.model != self.model {
                g.console_log.forget();
                self.model.clone_from(&status.model);
            }
            g.console_log.see(&status.channels, Instant::now());
            self.listen_along(&mut g, &status);
            self.seen = Arc::clone(&status.channels);
        }
        self.look_for_dead_lines(&mut g, &status);
        drop(g);
        self.slate(status.talks);
    }

    fn show_lights(&self, engine: &DesktopEngine) {
        let (rolling, newest) = (engine.is_recording(), engine.state.takes.first());
        let lights = &self.lights;
        lights.rolling.store(rolling, Ordering::SeqCst);
        let circled = newest.is_some_and(|t| t.circled);
        lights.circled.store(circled, Ordering::SeqCst);
        // While it rolls the key means the take that rolls.
        let false_take = !rolling && newest.is_some_and(|t| t.false_take);
        lights.false_take.store(false_take, Ordering::SeqCst);
        lights.wild.store(engine.state.wild_armed, Ordering::SeqCst);
    }

    /// PFL here what was just soloed there, and let go what was let go there. What is pressed
    /// here stays.
    fn listen_along(&mut self, g: &mut DesktopEngine, status: &ConsoleStatus) {
        let soloed = |t: &TrackDto| {
            let number = self.number_of(t, status)?;
            Some(status.channels.get(&number)?.solo)
        };
        let tracks = g.state.tracks.iter().enumerate();
        let on = tracks.filter(|(_, t)| soloed(t) == Some(true));
        let now: BTreeSet<usize> = on.map(|(i, _)| i).collect();
        let mut changed = false;
        for i in now.symmetric_difference(&self.soloed) {
            if let Some(t) = g.state.tracks.get_mut(*i) {
                changed |= t.pfl != now.contains(i);
                t.pfl = now.contains(i);
            }
        }
        self.soloed = now;
        if changed {
            g.bump_state_rev();
        }
    }

    fn look_for_dead_lines(&mut self, g: &mut DesktopEngine, status: &ConsoleStatus) {
        let now = Instant::now();
        if !self.dead.is_due(now) {
            return;
        }
        let mut lines = Vec::new();
        if g.audio.live_active && status.health.connected {
            for (track, t) in g.state.tracks.iter().enumerate().filter(|(_, t)| t.armed) {
                let line = self.number_of(t, status).and_then(|number| {
                    Some(Line {
                        track,
                        called: format!("{} (CHANNEL {number})", t.name),
                        open: status.channels.get(&number)?.open,
                        there: *status.levels.get(number - 1)?,
                        here: *g.meters.input_peaks().get(t.input_source?)?,
                    })
                });
                lines.extend(line);
            }
        }
        let text = self.dead.look(now, lines);
        if text != self.dead_told {
            match &text {
                Some(t) => g.push_banner("CRITICAL", BANNER_DEAD_LINE, t),
                None => g.clear_banner(BANNER_DEAD_LINE),
            }
            self.dead_told = text;
        }
    }

    /// SLATE follows the talkback key. One that is held when the console connects does nothing.
    fn slate(&mut self, talks: Option<bool>) {
        let pressed = talks == Some(true) && self.talked == Some(false);
        let active = pressed || (self.slating && talks == Some(true));
        self.talked = talks;
        if active != self.slating {
            self.slating = active;
            if let Some(act) = &self.act {
                let _ = act.send(ControlAction::SlatePtt { active });
            }
        }
    }

    /// Once a second: give tracks without a name of their own the console's. `true` = looked.
    pub fn look(&mut self, engine: &Mutex<DesktopEngine>) -> bool {
        if self.looked.is_some_and(|t| t.elapsed() < LOOK_AGAIN) {
            return false;
        }
        self.looked = Some(Instant::now());
        self.bring(engine, false);
        true
    }

    /// Give all tracks the console's names, also those that were typed.
    pub fn take_all(&mut self, engine: &Mutex<DesktopEngine>) {
        self.bring(engine, true);
    }

    fn bring(&mut self, engine: &Mutex<DesktopEngine>, all: bool) {
        let status = self.status();
        if status.channels.is_empty() {
            // Gone for a moment or for good: the tracks keep what they have.
            return;
        }
        let mut g = lock(engine);
        if g.is_recording() {
            return;
        }
        let new = match self.settings.names || all {
            true => self.new_names(&g.state.tracks, &status, all),
            false => Vec::new(),
        };
        for (track, name) in &new {
            if let Some(t) = g.state.tracks.get_mut(*track) {
                t.name.clone_from(name);
            }
        }
        let colors = self.colors_of(&g.state.tracks, &status);
        self.patch = self.patch_of(&g.state.tracks, &status);
        let numbers = g.state.tracks.iter().enumerate();
        let numbers = numbers.filter_map(|(i, t)| Some((i, self.number_of(t, &status)?)));
        g.console_log.channels = numbers.collect();
        if !new.is_empty() {
            g.bump_state_rev();
        }
        drop(g);
        self.filled.extend(new);
        if colors != self.shown {
            screen::tell("console-colors", &colors);
            self.shown = colors;
        }
    }

    /// The console's channel (from 1) at the input of a track. A mix, timecode and the slate
    /// have none.
    fn number_of(&self, t: &TrackDto, status: &ConsoleStatus) -> Option<usize> {
        if t.role == "MIX" || t.ltc_channel || t.slate {
            return None;
        }
        let input = t.input_source?;
        let number = match self.settings.port {
            None => input + self.settings.first.max(1),
            Some(_) => {
                let output = input + self.settings.first_output.max(1) - 1;
                status.outputs.get(output).copied().flatten()?
            }
        };
        status.channels.contains_key(&number).then_some(number)
    }

    fn channel_of<'a>(
        &self,
        t: &TrackDto,
        status: &'a ConsoleStatus,
    ) -> Option<&'a ConsoleChannel> {
        let channel = status.channels.get(&self.number_of(t, status)?)?;
        (!channel.name.is_empty()).then_some(channel)
    }

    fn patch_of(&self, tracks: &[TrackDto], status: &ConsoleStatus) -> Vec<PatchLine> {
        let line = |t: &TrackDto| {
            let channel = self.number_of(t, status);
            let name = channel.and_then(|n| status.channels.get(&n));
            let nothing = t.role == "MIX" || t.ltc_channel || t.slate;
            Some(PatchLine {
                input: t.input_source.filter(|_| !nothing)? + 1,
                track: t.name.clone(),
                channel,
                name: name.map(|c| c.name.clone()).unwrap_or_default(),
            })
        };
        tracks.iter().filter_map(line).collect()
    }

    fn new_names(
        &self,
        tracks: &[TrackDto],
        status: &ConsoleStatus,
        all: bool,
    ) -> Vec<(usize, String)> {
        let usual = build_default_tracks(tracks.len());
        let new = tracks.iter().enumerate().filter_map(|(i, t)| {
            let name = &self.channel_of(t, status)?.name;
            let nobody_typed_it = t.name.trim().is_empty()
                || usual.get(i).is_some_and(|u| u.name == t.name)
                || t.name == plain_name(i)
                || self.filled.get(&i) == Some(&t.name);
            (*name != t.name && (all || nobody_typed_it)).then(|| (i, name.clone()))
        });
        new.collect()
    }

    /// Only of tracks that are called as on the console.
    fn colors_of(&self, tracks: &[TrackDto], status: &ConsoleStatus) -> Vec<TrackColor> {
        let color = |(track, t): (usize, &TrackDto)| {
            let channel = self.channel_of(t, status)?;
            let color = channel.color.filter(|_| channel.name == t.name)?;
            Some(TrackColor { track, color })
        };
        let all = tracks.iter().enumerate().filter(|_| self.settings.colors);
        all.filter_map(color).collect()
    }
}

#[cfg(test)]
#[path = "console_tests.rs"]
mod tests;

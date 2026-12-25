//! A control surface in Mackie Control mode: eight strips at a time of all tracks, with motor
//! faders, key lights, names and timecode.

use std::collections::HashMap;

use crate::command::ControlAction;
use crate::midi::MidiMessage;

pub const STRIPS: usize = 8;
/// A fader is left alone for this long after the hand moved it (not every one tells of a touch).
const HANDS_OFF_MS: u64 = 600;
/// Where the numbers printed next to a fader are: share of its way, dB.
const SCALE: [(f32, f32); 10] = [
    (0.0, -96.0),
    (0.03, -60.0),
    (0.11, -40.0),
    (0.22, -30.0),
    (0.35, -20.0),
    (0.50, -10.0),
    (0.63, -5.0),
    (0.76, 0.0),
    (0.88, 5.0),
    (1.0, 10.0),
];
const FULL: f32 = 16_383.0;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StripState {
    pub name: String,
    pub fader_db: f32,
    pub armed: bool,
    pub solo: bool,
    pub mute: bool,
}

/// What the surface shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SurfaceState {
    pub recording: bool,
    pub timecode: String,
    pub strips: Vec<StripState>,
}

#[derive(Debug, Default)]
pub struct MackieSurface {
    /// The track on the first strip.
    first: usize,
    touched: [bool; STRIPS],
    moved_ms: [Option<u64>; STRIPS],
    /// What every light, fader and character has been sent last.
    sent: HashMap<Vec<u8>, Vec<u8>>,
}

impl MackieSurface {
    pub fn first_track(&self) -> usize {
        self.first
    }

    /// The surface was plugged in again: it has to be told everything.
    pub fn forget(&mut self) {
        *self = Self {
            first: self.first,
            ..Self::default()
        };
    }

    /// A key or fader. `state` is what the surface shows: its keys turn over what is lit.
    pub fn handle(
        &mut self,
        msg: &MidiMessage,
        state: &SurfaceState,
        now_ms: u64,
    ) -> Option<ControlAction> {
        match *msg {
            MidiMessage::NoteOn {
                channel: 0, note, ..
            } => self.key(note, state),
            MidiMessage::NoteOff {
                channel: 0, note, ..
            } => {
                if let Some(t) = self.touched.get_mut(usize::from(note).wrapping_sub(0x68)) {
                    *t = false;
                }
                None
            }
            MidiMessage::PitchBend { channel, value } => {
                let strip = usize::from(channel);
                *self.moved_ms.get_mut(strip)? = Some(now_ms);
                // Where the hand left it is where it is.
                self.sent.remove(&vec![0xE0 | channel]);
                let track = self.first + strip;
                state.strips.get(track)?;
                Some(ControlAction::SetTrackGain {
                    track,
                    gain_db: fader_to_db(value),
                })
            }
            _ => None,
        }
    }

    fn key(&mut self, note: u8, state: &SurfaceState) -> Option<ControlAction> {
        let track = self.first + usize::from(note % 8);
        let strip = || state.strips.get(track);
        match note {
            0x00..=0x07 => strip().map(|s| ControlAction::SetTrackArm {
                track,
                armed: !s.armed,
            }),
            0x08..=0x0F => strip().map(|s| ControlAction::SetTrackSolo {
                track,
                solo: !s.solo,
            }),
            0x10..=0x17 => strip().map(|s| ControlAction::SetTrackMute {
                track,
                mute: !s.mute,
            }),
            0x2E => self.go_to(self.first.saturating_sub(STRIPS), state),
            0x2F => self.go_to(self.first + STRIPS, state),
            0x30 => self.go_to(self.first.saturating_sub(1), state),
            0x31 => self.go_to(self.first + 1, state),
            0x5D => Some(ControlAction::Stop),
            0x5F => Some(ControlAction::Record),
            0x68..=0x6F => {
                self.touched[usize::from(note - 0x68)] = true;
                None
            }
            _ => None,
        }
    }

    fn go_to(&mut self, first: usize, state: &SurfaceState) -> Option<ControlAction> {
        self.first = first.min(state.strips.len().saturating_sub(STRIPS));
        self.moved_ms = [None; STRIPS];
        None
    }

    /// What has to be sent so that the surface shows `state`: only what is different.
    pub fn feedback(&mut self, state: &SurfaceState, now_ms: u64) -> Vec<Vec<u8>> {
        self.first = self.first.min(state.strips.len().saturating_sub(STRIPS));
        let mut out = Vec::new();
        self.light(&mut out, 0x5F, state.recording);
        self.light(&mut out, 0x5D, !state.recording);
        let nothing = StripState {
            fader_db: SCALE[0].1,
            ..StripState::default()
        };
        for i in 0..STRIPS {
            let track = self.first + i;
            let shown = state.strips.get(track);
            let s = shown.unwrap_or(&nothing);
            let ch = i as u8;
            self.light(&mut out, ch, s.armed);
            self.light(&mut out, 0x08 + ch, s.solo);
            self.light(&mut out, 0x10 + ch, s.mute);
            let moving = self.moved_ms[i].is_some_and(|t| now_ms.saturating_sub(t) < HANDS_OFF_MS);
            if !self.touched[i] && !moving {
                let at = db_to_fader(s.fader_db);
                let to = vec![(at & 0x7F) as u8, (at >> 7) as u8];
                self.send(&mut out, vec![0xE0 | ch], to);
            }
            let number = shown.map(|_| (track + 1).to_string()).unwrap_or_default();
            self.write(&mut out, i * 7, &s.name);
            self.write(&mut out, 0x38 + i * 7, &number);
        }
        for (i, digit) in time_digits(&state.timecode).into_iter().enumerate() {
            self.send(&mut out, vec![0xB0, 0x40 + i as u8], vec![digit]);
        }
        out
    }

    fn light(&mut self, out: &mut Vec<Vec<u8>>, note: u8, on: bool) {
        self.send(out, vec![0x90, note], vec![if on { 0x7F } else { 0 }]);
    }

    /// One cell of the display: six characters and a gap.
    fn write(&mut self, out: &mut Vec<Vec<u8>>, at: usize, text: &str) {
        let plain = |c: char| {
            if (' '..='~').contains(&c) {
                c as u8
            } else {
                b'?'
            }
        };
        let mut cell: Vec<u8> = text.chars().take(6).map(plain).collect();
        cell.resize(7, b' ');
        cell.push(0xF7);
        let head = vec![0xF0, 0x00, 0x00, 0x66, 0x14, 0x12, at as u8];
        self.send(out, head, cell);
    }

    fn send(&mut self, out: &mut Vec<Vec<u8>>, what: Vec<u8>, value: Vec<u8>) {
        if self.sent.get(&what) != Some(&value) {
            out.push([what.as_slice(), value.as_slice()].concat());
            self.sent.insert(what, value);
        }
    }
}

/// The ten digits of the time display from the right. Its groups are 3, 2, 2 and 3 digits wide,
/// so the frames have an empty place before them.
fn time_digits(timecode: &str) -> [u8; 10] {
    let mut places = [b' '; 10];
    let digits = timecode.bytes().rev().filter(u8::is_ascii_digit);
    for (i, d) in digits.take(8).enumerate() {
        places[if i < 2 { i } else { i + 1 }] = d;
    }
    places
}

fn fader_to_db(value: u16) -> f32 {
    between(f32::from(value.min(16_383)) / FULL, |p| p.0, |p| p.1)
}

fn db_to_fader(db: f32) -> u16 {
    let db = if db.is_finite() { db } else { SCALE[0].1 };
    (between(db, |p| p.1, |p| p.0) * FULL).round() as u16
}

/// Along `SCALE`, straight between two of its points.
fn between(x: f32, from: fn(&(f32, f32)) -> f32, to: fn(&(f32, f32)) -> f32) -> f32 {
    for pair in SCALE.windows(2) {
        let ((a, b), (from_y, to_y)) = (
            (from(&pair[0]), from(&pair[1])),
            (to(&pair[0]), to(&pair[1])),
        );
        if x <= b {
            return from_y + (to_y - from_y) * ((x - a) / (b - a)).clamp(0.0, 1.0);
        }
    }
    to(&SCALE[SCALE.len() - 1])
}

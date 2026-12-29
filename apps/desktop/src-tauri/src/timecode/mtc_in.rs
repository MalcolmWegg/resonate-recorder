//! Timecode over MIDI, made to look like LTC: a timecode, and the capture frame it began at.
//! Everything behind that (follow, jam, AUTO-ROLL, warnings) is the same for both.
//!
//! MIDI messages come late by a varying amount, never early. So of all that came in the last two
//! seconds, the one that came earliest says where the timecode really is.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rr_timecode::{FrameRate, MtcReader, MtcTime, Timecode, UserBits};
use serde::{Deserialize, Serialize};

use crate::audio::live_dsp_bridge::{LiveLtcSnapshot, LtcAnchor, LtcRate};
use crate::timecode::tc_engine::TapPos;

/// Stands for "over MIDI" where LTC has the number of an input.
pub const MIDI_CHANNEL: usize = usize::MAX;
/// As long as for LTC.
const FRESH: Duration = Duration::from_millis(1500);
/// Sets of eight that are compared: two seconds at 24 frames.
const SETS: usize = 24;
/// Frames one set of eight takes.
const STEP: i64 = 2;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MtcSettings {
    pub on: bool,
    pub input: Option<String>,
}

pub type SharedMtc = Arc<Mutex<MtcIn>>;

/// A fault elsewhere while this was locked costs at most one timecode.
pub fn lock(mtc: &Mutex<MtcIn>) -> MutexGuard<'_, MtcIn> {
    mtc.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct MtcIn {
    on: bool,
    project: FrameRate,
    reader: MtcReader,
    zero: Instant,
    /// When each quarter frame of this set came.
    came: [Instant; 8],
    /// The last whole set, and when it was complete.
    last: Option<(MtcTime, Instant)>,
    /// Frames counted since this run of timecode began.
    count: i64,
    /// For each set, the moment (seconds after `zero`) at which `count` was 0.
    began: VecDeque<f64>,
    /// The newest set as LTC, worked out once so that it does not wobble. In which stream.
    anchor: Option<(LtcAnchor, u32)>,
}

impl Default for MtcIn {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            on: false,
            project: FrameRate::Fps23_976,
            reader: MtcReader::default(),
            zero: now,
            came: [now; 8],
            last: None,
            count: 0,
            began: VecDeque::with_capacity(SETS + 1),
            anchor: None,
        }
    }
}

impl MtcIn {
    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn switch(&mut self, on: bool) {
        *self = Self {
            on,
            project: self.project,
            ..Self::default()
        };
    }

    /// The last timecode that came, for the settings page.
    pub fn heard(&self, now: Instant) -> Option<String> {
        let (time, at) = self.last?;
        let fresh = now.saturating_duration_since(at) < FRESH;
        let text = time.tc.format(time.rate);
        fresh.then(|| format!("{text} at {}", time.rate.label()))
    }

    /// One MIDI message, in the thread of the MIDI port.
    pub fn message(&mut self, message: &[u8], now: Instant) {
        let Some(piece) = self.reader.read(message) else {
            return;
        };
        self.came[usize::from(piece)] = now;
        if piece < 7 {
            return;
        }
        let Some(time) = self.reader.time(self.project) else {
            return;
        };
        let spf = 1.0 / time.rate.exact_fps_f64();
        // Where the first quarter frame lies, by the one of the eight that was least late.
        let first = (0u32..).zip(&self.came).map(|(i, at)| {
            at.saturating_duration_since(self.zero).as_secs_f64() - f64::from(i) * spf / 4.0
        });
        let first = first.fold(f64::INFINITY, f64::min);
        let goes_on = self.last.is_some_and(|(l, _)| {
            l.rate == time.rate
                && Timecode::signed_frame_delta(l.tc, time.tc, time.rate) == Ok(STEP)
        });
        let count = self.count + STEP;
        let began = first - count as f64 * spf;
        let near = self.began.back().is_some_and(|b| (b - began).abs() < spf);
        if goes_on && near {
            self.count = count;
            self.began.push_back(began);
            if self.began.len() > SETS {
                self.began.pop_front();
            }
        } else {
            self.count = 0;
            self.began.clear();
            self.began.push_back(first);
        }
        self.last = Some((time, now));
        self.anchor = None;
    }

    /// What the LTC input would show, had this come as LTC.
    pub fn as_ltc(&mut self, project: FrameRate, pos: Option<TapPos>) -> LiveLtcSnapshot {
        if project != self.project {
            self.project = project;
            self.last = None;
            self.anchor = None;
        }
        let last = self.last.filter(|(_, at)| at.elapsed() < FRESH);
        let pos = pos.filter(|p| p.live);
        if self
            .anchor
            .is_none_or(|(_, stream)| pos.is_none_or(|p| p.generation != stream))
        {
            self.anchor = last.zip(pos).and_then(|((time, _), pos)| {
                Some((self.place(time, project, &pos)?, pos.generation))
            });
        }
        LiveLtcSnapshot {
            anchor: self.anchor.map(|(a, _)| a).filter(|_| last.is_some()),
            rate: last.map(|(time, _)| LtcRate {
                fps: time.rate.exact_fps_f64(),
                drop_frame: time.rate.is_drop_frame(),
            }),
            locked: last.is_some(),
            channel_index: Some(MIDI_CHANNEL),
            buffered_secs: 0,
        }
    }

    fn place(&self, time: MtcTime, project: FrameRate, pos: &TapPos) -> Option<LtcAnchor> {
        time.tc.validate(project).ok()?;
        let began = self.began.iter().copied().fold(f64::INFINITY, f64::min);
        let at = began + self.count as f64 / time.rate.exact_fps_f64();
        let here = pos.at.saturating_duration_since(self.zero).as_secs_f64();
        let abs = pos.abs as f64 + (at - here) * f64::from(pos.sample_rate);
        (abs >= 0.0).then(|| LtcAnchor {
            tc: time.tc,
            rate: project,
            abs_frame: abs.round() as u64,
            user_bits: UserBits::ZERO,
        })
    }
}

#[cfg(test)]
#[path = "mtc_in_tests.rs"]
mod tests;

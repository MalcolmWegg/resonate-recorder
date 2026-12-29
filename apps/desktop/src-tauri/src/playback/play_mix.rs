//! Playback that goes out of the cart's own outputs, together with the mix buses: takes, songs,
//! pads, click and thumper. It is added to what HW OUT plays anyway, so nothing is opened for
//! it, also not while a take rolls.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use rr_timecode::{FrameRate, LtcShape};
use serde::Serialize;

/// Nothing starts or ends with a click.
const FADE_SECS: f64 = 0.005;
/// Longest fade that somebody can ask for.
const MAX_FADE_SECS: f64 = 30.0;
/// A song can be started this long before its beginning.
const MAX_LEAD_SECS: f64 = 60.0;
/// As loud as LTC OUT.
const TC_LEVEL: f32 = 0.35;

/// A sound that is in memory.
#[derive(Debug, Default)]
pub struct Pcm {
    pub data: Vec<i16>,
    pub channels: usize,
    pub rate: u32,
}

impl Pcm {
    fn frames(&self) -> usize {
        self.data.len() / self.channels.max(1)
    }

    /// Between two samples. `channel` that is not there = the last one.
    fn at(&self, channel: usize, pos: f64) -> f32 {
        let frame = pos as usize;
        let channel = channel.min(self.channels.saturating_sub(1));
        let sample = |f: usize| {
            let s = self.data.get(f * self.channels + channel).copied();
            f32::from(s.unwrap_or(0)) / 32768.0
        };
        let (a, b) = (sample(frame), sample(frame + 1));
        a + (b - a) * (pos - frame as f64) as f32
    }
}

/// Channel of the sound, output (from 0).
pub type Way = (usize, usize);

enum Sound {
    Memory {
        pcm: Arc<Pcm>,
        /// In frames of the sound.
        pos: f64,
        /// 1 = as it was recorded.
        speed: f64,
        repeat: Option<(f64, f64)>,
        ways: Vec<Way>,
        tc: Option<Box<(SongTc, LtcShape)>>,
    },
    /// Frames for all outputs, at their rate. It ends when nobody sends any more.
    Stream {
        rx: Receiver<Vec<f32>>,
        waiting: VecDeque<f32>,
        ended: Arc<AtomicBool>,
    },
}

struct Voice {
    name: String,
    sound: Sound,
    /// 0..1, and where it is going.
    level: f64,
    /// How long it takes from nothing to full, or back.
    fade_secs: f64,
    leaving: bool,
    over: bool,
}

impl Voice {
    fn new(name: &str, sound: Sound) -> Self {
        Self {
            name: name.to_owned(),
            sound,
            level: 0.0,
            fade_secs: FADE_SECS,
            leaving: false,
            over: false,
        }
    }

    fn leave(&mut self, secs: f64) {
        self.fade_secs = if self.leaving {
            self.fade_secs.min(secs)
        } else {
            secs
        };
        self.leaving = true;
    }

    fn add_to(&mut self, out: &mut [f32], channels: usize, rate: u32) {
        let step = 1.0 / (self.fade_secs * f64::from(rate));
        // Of two that change places, only the new one gives timecode.
        let swift = self.fade_secs <= FADE_SECS;
        let with_tc = !(self.leaving && swift);
        for frame in out.chunks_exact_mut(channels) {
            let to = if self.leaving { 0.0 } else { 1.0 };
            self.level += (to - self.level).clamp(-step, step);
            if self.over || (self.leaving && self.level <= 0.0) {
                self.over = true;
                return;
            }
            // Even to the ear when it takes long.
            let level = if swift {
                self.level
            } else {
                self.level * self.level
            };
            self.over = !self.sound.add_frame(frame, level as f32, rate, with_tc);
        }
    }
}

impl Sound {
    fn say_it_ended(&self) {
        if let Self::Stream { ended, .. } = self {
            ended.store(true, Ordering::Relaxed);
        }
    }

    /// `false` = that was all.
    fn add_frame(&mut self, frame: &mut [f32], level: f32, rate: u32, with_tc: bool) -> bool {
        match self {
            Self::Memory {
                pcm,
                pos,
                speed,
                repeat,
                ways,
                tc,
            } => {
                if let Some((a, b)) = repeat {
                    if *pos >= *b {
                        *pos = *a + (*pos - *a) % (*b - *a);
                    }
                }
                if *pos >= pcm.frames() as f64 {
                    return false;
                }
                let step = *speed * f64::from(pcm.rate) / f64::from(rate.max(1));
                if let Some((tc, shape)) = tc.as_deref_mut().filter(|_| with_tc) {
                    let fps = tc.rate.exact_fps_f64() / f64::from(pcm.rate.max(1));
                    if let Some(out) = frame.get_mut(tc.output) {
                        *out = shape.at(tc.start + *pos * fps, step * fps) * TC_LEVEL;
                    }
                }
                if *pos < 0.0 {
                    *pos += step;
                    return true;
                }
                for (channel, output) in ways {
                    if let Some(out) = frame.get_mut(*output) {
                        *out = (*out + pcm.at(*channel, *pos) * level).clamp(-1.0, 1.0);
                    }
                }
                *pos += step;
                true
            }
            Self::Stream { rx, waiting, ended } => {
                if waiting.is_empty() {
                    match rx.try_recv() {
                        Ok(block) => waiting.extend(block),
                        // The drive is late: a moment of silence.
                        Err(TryRecvError::Empty) => return true,
                        Err(TryRecvError::Disconnected) => {
                            ended.store(true, Ordering::Relaxed);
                            return false;
                        }
                    }
                }
                for out in frame {
                    let sample = waiting.pop_front().unwrap_or(0.0);
                    *out = (*out + sample * level).clamp(-1.0, 1.0);
                }
                true
            }
        }
    }
}

/// Where a sound in memory is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Playing {
    pub name: String,
    pub pos_secs: f64,
}

/// Timecode that goes with a song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SongTc {
    /// At the first sample of the song, in frames since 00:00:00:00.
    pub start: f64,
    pub rate: FrameRate,
    /// From 0. Nothing else goes there.
    pub output: usize,
}

/// How a sound in memory is to be played.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct How {
    /// Less than 0: so long before it begins.
    pub from_secs: f64,
    /// 1 = as it was recorded.
    pub speed: f64,
    pub repeat_secs: Option<(f64, f64)>,
    pub ways: Vec<Way>,
    pub fade_in_secs: f64,
    pub tc: Option<SongTc>,
}

#[derive(Default)]
pub struct PlayMix {
    voices: Vec<Voice>,
}

impl PlayMix {
    /// Start a sound. One of the same name that still plays leaves.
    pub fn play(&mut self, name: &str, pcm: Arc<Pcm>, how: How) {
        self.stop(name);
        let rate = f64::from(pcm.rate);
        let end = pcm.frames() as f64;
        let repeat = how
            .repeat_secs
            .map(|(a, b)| (a * rate, (b * rate).min(end)));
        let sound = Sound::Memory {
            pos: (how.from_secs.max(-MAX_LEAD_SECS) * rate).min(end),
            speed: how.speed.clamp(0.25, 2.0),
            // At least a hundredth of a second: less is no loop.
            repeat: repeat.filter(|(a, b)| b - a > rate / 100.0),
            ways: how.ways,
            tc: how.tc.map(|tc| Box::new((tc, LtcShape::new(tc.rate)))),
            pcm,
        };
        self.voices.push(Voice {
            fade_secs: how.fade_in_secs.clamp(FADE_SECS, MAX_FADE_SECS),
            ..Voice::new(name, sound)
        });
    }

    /// Frames for all outputs, as they come. `ended` is set after the last one.
    pub fn stream(&mut self, name: &str, rx: Receiver<Vec<f32>>, ended: Arc<AtomicBool>) {
        self.stop(name);
        let sound = Sound::Stream {
            rx,
            waiting: VecDeque::new(),
            ended,
        };
        self.voices.push(Voice::new(name, sound));
    }

    pub fn stop(&mut self, name: &str) {
        self.fade_out(name, 0.0);
    }

    /// One that is fading out already may get faster, never slower.
    pub fn fade_out(&mut self, name: &str, secs: f64) {
        self.sweep();
        let secs = secs.clamp(FADE_SECS, MAX_FADE_SECS);
        for v in self.voices.iter_mut().filter(|v| v.name == name) {
            v.leave(secs);
        }
    }

    /// Stop one stream, not a newer one of the same name.
    pub fn stop_stream(&mut self, of: &Arc<AtomicBool>) {
        for v in &mut self.voices {
            if matches!(&v.sound, Sound::Stream { ended, .. } if Arc::ptr_eq(ended, of)) {
                v.leaving = true;
            }
        }
    }

    /// It has faded out: let go of it, so that whoever reads the file for it ends, too.
    pub fn drop_stream(&mut self, of: &Arc<AtomicBool>) {
        self.voices
            .retain(|v| !matches!(&v.sound, Sound::Stream { ended, .. } if Arc::ptr_eq(ended, of)));
    }

    /// Songs, pads, click and thumper. A take goes on.
    pub fn stop_sounds(&mut self) {
        self.sweep();
        let in_memory = |v: &&mut Voice| matches!(v.sound, Sound::Memory { .. });
        for v in self.voices.iter_mut().filter(in_memory) {
            v.leave(FADE_SECS);
        }
    }

    /// The outputs were closed.
    pub fn clear(&mut self) {
        for v in self.voices.drain(..) {
            v.sound.say_it_ended();
        }
    }

    /// The outputs opened again and are not the same: what was made for the old ones ends.
    pub fn end_streams(&mut self) {
        self.voices.retain(|v| {
            let stays = matches!(v.sound, Sound::Memory { .. });
            v.sound.say_it_ended();
            stays
        });
    }

    /// Not in the callback of the sound card: letting go of memory can take a while.
    fn sweep(&mut self) {
        self.voices.retain(|v| !v.over);
    }

    pub fn playing(&mut self) -> Vec<Playing> {
        self.sweep();
        let at = |v: &Voice| match &v.sound {
            Sound::Memory { pcm, pos, .. } if !v.leaving => Some(Playing {
                name: v.name.clone(),
                pos_secs: pos / f64::from(pcm.rate.max(1)),
            }),
            _ => None,
        };
        self.voices.iter().filter_map(at).collect()
    }

    /// Add all that plays to a block for the outputs.
    pub fn add_to(&mut self, out: &mut [f32], channels: usize, rate: u32) {
        if channels == 0 {
            return;
        }
        for v in self.voices.iter_mut().filter(|v| !v.over) {
            v.add_to(out, channels, rate);
        }
    }
}

#[cfg(test)]
#[path = "play_mix_tests.rs"]
mod tests;

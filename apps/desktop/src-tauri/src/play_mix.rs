//! Playback that goes out of the cart's own outputs, together with the mix buses: takes, songs,
//! pads, click and thumper. It is added to what HW OUT plays anyway, so nothing is opened for
//! it, also not while a take rolls.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use serde::Serialize;

/// Nothing starts or ends with a click.
const FADE_SECS: f64 = 0.005;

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
    leaving: bool,
    over: bool,
}

impl Voice {
    fn new(name: &str, sound: Sound) -> Self {
        Self {
            name: name.to_owned(),
            sound,
            level: 0.0,
            leaving: false,
            over: false,
        }
    }

    fn add_to(&mut self, out: &mut [f32], channels: usize, rate: u32) {
        let step = 1.0 / (FADE_SECS * f64::from(rate));
        for frame in out.chunks_exact_mut(channels) {
            let to = if self.leaving { 0.0 } else { 1.0 };
            self.level += (to - self.level).clamp(-step, step);
            if self.over || (self.leaving && self.level <= 0.0) {
                self.over = true;
                return;
            }
            self.over = !self.sound.add_frame(frame, self.level as f32, rate);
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
    fn add_frame(&mut self, frame: &mut [f32], level: f32, rate: u32) -> bool {
        match self {
            Self::Memory {
                pcm,
                pos,
                speed,
                repeat,
                ways,
            } => {
                if let Some((a, b)) = repeat {
                    if *pos >= *b {
                        *pos = *a + (*pos - *a) % (*b - *a);
                    }
                }
                if *pos >= pcm.frames() as f64 {
                    return false;
                }
                for (channel, output) in ways {
                    if let Some(out) = frame.get_mut(*output) {
                        *out = (*out + pcm.at(*channel, *pos) * level).clamp(-1.0, 1.0);
                    }
                }
                *pos += *speed * f64::from(pcm.rate) / f64::from(rate.max(1));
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

/// How a sound in memory is to be played.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct How {
    pub from_secs: f64,
    /// 1 = as it was recorded.
    pub speed: f64,
    pub repeat_secs: Option<(f64, f64)>,
    pub ways: Vec<Way>,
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
            pos: (how.from_secs.max(0.0) * rate).min(end),
            speed: how.speed.clamp(0.25, 2.0),
            // At least a hundredth of a second: less is no loop.
            repeat: repeat.filter(|(a, b)| b - a > rate / 100.0),
            ways: how.ways,
            pcm,
        };
        self.voices.push(Voice::new(name, sound));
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
        self.sweep();
        for v in self.voices.iter_mut().filter(|v| v.name == name) {
            v.leaving = true;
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
            v.leaving = true;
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
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn steady(value: i16, frames: usize) -> Arc<Pcm> {
        Arc::new(Pcm {
            data: [value, value / 2].repeat(frames),
            channels: 2,
            rate: 48_000,
        })
    }

    fn how(ways: &[Way]) -> How {
        How {
            speed: 1.0,
            ways: ways.to_vec(),
            ..How::default()
        }
    }

    #[test]
    fn a_song_is_added_to_its_outputs_only_and_ends() {
        let mut mix = PlayMix::default();
        mix.play("song", steady(16384, 1000), how(&[(0, 2), (1, 3)]));
        let mut out = [0.1_f32; 4 * 600];
        mix.add_to(&mut out, 4, 48_000);
        assert!(out[2] < 0.12, "it fades in");
        let last = &out[4 * 599..];
        assert_eq!(last[..2], [0.1, 0.1], "the mix is as it was");
        assert!((last[2] - 0.6).abs() < 1e-3 && (last[3] - 0.35).abs() < 1e-3);
        assert!((mix.playing()[0].pos_secs - 0.0125).abs() < 1e-6);
        mix.add_to(&mut out, 4, 48_000);
        assert!(mix.playing().is_empty(), "over");
        let mut out = [0.0_f32; 4];
        mix.add_to(&mut out, 4, 48_000);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn speed_place_and_loop() {
        let ramp = Arc::new(Pcm {
            data: (0..4800).map(|n| n as i16).collect(),
            channels: 1,
            rate: 48_000,
        });
        let mut mix = PlayMix::default();
        let mut half = how(&[(0, 0), (1, 1)]);
        (half.speed, half.from_secs) = (0.5, 0.05);
        mix.play("a", Arc::clone(&ramp), half);
        let mut out = vec![0.0_f32; 2 * 1000];
        mix.add_to(&mut out, 2, 48_000);
        let pos = mix.playing()[0].pos_secs;
        assert!((pos - (0.05 + 500.0 / 48_000.0)).abs() < 1e-6, "{pos}");
        assert!(
            (out[1998] * 32768.0 - 2899.5).abs() < 0.1,
            "between two samples"
        );
        assert!(
            (out[1998] - out[1999]).abs() < 1e-9,
            "one channel, both sides"
        );
        // 44.1 kHz on a 48 kHz output runs at its own speed; a loop goes round.
        let mut round = how(&[(0, 0)]);
        round.repeat_secs = Some((0.02, 0.04));
        let slow = Arc::new(Pcm {
            data: vec![0; 44_100],
            channels: 1,
            rate: 44_100,
        });
        mix.play("a", slow, round);
        let mut second = vec![0.0_f32; 2 * 48_000 / 10];
        mix.add_to(&mut second, 2, 48_000);
        let pos = mix.playing()[0].pos_secs;
        assert!((0.02..0.0401).contains(&pos), "{pos}");
        // A loop without a length does not hang.
        let mut none = how(&[(0, 0)]);
        none.repeat_secs = Some((0.03, 0.03));
        mix.play("a", ramp, none);
        mix.add_to(&mut second, 2, 48_000);
        mix.add_to(&mut second, 2, 48_000);
        assert!(mix.playing().is_empty());
    }

    #[test]
    fn stop_fades_out_and_the_next_song_can_begin_at_once() {
        let mut mix = PlayMix::default();
        mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
        let mut out = vec![0.0_f32; 480];
        mix.add_to(&mut out, 1, 48_000);
        mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
        assert_eq!(mix.playing().len(), 1);
        let mut out = vec![0.0_f32; 480];
        mix.add_to(&mut out, 1, 48_000);
        let step = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.01, "no click: {step}");
        mix.stop("song");
        assert!(mix.playing().is_empty());
        mix.add_to(&mut out, 1, 48_000);
        mix.stop("song");
        assert!(mix.voices.is_empty());
    }

    #[test]
    fn a_stream_waits_for_a_slow_drive_and_says_when_it_ends() {
        let (tx, rx) = mpsc::sync_channel(4);
        let ended = Arc::new(AtomicBool::new(false));
        let mut mix = PlayMix::default();
        mix.stream("take", rx, Arc::clone(&ended));
        let mut out = vec![0.0_f32; 2 * 480];
        mix.add_to(&mut out, 2, 48_000);
        assert!(out.iter().all(|s| *s == 0.0) && !ended.load(Ordering::Relaxed));
        assert!(tx.send(vec![0.25; 2 * 100]).is_ok());
        mix.add_to(&mut out, 2, 48_000);
        assert_eq!((out[199], out[200]), (0.25, 0.0));
        drop(tx);
        mix.add_to(&mut out, 2, 48_000);
        assert!(ended.load(Ordering::Relaxed));
        let (_tx, rx) = mpsc::sync_channel(1);
        ended.store(false, Ordering::Relaxed);
        mix.stream("take", rx, Arc::clone(&ended));
        mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
        mix.stop_sounds();
        assert!(mix.playing().is_empty() && !ended.load(Ordering::Relaxed));
        mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
        mix.end_streams();
        assert!(ended.load(Ordering::Relaxed), "made for the outputs before");
        assert_eq!(mix.playing().len(), 1);
        mix.clear();
        assert!(mix.playing().is_empty(), "the outputs were closed");
    }
}

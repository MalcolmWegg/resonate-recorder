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

    fn level_after(mix: &mut PlayMix, frames: usize) -> f32 {
        let mut out = vec![0.0_f32; frames];
        mix.add_to(&mut out, 1, 48_000);
        out[frames - 1]
    }

    #[test]
    fn long_fades_and_a_panic_in_the_middle_of_one() {
        let mut mix = PlayMix::default();
        let slow = How {
            fade_in_secs: 1.0,
            ..how(&[(0, 0)])
        };
        mix.play("song", steady(16384, 480_000), slow);
        assert!((level_after(&mut mix, 24_000) - 0.125).abs() < 1e-3);
        assert!((level_after(&mut mix, 24_000) - 0.5).abs() < 1e-3);
        mix.fade_out("song", 2.0);
        assert!(mix.playing().is_empty(), "for the screen it has stopped");
        assert!((level_after(&mut mix, 48_000) - 0.125).abs() < 1e-3);
        // Pressed again with another fade: it does not take longer now.
        mix.fade_out("song", 10.0);
        assert!((level_after(&mut mix, 24_000) - 0.031).abs() < 1e-3);
        mix.stop_sounds();
        assert_eq!(level_after(&mut mix, 480), 0.0);
        mix.stop("song");
        assert!(mix.voices.is_empty());
    }

    #[test]
    fn timecode_goes_with_the_song_from_before_it_begins_and_round_the_loop() {
        let rate = FrameRate::Fps25;
        let mut mix = PlayMix::default();
        let with_tc = How {
            from_secs: -1.0,
            speed: 0.8,
            repeat_secs: Some((0.0, 2.0)),
            tc: Some(SongTc {
                start: 90_000.0,
                rate,
                output: 2,
            }),
            ..how(&[(0, 0), (1, 1)])
        };
        mix.play("song", steady(16384, 480_000), with_tc);
        let mut out = vec![0.0_f32; 3 * 48_000 * 5];
        mix.add_to(&mut out, 3, 48_000);
        let song = out.as_chunks::<3>().0.iter().position(|f| f[0] != 0.0);
        assert!(song.is_some_and(|n| n.abs_diff(60_000) < 3), "{song:?}");
        let mut dec = rr_timecode::LtcDecoder::new(48_000, rate).expect("decoder");
        let read = out
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|f| dec.process_sample(f[2]));
        let all: Vec<_> = read
            .map(|f| (f.frame.tc.format(rate), f.frame_start_sample))
            .collect();
        let at = |tc: &str| all.iter().find(|(t, _)| t == tc).map(|(_, at)| *at);
        // One second before the song, at 80 % that is 1.25 s.
        assert!(all.iter().any(|(tc, _)| tc.starts_with("00:59:59")));
        assert!(at("01:00:00:00").is_some_and(|n| n.abs_diff(60_000) < 6));
        // The loop ends at 2 s of the song, and the timecode is back at its start with it.
        let round = all.iter().filter(|(tc, _)| tc.as_str() == "01:00:00:05");
        assert_eq!(round.count(), 2);
        assert!(all.iter().all(|(tc, _)| !tc.starts_with("01:00:02")));
        // Stopped: quiet at once, no torn frame over the next song.
        mix.stop("song");
        let mut out = [1.0_f32; 3 * 10];
        out.fill(0.0);
        mix.add_to(&mut out, 3, 48_000);
        assert!(out
            .as_chunks::<3>()
            .0
            .iter()
            .all(|f| f[2] == 0.0 && f[0] > 0.0));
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

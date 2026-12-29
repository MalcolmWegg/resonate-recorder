//! LTC OUT generator, steered from inside the audio output callback.
//!
//! The engine publishes "TC position X at instant T"; each output block works out where the
//! TC should be when its first sample reaches the converter and nudges the generator's speed
//! (at most 0.2 %) to stay there. A real jump re-starts the generator exactly on a frame edge.

use std::time::{Duration, Instant};

use rr_timecode::{FrameRate, LtcFrame, LtcSynth, Timecode, UserBits};

const LEVEL: f32 = 0.35;
/// Further out than this (in frames) is a jump, not drift.
const JUMP_FRAMES: f64 = 0.5;
/// Largest speed trim while pulling back into line.
const MAX_TRIM: f64 = 0.002;
/// Sound cards briefly report a wrong latency (another program opening the device is
/// enough), so with no TC change the output must look wrong for this many frames in a row
/// before it is re-started.
const JUMP_HOLD_FRAMES: u32 = 12;

/// Where the cart's timecode is, published by the engine tick.
#[derive(Debug, Clone, Copy)]
pub struct LtcTarget {
    /// Position in samples since 00:00:00:00 at `at`, counted at `sample_rate`.
    pub tr: f64,
    pub sample_rate: u32,
    pub at: Instant,
    pub rate: FrameRate,
    pub user_bits: UserBits,
    /// `false` = Record Run while stopped: repeat the same frame.
    pub running: bool,
}

impl LtcTarget {
    /// The timecode itself moved (set, nudged, re-jammed, started or stopped), rather than
    /// simply counting on from `self`.
    fn jumps_to(&self, new: &LtcTarget) -> bool {
        if self.running != new.running || self.rate != new.rate {
            return true;
        }
        let secs = |t: &LtcTarget| t.tr / f64::from(t.sample_rate.max(1));
        let ran = if !new.running {
            0.0
        } else if new.at >= self.at {
            (new.at - self.at).as_secs_f64()
        } else {
            -(self.at - new.at).as_secs_f64()
        };
        let fps = self.rate.exact_fps_f64();
        let day = self.rate.frames_per_day() as f64;
        let off = (secs(new) - secs(self) - ran) * fps;
        ((off + day / 2.0).rem_euclid(day) - day / 2.0).abs() > JUMP_FRAMES
    }
}

pub struct LtcOut {
    synth: Option<LtcSynth>,
    sample_rate: u32,
    rate: FrameRate,
    spf: f64,
    buf: Vec<f32>,
    pos: usize,
    len: usize,
    next_frame: Option<u64>,
    silence: u64,
    /// Smoothed position error in frames.
    err: f64,
    /// Frames in a row that looked like a jump although the TC itself did not jump.
    off_frames: u32,
    target: Option<LtcTarget>,
    /// TC position (frames) of sample `sent` = 0 of the current block.
    block_pos: f64,
    sent: u64,
}

impl LtcOut {
    pub fn new(sample_rate: u32, rate: FrameRate) -> Self {
        let mut s = Self {
            synth: None,
            sample_rate,
            rate,
            spf: 1.0,
            buf: Vec::new(),
            pos: 0,
            len: 0,
            next_frame: None,
            silence: 0,
            err: 0.0,
            off_frames: 0,
            target: None,
            block_pos: 0.0,
            sent: 0,
        };
        s.configure(sample_rate, rate);
        s
    }

    fn configure(&mut self, sample_rate: u32, rate: FrameRate) {
        self.sample_rate = sample_rate;
        self.rate = rate;
        self.synth = LtcSynth::new(sample_rate, rate).ok();
        self.spf = rate.samples_per_frame_f64(sample_rate).unwrap_or(1.0);
        // Room for the slowest trim, so the audio callback never allocates.
        self.buf.resize((self.spf * 1.01) as usize + 8, 0.0);
        self.idle();
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.configure(sample_rate, self.rate);
    }

    pub fn set_target(&mut self, target: LtcTarget) {
        if target.rate != self.rate {
            self.configure(self.sample_rate, target.rate);
        }
        if let Some(s) = self.synth.as_mut() {
            s.set_user_bits(target.user_bits);
        }
        if self.target.is_some_and(|old| old.jumps_to(&target)) {
            self.next_frame = None;
        }
        self.target = Some(target);
    }

    /// Forget the current frame; the next sample starts from a clean jam.
    pub fn idle(&mut self) {
        self.pos = 0;
        self.len = 0;
        self.silence = 0;
        self.next_frame = None;
        self.off_frames = 0;
    }

    /// Call once per output block. `latency` = callback to converter.
    pub fn begin_block(&mut self, now: Instant, latency: Duration) {
        let Some(t) = self.target else { return };
        let ago = if !t.running {
            0.0
        } else if now >= t.at {
            (now - t.at + latency).as_secs_f64()
        } else {
            latency.as_secs_f64() - (t.at - now).as_secs_f64()
        };
        let fps = self.rate.exact_fps_f64();
        self.block_pos = (t.tr / f64::from(t.sample_rate.max(1)) + ago) * fps;
        self.sent = 0;
    }

    pub fn next_sample(&mut self) -> f32 {
        if self.silence == 0 && self.pos >= self.len {
            self.load_frame();
        }
        self.sent += 1;
        if self.silence > 0 {
            self.silence -= 1;
            return 0.0;
        }
        let v = self.buf.get(self.pos).copied().unwrap_or(0.0);
        self.pos += 1;
        v
    }

    fn load_frame(&mut self) {
        let day = self.rate.frames_per_day();
        let mut trim = 0.0;
        let frame = match self.target {
            None => self.next_frame.unwrap_or(0),
            Some(t) if !t.running => {
                self.next_frame = None;
                (self.block_pos + 0.01).max(0.0) as u64
            }
            Some(_) => {
                let want = self.block_pos + self.sent as f64 / self.spf;
                let half = day as f64 / 2.0;
                let off = self
                    .next_frame
                    .map(|f| (want - f as f64 + half).rem_euclid(day as f64) - half);
                self.off_frames = match off {
                    Some(e) if e.abs() > JUMP_FRAMES => self.off_frames + 1,
                    _ => 0,
                };
                match (off, self.next_frame) {
                    (Some(e), Some(f)) if self.off_frames < JUMP_HOLD_FRAMES => {
                        if self.off_frames == 0 {
                            self.err += 0.1 * (e - self.err);
                        }
                        trim = (self.err * 0.02).clamp(-MAX_TRIM, MAX_TRIM);
                        f
                    }
                    _ => {
                        // Jump: stay silent up to the next frame edge, then start on it.
                        let edge = (want - 1e-6).ceil();
                        self.err = 0.0;
                        self.off_frames = 0;
                        self.pos = 0;
                        self.len = 0;
                        self.next_frame = Some(edge.rem_euclid(day as f64) as u64);
                        self.silence = ((edge - want) * self.spf).round().max(0.0) as u64;
                        if self.silence > 0 {
                            return;
                        }
                        edge.rem_euclid(day as f64) as u64
                    }
                }
            }
        };
        let tc = Timecode::from_frame_count(frame, self.rate);
        self.pos = 0;
        self.len = 0;
        if let Some(s) = self.synth.as_mut() {
            s.set_speed_ratio(1.0 + trim);
            if let Ok(f) = LtcFrame::new(tc, self.rate, s.user_bits()) {
                self.len = s
                    .render_ltc_frame_into(&f, LEVEL, &mut self.buf)
                    .unwrap_or(0);
            }
        }
        if self.target.is_none_or(|t| t.running) {
            self.next_frame = Some((frame + 1) % day);
        }
    }
}

#[cfg(test)]
#[path = "ltc_out_tests.rs"]
mod tests;

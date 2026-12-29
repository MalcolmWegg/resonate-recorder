//! Carries live input to an output that runs on its own clock and asks for sound in its own
//! block sizes. Two devices are never quite equally fast (Dante in, laptop jack out), so the
//! sound waiting in between would slowly run out or pile up; both click. This keeps just
//! enough waiting to ride out uneven blocks, and bends the speed by at most 0.15 % to stay there.

use std::collections::VecDeque;

/// Hardware input channels that can be heard.
pub const MAX_LIVE_IN_CHANNELS: usize = 64;
/// Room reserved up front, so the audio callback never allocates.
const CAPACITY_FRAMES: usize = 24_000;
/// Spare sound on top of one input block, in ms: at first, and at most. The input block
/// itself is needed because it can always turn up just after the output asked.
const CUSHION_MS: (f64, f64) = (5.0, 40.0);
/// Longest input block to allow for, in ms (longer ones are a stall being caught up).
const LONGEST_BLOCK_MS: f64 = 60.0;
/// Seconds over which an error is worked off, and the largest speed change (inaudible).
const SETTLE_SECS: f64 = 8.0;
const MAX_TRIM: f64 = 0.0015;
/// How long to watch before judging what the emptiest block is; late blocks come in bursts.
const WATCH_SECS: f64 = 5.0;
/// More than this on top of normal (after an output stall) is skipped at once, in ms.
const TOO_LATE_MS: f64 = 100.0;

type Frame = [f32; MAX_LIVE_IN_CHANNELS];

pub struct LiveBridge {
    fifo: VecDeque<f32>,
    channels: usize,
    /// Input rate (0 = nothing arrived yet).
    in_rate: u32,
    out_rate: u32,
    /// Four input frames around the read point, which lies `pos` of the way from [1] to [2].
    around: [Frame; 4],
    pos: f64,
    step: f64,
    running: bool,
    /// Settled: go back to the exact speed at the next whole sample.
    landing: bool,
    cushion: f64,
    /// Longest input block in the previous and the current watch.
    blocks: [usize; 2],
    /// Emptiest state seen in the current watch, and output frames watched so far.
    lowest: usize,
    watched: usize,
}

impl LiveBridge {
    pub fn new(out_rate: u32) -> Self {
        let mut bridge = Self {
            fifo: VecDeque::with_capacity(CAPACITY_FRAMES * MAX_LIVE_IN_CHANNELS),
            channels: 2,
            in_rate: 0,
            out_rate: out_rate.max(8_000),
            around: [[0.0; MAX_LIVE_IN_CHANNELS]; 4],
            pos: 0.0,
            step: 1.0,
            running: false,
            landing: false,
            cushion: 0.0,
            blocks: [0; 2],
            lowest: usize::MAX,
            watched: 0,
        };
        bridge.restart();
        bridge
    }

    pub fn set_output_rate(&mut self, out_rate: u32) {
        self.out_rate = out_rate.max(8_000);
        self.restart();
    }

    fn restart(&mut self) {
        self.fifo.clear();
        self.running = false;
        self.cushion = self.frames(CUSHION_MS.0);
        self.blocks = [0; 2];
        self.landing = false;
        self.step = self.nominal();
        self.rewatch();
    }

    fn rewatch(&mut self) {
        self.lowest = usize::MAX;
        self.watched = 0;
    }

    fn frames(&self, ms: f64) -> f64 {
        ms / 1000.0 * f64::from(self.in_rate.max(8_000))
    }

    /// Input frames per output frame with both clocks exactly right.
    fn nominal(&self) -> f64 {
        if self.in_rate == 0 {
            1.0
        } else {
            f64::from(self.in_rate) / f64::from(self.out_rate)
        }
    }

    /// Whole frames waiting to be played.
    pub fn waiting(&self) -> usize {
        self.fifo.len() / self.channels
    }

    /// Queue one interleaved input block. Only whole frames are taken, so channels can never
    /// slip onto each other.
    pub fn push(&mut self, samples: &[f32], channels: usize, in_rate: u32) {
        if channels == 0 || samples.is_empty() {
            return;
        }
        if (self.channels, self.in_rate) != (channels, in_rate) {
            self.channels = channels;
            self.in_rate = in_rate;
            self.restart();
        }
        let whole = samples.len() - samples.len() % channels;
        let room = self.fifo.capacity() - self.fifo.len();
        if whole > room {
            let old = (whole - room).div_ceil(channels) * channels;
            self.fifo.drain(..old.min(self.fifo.len()));
        }
        if whole <= self.fifo.capacity() {
            self.fifo.extend(samples[..whole].iter().copied());
            self.blocks[1] = self.blocks[1].max(whole / channels);
        }
    }

    fn input_block(&self) -> f64 {
        (self.blocks[0].max(self.blocks[1]) as f64).min(self.frames(LONGEST_BLOCK_MS))
    }

    /// What may be waiting after the emptiest block: at least a spare input block, and at
    /// most one more, depending on how the blocks happen to fall. In between, the speed is
    /// left alone, so equal clocks pass sound untouched.
    fn reserve(&self) -> (f64, f64) {
        let least = self.cushion + self.input_block();
        (least, least + self.input_block())
    }

    fn drop_to(&mut self, frames: usize) {
        let extra = self.waiting().saturating_sub(frames);
        self.fifo.drain(..extra * self.channels);
    }

    /// Call before every output block of `frames`.
    pub fn begin_block(&mut self, frames: usize) {
        let room = self.fifo.capacity() / self.channels;
        let need = ((frames as f64 * self.step + self.reserve().1) as usize + 4).min(room / 2);
        if !self.running {
            if self.in_rate == 0 || self.waiting() < need {
                return;
            }
            self.drop_to(need);
            for i in 0..4 {
                self.around[i] = self.pop();
            }
            (self.running, self.landing, self.pos) = (true, false, 0.0);
            self.step = self.nominal();
            self.rewatch();
        } else if self.waiting() > need + (self.input_block() + self.frames(TOO_LATE_MS)) as usize {
            self.drop_to(need);
            self.rewatch();
        }
    }

    /// Call after every output block of `frames`: steer the speed.
    pub fn end_block(&mut self, frames: usize) {
        if !self.running {
            return;
        }
        self.lowest = self.lowest.min(self.waiting());
        self.watched += frames;
        if (self.watched as f64) < WATCH_SECS * f64::from(self.out_rate) {
            return;
        }
        let (least, most) = self.reserve();
        let lowest = self.lowest as f64;
        let trim = (lowest - lowest.clamp(least, most)) / (SETTLE_SECS * f64::from(self.in_rate));
        self.landing = trim == 0.0 && self.nominal() == 1.0;
        if !self.landing {
            self.step = self.nominal() * (1.0 + trim.clamp(-MAX_TRIM, MAX_TRIM));
        }
        self.blocks = [self.blocks[1], 0];
        self.rewatch();
    }

    fn pop(&mut self) -> Frame {
        let mut frame = [0.0; MAX_LIVE_IN_CHANNELS];
        for (i, v) in self.fifo.drain(..self.channels).enumerate() {
            if let Some(slot) = frame.get_mut(i) {
                *slot = if v.is_finite() { v } else { 0.0 };
            }
        }
        frame
    }

    /// The next output frame; `false` (and silence) while there is nothing to play.
    #[inline]
    pub fn next_frame(&mut self, out: &mut Frame) -> bool {
        out.fill(0.0);
        while self.running && self.pos >= 1.0 {
            if self.waiting() == 0 {
                // Ran dry: wait until there is enough again, and keep more from now on.
                self.running = false;
                self.cushion =
                    (self.cushion + self.frames(CUSHION_MS.0)).min(self.frames(CUSHION_MS.1));
                break;
            }
            self.around.rotate_left(1);
            self.around[3] = self.pop();
            self.pos -= 1.0;
        }
        if !self.running {
            return false;
        }
        let used = self.channels.min(MAX_LIVE_IN_CHANNELS);
        let [a, b, c, d] = &self.around;
        if self.pos == 0.0 {
            out[..used].copy_from_slice(&b[..used]);
        } else {
            let t = self.pos as f32;
            for (i, slot) in out[..used].iter_mut().enumerate() {
                *slot = hermite(a[i], b[i], c[i], d[i], t);
            }
        }
        self.pos += self.step;
        if self.landing && (self.pos - self.pos.round()).abs() <= (self.step - 1.0).abs() {
            (self.pos, self.step, self.landing) = (self.pos.round(), 1.0, false);
        }
        true
    }
}

/// Smooth curve through four neighbours, `t` of the way from `b` to `c`.
#[inline]
fn hermite(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * t + c2) * t + c1) * t + b
}

#[cfg(test)]
#[path = "live_bridge_tests.rs"]
mod tests;

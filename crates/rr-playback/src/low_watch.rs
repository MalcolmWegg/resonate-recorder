//! Finds what the low end of a track is full of: rumble (wind, traffic, somebody at the boom)
//! and mains hum.

use std::f64::consts::PI;

const TENTHS: usize = 10;
/// Rumble quieter than this does no harm: a low cut takes it away.
const RUMBLE_DB: f32 = -36.0;
/// And this much above everything else on the track.
const RUMBLE_OVER: f32 = 6.0;

/// Second order, Butterworth.
#[derive(Debug, Clone, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn new(sample_rate: u32, hz: f64, high: bool) -> Self {
        let w = 2.0 * PI * hz / f64::from(sample_rate.max(1));
        let (cos, alpha) = (w.cos(), w.sin() / 2.0f64.sqrt());
        let a0 = 1.0 + alpha;
        let (edge, middle) = if high {
            ((1.0 + cos) / 2.0, -(1.0 + cos))
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos)
        };
        Self {
            b: [edge / a0, middle / a0, edge / a0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

fn db(power: f64) -> f32 {
    10.0 * power.max(1e-12).log10() as f32
}

#[derive(Debug)]
pub struct RumbleWatch {
    size: u32,
    n: u32,
    block_infrasound: Biquad,
    low: Biquad,
    high: Biquad,
    power: [f64; 2],
    lately: [bool; TENTHS],
    next: usize,
}

impl RumbleWatch {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            size: (sample_rate / 10).max(1),
            n: 0,
            block_infrasound: Biquad::new(sample_rate, 8.0, true),
            low: Biquad::new(sample_rate, 50.0, false),
            high: Biquad::new(sample_rate, 130.0, true),
            power: [0.0; 2],
            lately: [false; TENTHS],
            next: 0,
        }
    }

    /// Every tenth of a second: is it full of rumble, and how loud is that.
    pub fn push(&mut self, s: f32) -> Option<(bool, f32)> {
        let x = self.block_infrasound.run(f64::from(s));
        self.power[0] += self.low.run(x).powi(2);
        self.power[1] += self.high.run(x).powi(2);
        self.n += 1;
        if self.n < self.size {
            return None;
        }
        let n = f64::from(self.n);
        let [low, high] = self.power.map(|p| db(p / n));
        (self.n, self.power) = (0, [0.0; 2]);
        self.lately[self.next] = low > RUMBLE_DB && low > high + RUMBLE_OVER;
        self.next = (self.next + 1) % TENTHS;
        let full = self.lately.iter().filter(|r| **r).count() * 10 >= TENTHS * 8;
        Some((full, low))
    }
}

/// Mains and its first harmonics.
const HUM: [(f64, f64); 6] = [
    (50.0, 50.0),
    (50.0, 100.0),
    (50.0, 150.0),
    (60.0, 60.0),
    (60.0, 120.0),
    (60.0, 180.0),
];
/// Next to the tone there has to be much less.
const ASIDE_HZ: f64 = 5.0;
const HUM_OVER: f32 = 20.0;
const HUM_DB: f32 = -60.0;
/// A held note or a voice is not at the same level on the same hertz this many times.
const HUM_SECS: u32 = 4;
/// Seconds in a row in which somebody talks over it.
const HUM_COVERED: u32 = 8;
const HUM_STEADY: f32 = 3.0;

#[derive(Debug, Clone, Copy, Default)]
struct Goertzel {
    k: f64,
    z: [f64; 2],
}

impl Goertzel {
    fn power(&mut self, n: f64) -> f64 {
        let [a, b] = std::mem::take(&mut self.z);
        // A sine of amplitude A comes out as A²/2; the window takes half of A.
        (a * a + b * b - self.k * a * b).max(0.0) * 8.0 / (n * n)
    }
}

/// A tone that may be hum: in how many seconds it was clear, for how long, and how loud.
#[derive(Debug, Clone, Copy, Default)]
struct Heard {
    clear: u32,
    secs: u32,
    covered: u32,
    db: f32,
}

/// Knows timecode by its bits: it crosses zero after a whole bit or half a bit, and never in
/// between. All of its tones are multiples of the frame rate, some of them right on the mains.
#[derive(Debug)]
struct TimecodeWatch {
    /// Shortest and longest half bit, in samples: 30 fps and 24 fps, and some room.
    half: [f32; 2],
    above: bool,
    since: f32,
    halves: u32,
    wholes: u32,
    others: u32,
}

impl TimecodeWatch {
    fn new(sample_rate: u32) -> Self {
        let bit = |fps: f32| sample_rate as f32 / (fps * 80.0);
        Self {
            half: [bit(30.0) * 0.5 * 0.8, bit(24.0) * 0.5 * 1.2],
            above: false,
            since: 0.0,
            halves: 0,
            wholes: 0,
            others: 0,
        }
    }

    fn push(&mut self, s: f32) {
        self.since += 1.0;
        if (s > 0.0) == self.above {
            return;
        }
        self.above = !self.above;
        let long = std::mem::take(&mut self.since);
        let is = |bits: f32| long >= self.half[0] * bits && long <= self.half[1] * bits;
        if is(1.0) {
            self.halves += 1;
        } else if is(2.0) {
            self.wholes += 1;
        } else {
            self.others += 1;
        }
    }

    /// Was the last second timecode. The end of each frame alone has 24 half bits.
    fn second(&mut self) -> bool {
        let [halves, wholes, others] =
            [&mut self.halves, &mut self.wholes, &mut self.others].map(std::mem::take);
        halves > 300 && wholes > 300 && others * 20 < halves + wholes
    }
}

#[derive(Debug)]
pub struct HumWatch {
    size: u32,
    n: u32,
    timecode: TimecodeWatch,
    /// Each tone, and both sides of it.
    bins: [[Goertzel; 3]; HUM.len()],
    seen: [Heard; HUM.len()],
}

impl HumWatch {
    pub fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));
        let bin = |hz: f64| Goertzel {
            k: 2.0 * (2.0 * PI * hz / rate).cos(),
            z: [0.0; 2],
        };
        Self {
            size: sample_rate.max(1),
            n: 0,
            timecode: TimecodeWatch::new(sample_rate),
            bins: HUM.map(|(_, hz)| [bin(hz), bin(hz - ASIDE_HZ), bin(hz + ASIDE_HZ)]),
            seen: [Heard::default(); HUM.len()],
        }
    }

    /// `window`: sin² over the second, the same for all tracks. Every second: the mains
    /// frequency, the level and for how many seconds, if there is hum.
    pub fn push(&mut self, s: f32, window: f64) -> Option<Option<(f32, f32, u32)>> {
        self.timecode.push(s);
        let x = f64::from(s) * window;
        for g in self.bins.iter_mut().flatten() {
            let y = x + g.k * g.z[0] - g.z[1];
            g.z = [y, g.z[0]];
        }
        self.n += 1;
        if self.n < self.size {
            return None;
        }
        self.n = 0;
        let n = f64::from(self.size);
        let mut hum = None;
        let timecode = self.timecode.second();
        for ((bins, seen), (mains, _)) in self.bins.iter_mut().zip(&mut self.seen).zip(HUM) {
            let [tone, below, above] = bins.each_mut().map(|g| db(g.power(n)));
            if timecode {
                *seen = Heard::default();
                continue;
            }
            let clear = tone > HUM_DB && tone > below.max(above) + HUM_OVER;
            let steady = (tone - seen.db).abs() < HUM_STEADY;
            seen.secs += 1;
            if clear && (steady || seen.clear == 0) {
                (seen.clear, seen.covered, seen.db) = (seen.clear + 1, 0, tone);
                seen.secs = if seen.clear == 1 { 1 } else { seen.secs };
            } else if clear {
                *seen = Heard {
                    clear: 1,
                    secs: 1,
                    covered: 0,
                    db: tone,
                };
            } else {
                seen.covered += 1;
                if seen.covered > HUM_COVERED {
                    *seen = Heard::default();
                }
            }
            let sure = seen.clear >= HUM_SECS && seen.covered == 0;
            if sure && hum.is_none_or(|(_, l, _)| tone > l) {
                hum = Some((mains as f32, tone, seen.secs));
            }
        }
        Some(hum)
    }
}

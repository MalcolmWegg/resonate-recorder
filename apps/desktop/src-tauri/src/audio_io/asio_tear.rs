//! Notices a driver that has fallen out of step: after a DPC spike it goes on, but hands over the
//! half of its buffers that is just being filled. Every block is torn at the same place, which
//! crackles or sounds like a robot until the driver is started again.
//!
//! For each place in a block this compares the step from one sample to the next with the steps
//! around it. In sound that is whole no place stands out for long, except in signals that are
//! locked to the block (timecode, a tone): those did it before the spike as well.

/// Length of one look in seconds, and at least so many blocks.
const LOOK_SECS: f64 = 0.25;
const LOOK_BLOCKS: u32 = 6;
/// So many looks in a row must find it: for some time after a spike, and without one. Sparks
/// from a dimmer come close to this, but never stay at the edge of the block for that long.
const AFTER_SPIKE: u32 = 2;
const WITHOUT: u32 = 8;
/// How many looks count as after a spike.
const ARMED: u32 = 6;
/// One step does not count for more than this many usual ones.
const MOST: f32 = 8.0;
/// A place stands out, and did not before.
const TORN: f32 = 4.0;
const WHOLE: f32 = 2.5;
/// The new half of a torn block ends anywhere, but what comes after a torn block never fits: a
/// tear always shows at the first place, and at few others. More places are another sound, such
/// as timecode that has just been plugged in.
const PLACES: usize = 4;
/// Quieter blocks tell nothing (-60 dBFS).
const FLOOR: f32 = 0.001;

/// One channel. Its places are judged on their own: timecode next to a voice would hide it.
struct Channel {
    last: f32,
    /// How much each place has stood out in this look, summed over `blocks`.
    steps: Vec<f32>,
    blocks: u32,
    /// The same while all was well.
    before: Option<Vec<f32>>,
    /// The newest look. It is part of `before` only when the next one is whole as well: the tear
    /// may have begun in the middle of it.
    newest: Option<Vec<f32>>,
    /// Looks in a row that were torn.
    torn_for: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    Nothing,
    Whole,
    /// Torn, but not for long enough.
    Maybe,
    Torn,
}

impl Channel {
    fn hear(&mut self, sound: impl Iterator<Item = f32> + Clone) {
        let (mut from, mut sum, mut peak) = (self.last, 0.0, 0.0_f32);
        for s in sound.clone() {
            sum += (s - from).abs();
            peak = peak.max(s.abs());
            from = s;
        }
        let usual = sum / self.steps.len().max(1) as f32;
        let mut from = std::mem::replace(&mut self.last, from);
        if peak < FLOOR || !usual.is_finite() || usual <= 0.0 {
            return;
        }
        self.blocks += 1;
        for (step, s) in self.steps.iter_mut().zip(sound) {
            *step += ((s - from).abs() / usual).min(MOST);
            from = s;
        }
    }

    fn look(&mut self, enough: u32, needed: u32) -> Found {
        let blocks = std::mem::take(&mut self.blocks);
        let now: Vec<f32> = self.steps.iter().map(|s| s / blocks as f32).collect();
        self.steps.fill(0.0);
        // Too little sound: it says neither one thing nor the other.
        if blocks * 2 < needed {
            return Found::Nothing;
        }
        let Some(before) = self.before.as_mut() else {
            self.before = Some(now);
            return Found::Nothing;
        };
        let new = |(n, b): (&f32, &f32)| *n > TORN && *b < WHOLE;
        let mut places = now.iter().zip(&*before);
        let edge = places.next().is_some_and(new);
        if edge && places.filter(|p| new(*p)).count() < PLACES {
            self.torn_for += 1;
            self.newest = None;
            return if self.torn_for >= enough {
                Found::Torn
            } else {
                Found::Maybe
            };
        }
        self.torn_for = 0;
        let known = self.newest.replace(now).unwrap_or_default();
        for (b, n) in before.iter_mut().zip(known) {
            *b = (*b * 0.98).max(n);
        }
        Found::Whole
    }
}

pub struct Tear {
    channels: Vec<Channel>,
    blocks: u32,
    per_look: u32,
    armed: u32,
}

impl Tear {
    pub fn new(channels: usize, block: u32, rate: u32) -> Self {
        let per_look = LOOK_SECS * f64::from(rate) / f64::from(block.max(1));
        let one = || Channel {
            last: 0.0,
            steps: vec![0.0; block as usize],
            blocks: 0,
            before: None,
            newest: None,
            torn_for: 0,
        };
        Self {
            channels: (0..channels).map(|_| one()).collect(),
            blocks: 0,
            per_look: (per_look as u32).max(LOOK_BLOCKS),
            armed: 0,
        }
    }

    /// Something held the driver up, or it says so itself.
    pub fn spike(&mut self) {
        if self.armed == 0 {
            // What came before it does not belong to the next look.
            self.blocks = 0;
            for c in &mut self.channels {
                c.steps.fill(0.0);
                c.blocks = 0;
            }
        }
        self.armed = ARMED;
    }

    /// Look at a block (interleaved). True: it is out of step and has to be started again.
    pub fn is_out_of_step(&mut self, samples: &[f32]) -> bool {
        let n = self.channels.len();
        for (i, c) in self.channels.iter_mut().enumerate() {
            c.hear(samples.iter().skip(i).step_by(n).copied());
        }
        self.blocks += 1;
        if self.blocks < self.per_look {
            return false;
        }
        self.blocks = 0;
        let (armed, needed) = (self.armed > 0, self.per_look);
        let enough = if armed { AFTER_SPIKE } else { WITHOUT };
        let (mut whole, mut torn, mut heard) = (0, 0, false);
        for c in &mut self.channels {
            let found = c.look(enough, needed);
            whole += u32::from(found == Found::Whole);
            torn += u32::from(found == Found::Torn);
            heard |= found != Found::Nothing;
        }
        // In silence the search waits until there is something to hear.
        self.armed -= u32::from(armed && heard);
        // All inputs share the buffers, but hiss, a tone and timecode do not show a tear. One
        // channel among very many that do not is a noise of its own.
        torn > 0 && torn * 8 >= whole
    }
}

#[cfg(test)]
#[path = "asio_tear_tests.rs"]
mod tear_tests;

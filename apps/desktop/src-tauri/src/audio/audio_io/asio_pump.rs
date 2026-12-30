//! Carries sound between a driver's process and those who use it: the recording, HW OUT, the
//! test tone and take playback. One thread does this for as long as the process lives.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::asio_pace::{Pace, PaceWatch};
use super::asio_ring::{Arrived, Broken, Format, RecorderEnd, Words};
use super::asio_tear::Tear;

/// Output is handed over this long before the driver asks for it.
const AHEAD: Duration = Duration::from_millis(12);
/// Some drivers take several blocks right after each other. Then it becomes more, up to this
/// or four blocks.
const FAR_AHEAD: Duration = Duration::from_millis(50);
/// No block waits longer than the memory lasts. More comes from a wrong time.
const OLDEST: Duration = Duration::from_secs(25);

/// Sound from the driver.
pub struct Block<'a> {
    /// All inputs, interleaved.
    pub samples: &'a [f32],
    /// Time since the driver handed it over.
    pub age: Duration,
    /// Frames lost before it because this program was held up.
    pub skipped: u64,
    /// The rate it really has, if that is not the one the driver says, or 0.
    pub runs_at: u32,
}

pub type Record = Box<dyn FnMut(&Block<'_>) + Send>;
/// Fills all outputs, interleaved, that are heard after the given time.
pub type Play = Box<dyn FnMut(&mut [f32], Duration) + Send>;
/// Told once, when the driver is gone.
pub type Gone = Box<dyn FnMut(&str) + Send>;

struct User<F> {
    id: u64,
    work: F,
    gone: Gone,
}

#[derive(Default)]
struct Joined {
    next: u64,
    record: Option<User<Record>>,
    play: Vec<User<Play>>,
    /// Somebody wants the driver to be started again.
    again: bool,
    /// Why there will be no more sound.
    ended: Option<String>,
}

/// Who gets the sound of a driver and who gives it some.
#[derive(Default)]
pub struct Users(Mutex<Joined>);

impl Users {
    fn lock(&self) -> MutexGuard<'_, Joined> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns a number for [`Self::leave`]. If the driver is gone already, `gone` hears it now.
    pub fn record(&self, work: Record, gone: Gone) -> u64 {
        self.join(gone, |j, id, gone| {
            j.record.replace(User { id, work, gone })
        })
    }

    pub fn play(&self, work: Play, gone: Gone) -> u64 {
        self.join(gone, |j, id, gone| {
            j.play.push(User { id, work, gone });
        })
    }

    fn join<T>(&self, mut gone: Gone, add: impl FnOnce(&mut Joined, u64, Gone) -> T) -> u64 {
        let mut j = self.lock();
        j.next += 1;
        let id = j.next;
        if let Some(why) = j.ended.clone() {
            drop(j);
            gone(&why);
        } else {
            let before = add(&mut j, id, gone);
            // Whoever was there before is let go when the lock is free again.
            drop(j);
            drop(before);
        }
        id
    }

    pub fn records(&self) -> bool {
        self.lock().record.is_some()
    }

    pub fn start_again(&self) {
        self.lock().again = true;
    }

    pub fn want_it_again(&self) -> bool {
        self.lock().again
    }

    pub fn have_ended(&self) -> bool {
        self.lock().ended.is_some()
    }

    pub fn leave(&self, id: u64) {
        let mut j = self.lock();
        let record = j.record.take_if(|u| u.id == id);
        let at = j.play.iter().position(|u| u.id == id);
        let play = at.map(|i| j.play.remove(i));
        drop(j);
        drop((record, play));
    }

    /// The driver is gone: everyone hears why and is let go.
    pub fn end(&self, why: &str) {
        let mut j = self.lock();
        j.ended = Some(why.to_owned());
        let (record, play) = (j.record.take(), std::mem::take(&mut j.play));
        drop(j);
        for mut u in play {
            (u.gone)(why);
        }
        if let Some(mut u) = record {
            (u.gone)(why);
        }
    }
}

/// Why the driver has to be started again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    Memory,
    OutOfStep,
    /// It runs at another rate than before.
    Rate,
}

impl From<Broken> for Wrong {
    fn from(_: Broken) -> Self {
        Self::Memory
    }
}

/// Notices when a driver was held up, against what is usual for it.
#[derive(Default)]
struct Rhythm {
    last: Option<u64>,
    usual: f64,
    stumbles: u32,
}

impl Rhythm {
    fn is_spike(&mut self, a: &Arrived, block: Duration, stumbles: u32) -> bool {
        let said = std::mem::replace(&mut self.stumbles, stumbles) != stumbles;
        let block = block.as_nanos() as f64;
        let Some(last) = self.last.replace(a.time) else {
            self.usual = block;
            return false;
        };
        let pause = a.time.saturating_sub(last) as f64;
        let late = pause > self.usual.max(block) * 1.5 + 2e6;
        self.usual = (self.usual * 0.999).max(pause.min(block * 8.0));
        said || late || a.skipped > 0
    }
}

pub struct Pump<M> {
    end: RecorderEnd<M>,
    fmt: Format,
    users: Arc<Users>,
    samples: Vec<f32>,
    mix: Vec<f32>,
    one: Vec<f32>,
    /// Blocks of output kept ready.
    ahead: u32,
    most: u32,
    /// The newest block when output was last handed over.
    served: Option<Arrived>,
    rhythm: Rhythm,
    tear: Tear,
    pace: PaceWatch,
}

impl<M: Words> Pump<M> {
    pub fn new(end: RecorderEnd<M>, fmt: Format, users: Arc<Users>) -> Self {
        let blocks = |t: Duration| (t.as_secs_f64() / fmt.block_time().as_secs_f64()).ceil() as u32;
        Self {
            end,
            fmt,
            users,
            samples: vec![0.0; fmt.in_len()],
            mix: vec![0.0; fmt.out_len()],
            one: vec![0.0; fmt.out_len()],
            ahead: blocks(AHEAD).clamp(1, fmt.out_slots()),
            most: blocks(FAR_AHEAD).max(4).min(fmt.out_slots()),
            served: None,
            rhythm: Rhythm::default(),
            tear: Tear::new(usize::from(fmt.ins), fmt.block, fmt.rate),
            pace: PaceWatch::new(fmt.block, fmt.rate),
        }
    }

    /// Hand on whatever has come and fill up the output. `now`: the clock both processes share,
    /// in nanoseconds. False when nothing had come.
    pub fn turn(&mut self, now: impl Fn() -> u64) -> Result<bool, Wrong> {
        let Some(newest) = self.end.newest()? else {
            return Ok(false);
        };
        let mut users = self.users.lock();
        let plays = !self.mix.is_empty() && !users.play.is_empty();
        let before = std::mem::replace(&mut self.served, plays.then_some(newest));
        if plays {
            let missed = before.map_or(0, |b| RecorderEnd::<M>::missed(&b, &newest));
            self.ahead = (self.ahead + missed.min(2)).min(self.most);
            for waiting in self.end.queued(&newest)?..self.ahead {
                // The driver takes one block at a time and plays it one block later.
                let blocks = u64::from(waiting) + 2;
                let heard = newest.time.saturating_add(self.nanos(blocks));
                let latency = Duration::from_nanos(heard.saturating_sub(now())).min(OLDEST);
                self.mix.fill(0.0);
                for u in &mut users.play {
                    self.one.fill(0.0);
                    (u.work)(&mut self.one, latency);
                    for (m, s) in self.mix.iter_mut().zip(&self.one) {
                        *m += s;
                    }
                }
                self.end.put(&self.mix);
            }
        }
        let stumbles = self.end.stumbles();
        while let Some(a) = self.end.take(&mut self.samples)? {
            if self.rhythm.is_spike(&a, self.fmt.block_time(), stumbles) {
                self.tear.spike();
            }
            if self.tear.is_out_of_step(&self.samples) {
                return Err(Wrong::OutOfStep);
            }
            let runs_at = match self.pace.block(a.time, a.skipped) {
                Pace::Right => 0,
                Pace::Wrong(rate) => rate,
                Pace::Changed => return Err(Wrong::Rate),
            };
            if let Some(u) = users.record.as_mut() {
                (u.work)(&Block {
                    samples: &self.samples,
                    age: Duration::from_nanos(now().saturating_sub(a.time)).min(OLDEST),
                    skipped: u64::from(a.skipped) * u64::from(self.fmt.block),
                    runs_at,
                });
            }
        }
        Ok(true)
    }

    fn nanos(&self, blocks: u64) -> u64 {
        blocks * u64::from(self.fmt.block) * 1_000_000_000 / u64::from(self.fmt.rate)
    }
}

#[cfg(test)]
#[path = "asio_pump_tests.rs"]
mod pump_tests;

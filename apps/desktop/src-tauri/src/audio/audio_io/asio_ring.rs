//! The memory a sound driver's own process shares with the recorder: sound in, sound out, and
//! no locks. Neither side ever waits for the other.
//!
//! A driver may write anywhere before it crashes. So the recorder believes nothing it finds here
//! without checking: it keeps its own format and its own place, and a count from the other side
//! only holds while it is possible. Everything is read and written as whole 32-bit numbers.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Seconds of sound the driver can deliver while the recorder is held up: as many as fit in
/// this many samples (96 MB).
const IN_SECS: std::ops::RangeInclusive<u32> = 2..=10;
const IN_SAMPLES: u32 = 24_000_000;
/// Every counter has a stretch of memory of its own, so the two processors do not disturb
/// each other.
const APART: usize = 16;
const IN_WRITTEN: usize = 0;
const IN_READ: usize = APART;
const OUT_WRITTEN: usize = 2 * APART;
const OUT_PLAYED: usize = 3 * APART;
/// How often the driver has said that it stumbled.
const STUMBLED: usize = 4 * APART;
const COUNTERS: usize = 5 * APART;
/// In front of every block of input: its number, when it came (two halves), and how many
/// blocks of output were played by then.
const HEAD: usize = 4;

/// What a loaded driver delivers and takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    pub ins: u16,
    pub outs: u16,
    pub rate: u32,
    /// Frames in each block.
    pub block: u32,
}

impl Format {
    /// Numbers no sound card has come from a broken driver.
    pub fn is_sane(&self) -> bool {
        self.ins <= 512
            && self.outs <= 512
            && self.ins + self.outs > 0
            && (8_000..=768_000).contains(&self.rate)
            && (1..=32_768).contains(&self.block)
    }

    pub fn block_time(&self) -> Duration {
        Duration::from_secs_f64(f64::from(self.block) / f64::from(self.rate))
    }

    // Powers of two: the counters may run over.
    fn in_slots(&self) -> u32 {
        let secs = IN_SAMPLES / (self.rate * u32::from(self.ins)).max(1);
        (self.rate * secs.clamp(*IN_SECS.start(), *IN_SECS.end()) / self.block)
            .max(8)
            .next_power_of_two()
    }

    /// Blocks of output that can wait, at least a tenth of a second.
    pub fn out_slots(&self) -> u32 {
        (self.rate / 10 / self.block).max(4).next_power_of_two()
    }

    pub fn in_len(&self) -> usize {
        usize::from(self.ins) * self.block as usize
    }

    pub fn out_len(&self) -> usize {
        usize::from(self.outs) * self.block as usize
    }

    fn in_slot(&self, n: u32) -> usize {
        COUNTERS + (n % self.in_slots()) as usize * (HEAD + self.in_len())
    }

    fn out_slot(&self, n: u32) -> usize {
        let after_input = COUNTERS + self.in_slots() as usize * (HEAD + self.in_len());
        after_input + (n % self.out_slots()) as usize * self.out_len()
    }

    /// Size of the shared memory in 32-bit words.
    pub fn words(&self) -> usize {
        self.out_slot(0) + self.out_slots() as usize * self.out_len()
    }
}

/// Memory of at least [`Format::words`] words that starts out as zeros.
pub trait Words: Send {
    fn words(&self) -> &[AtomicU32];
}

/// The driver's side. Everything here happens inside the driver's own callback.
pub struct DriverEnd<M> {
    mem: M,
    fmt: Format,
    /// Blocks the driver has gone through, also those that found no room.
    number: u32,
    written: u32,
    played: u32,
}

impl<M: Words> DriverEnd<M> {
    pub fn new(mem: M, fmt: Format) -> Option<Self> {
        (fmt.is_sane() && mem.words().len() >= fmt.words()).then_some(Self {
            mem,
            fmt,
            number: 0,
            written: 0,
            played: 0,
        })
    }

    /// The interface went on without us for this many blocks.
    pub fn lost(&mut self, blocks: u32) {
        self.number = self.number.wrapping_add(blocks);
    }

    /// The driver says itself that it fell behind.
    pub fn stumbled(&self) {
        self.mem.words()[STUMBLED].fetch_add(1, Ordering::Relaxed);
    }

    /// One block at `now` (nanoseconds). `play` gets the samples to play, or `None`: silence.
    /// `record` gets the place for the new samples; it is not called when the recorder is so
    /// far behind that there is none. The next block then shows how much is missing.
    pub fn block(
        &mut self,
        now: u64,
        play: impl FnOnce(Option<&[AtomicU32]>),
        record: impl FnOnce(&[AtomicU32]),
    ) {
        let mem = self.mem.words();
        let waiting = mem[OUT_WRITTEN]
            .load(Ordering::Acquire)
            .wrapping_sub(self.played);
        if (1..=self.fmt.out_slots()).contains(&waiting) {
            let at = self.fmt.out_slot(self.played);
            play(Some(&mem[at..at + self.fmt.out_len()]));
            self.played = self.played.wrapping_add(1);
            mem[OUT_PLAYED].store(self.played, Ordering::Release);
        } else {
            play(None);
        }
        let unread = self
            .written
            .wrapping_sub(mem[IN_READ].load(Ordering::Acquire));
        if unread < self.fmt.in_slots() {
            let at = self.fmt.in_slot(self.written);
            for (i, v) in [self.number, now as u32, (now >> 32) as u32, self.played]
                .into_iter()
                .enumerate()
            {
                mem[at + i].store(v, Ordering::Relaxed);
            }
            record(&mem[at + HEAD..at + HEAD + self.fmt.in_len()]);
            self.written = self.written.wrapping_add(1);
            mem[IN_WRITTEN].store(self.written, Ordering::Release);
        }
        self.number = self.number.wrapping_add(1);
    }
}

/// The other side has left numbers that cannot be: its process has to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broken;

/// A block of input as it came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrived {
    /// When the driver handed it over, in nanoseconds of the clock both processes share.
    pub time: u64,
    /// Blocks lost before it.
    pub skipped: u32,
    /// Its number, counted by the driver's side.
    number: u32,
    /// Blocks of output played by then.
    played: u32,
}

/// The recorder's side.
pub struct RecorderEnd<M> {
    mem: M,
    fmt: Format,
    read: u32,
    /// The number the next block should have.
    next: u32,
    out_written: u32,
}

impl<M: Words> RecorderEnd<M> {
    pub fn new(mem: M, fmt: Format) -> Option<Self> {
        (fmt.is_sane() && mem.words().len() >= fmt.words()).then_some(Self {
            mem,
            fmt,
            read: 0,
            next: 0,
            out_written: 0,
        })
    }

    /// Changes whenever the driver has said that it stumbled.
    pub fn stumbles(&self) -> u32 {
        self.mem.words()[STUMBLED].load(Ordering::Relaxed)
    }

    fn unread(&self) -> Result<u32, Broken> {
        let written = self.mem.words()[IN_WRITTEN].load(Ordering::Acquire);
        let n = written.wrapping_sub(self.read);
        (n <= self.fmt.in_slots()).then_some(n).ok_or(Broken)
    }

    fn head(&self, slot: u32) -> Result<Arrived, Broken> {
        let at = self.fmt.in_slot(slot);
        let word = |i: usize| self.mem.words()[at + i].load(Ordering::Relaxed);
        // Blocks since the last one read: those still unread, and those that are missing.
        let since = word(0).wrapping_sub(self.next);
        let skipped = since.wrapping_sub(slot.wrapping_sub(self.read));
        // The recorder cannot have been held up for longer than this.
        if u64::from(skipped) * u64::from(self.fmt.block) > u64::from(self.fmt.rate) * 600 {
            return Err(Broken);
        }
        Ok(Arrived {
            time: u64::from(word(2)) << 32 | u64::from(word(1)),
            skipped,
            number: word(0),
            played: word(3),
        })
    }

    /// The latest block that is waiting to be read, without reading it.
    pub fn newest(&self) -> Result<Option<Arrived>, Broken> {
        match self.unread()? {
            0 => Ok(None),
            n => self.head(self.read.wrapping_add(n - 1)).map(Some),
        }
    }

    /// Read the oldest waiting block into `to` ([`Format::in_len`] samples).
    pub fn take(&mut self, to: &mut [f32]) -> Result<Option<Arrived>, Broken> {
        if self.unread()? == 0 {
            return Ok(None);
        }
        let head = self.head(self.read)?;
        let from = self.fmt.in_slot(self.read) + HEAD;
        let mem = self.mem.words();
        for (d, s) in to.iter_mut().zip(&mem[from..from + self.fmt.in_len()]) {
            *d = f32::from_bits(s.load(Ordering::Relaxed));
        }
        self.read = self.read.wrapping_add(1);
        mem[IN_READ].store(self.read, Ordering::Release);
        self.next = self.next.wrapping_add(head.skipped).wrapping_add(1);
        Ok(Some(head))
    }

    /// Blocks of output that were still waiting when `seen` came in.
    pub fn queued(&self, seen: &Arrived) -> Result<u32, Broken> {
        let n = self.out_written.wrapping_sub(seen.played);
        (n <= self.fmt.out_slots()).then_some(n).ok_or(Broken)
    }

    /// Blocks in which the driver found nothing to play, from `before` to `now`.
    pub fn missed(before: &Arrived, now: &Arrived) -> u32 {
        let since = now.number.wrapping_sub(before.number);
        since.saturating_sub(now.played.wrapping_sub(before.played))
    }

    /// Add a block of output. The caller keeps to [`Format::out_slots`].
    pub fn put(&mut self, samples: &[f32]) {
        let mem = self.mem.words();
        let at = self.fmt.out_slot(self.out_written);
        for (d, s) in mem[at..at + self.fmt.out_len()].iter().zip(samples) {
            d.store(s.to_bits(), Ordering::Relaxed);
        }
        self.out_written = self.out_written.wrapping_add(1);
        mem[OUT_WRITTEN].store(self.out_written, Ordering::Release);
    }
}

#[cfg(test)]
#[path = "asio_ring_tests.rs"]
pub(super) mod ring_tests;

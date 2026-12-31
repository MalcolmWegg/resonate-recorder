//! The way of the sound to the tape's own thread.

use crate::audio::audio_io::ArChunk;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(test)]
use std::sync::mpsc;
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// How much sound may wait in memory for a slow drive. A hard disk that wakes up or a card that
/// tidies itself up needs a few seconds, 20 is well past that. The tape is worth less memory than
/// a take, which gets 60.
pub(super) const MAX_WAIT_SECS: u64 = 20;

/// … and the same limit in samples (256 MB, like the pre-roll), for very many channels: enough for
/// the full 20 s of 64 channels at 48 kHz, and 5 s of them at 192 kHz.
pub(super) const MAX_WAIT_SAMPLES: u64 = 64 * 1024 * 1024;

/// Seconds on the tape without a new hole until the operator is no longer told of the last one.
pub(super) const WELL_AFTER_SECS: u64 = 10;

/// Sound on its way to the tape, seen from both ends.
#[derive(Default)]
pub(super) struct TapeQueue {
    /// Samples waiting for the drive.
    pub(super) waiting: AtomicU64,
    /// Frames that never got to the tape. 0 again once it has gone well for a while.
    pub(super) lost: AtomicU64,
    /// The drive was too far behind and has not caught up yet.
    pub(super) catching_up: AtomicBool,
}

/// Where the capture worker leaves sound for the tape. Never waits.
pub struct TapeSink {
    pub(super) tx: Sender<ArChunk>,
    pub(super) queue: Arc<TapeQueue>,
    pub(super) limit: u64,
}

/// Knows when the tape goes well again after a hole.
pub(super) struct Recovery {
    /// With no more samples than this waiting the drive keeps up.
    pub(super) kept_up: u64,
    pub(super) lost: u64,
    pub(super) good: u64,
}

impl TapeSink {
    /// `false` = the drive is too far behind, or the tape has ended.
    ///
    /// Once it was too far behind, nothing more is taken until half of what waits is written.
    /// Every hole begins a new file: if each block went in as soon as there is room for one, a
    /// slow drive would have to make a hundred files a second on top.
    pub fn send(&self, chunk: ArChunk) -> bool {
        let n = chunk.samples.len() as u64;
        let waiting = self.queue.waiting.load(Ordering::Acquire);
        let behind = self.queue.catching_up.load(Ordering::Relaxed);
        let room = if behind { self.limit / 2 } else { self.limit };
        let full = waiting > 0 && waiting + n > room;
        if full != behind {
            self.queue.catching_up.store(full, Ordering::Relaxed);
        }
        if full {
            return false;
        }
        self.queue.waiting.fetch_add(n, Ordering::AcqRel);
        self.tx.send(chunk).is_ok()
    }

    /// Sound that did not get to the tape: the operator is told.
    pub fn lost(&self, frames: u64) {
        self.queue.lost.fetch_add(frames, Ordering::AcqRel);
    }

    #[cfg(test)]
    pub fn into_memory(limit: u64) -> (Self, mpsc::Receiver<ArChunk>) {
        let (tx, rx) = mpsc::channel();
        let queue = Arc::default();
        (Self { tx, queue, limit }, rx)
    }
}

impl Recovery {
    /// `frames` more are on the tape. Only time in which the drive keeps up counts.
    pub(super) fn wrote(&mut self, frames: u64, rate: u32, queue: &TapeQueue) {
        let lost = queue.lost.load(Ordering::Acquire);
        if lost == 0 {
            return;
        }
        if lost != self.lost || queue.waiting.load(Ordering::Acquire) > self.kept_up {
            (self.lost, self.good) = (lost, 0);
            return;
        }
        self.good += frames;
        if self.good >= WELL_AFTER_SECS * u64::from(rate) {
            // Unless more got lost this very moment.
            let _ = (queue.lost).compare_exchange(lost, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }
}

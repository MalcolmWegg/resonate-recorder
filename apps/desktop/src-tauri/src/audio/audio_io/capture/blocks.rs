//! Memory for the blocks of sound the worker hands on. It is made ready before it is needed and
//! used again and again: on a computer whose memory is full, new memory can take seconds, and
//! that time must never be spent by the sound worker.
//!
//! Each block is lent to the drives, the tape or the headphones and is free again when the last
//! of them is done with it, whatever became of the others: a drive that hangs keeps what it has
//! and nothing else. When few are left, a thread of its own makes more. Only if there is
//! none at all the worker makes one itself.

use crate::audio::live_dsp_bridge::room;
use crate::system::fast_thread;
use std::collections::VecDeque;
use std::sync::Arc;

use crossbeam_channel::{bounded, Receiver, Sender};

pub(super) type Block = Arc<Vec<f32>>;

/// This much sound has room in the blocks that are kept ready …
const READY_SECS: usize = 10;
/// … but in no more than this many samples (96 MB) and blocks.
const READY_SAMPLES: usize = 24_000_000;
const READY_BLOCKS: usize = 16_384;
/// Blocks looked at to learn how much the interface gives at once.
const LEARN_FROM: usize = 50;
/// Lent blocks that are looked at each time. At most three are lent in that time, so what is free
/// again is found long before it adds up.
const LOOK_AT: usize = 16;

enum Order {
    /// So many blocks, each with room for so many samples.
    Make(usize, usize),
    /// Give the memory back to the system.
    Away(Block),
}

pub(super) struct Blocks {
    ch: usize,
    rate: usize,
    /// Samples there is room for in each. 0 = not known yet.
    size: usize,
    /// How many are kept ready.
    ready: usize,
    seen: usize,
    /// Frames that came in at once.
    amounts: [usize; LEARN_FROM],
    /// Taken from the front and put back at the end, so none lies unused for long: what is not
    /// used goes to the swap file first.
    free: VecDeque<Block>,
    /// Looked through in turns.
    lent: VecDeque<Block>,
    ordered: usize,
    orders: Option<Sender<Order>>,
    made: Receiver<Block>,
}

impl Blocks {
    pub fn new(ch: usize, rate: u32) -> Self {
        let (orders, todo) = bounded::<Order>(256);
        let (done, made) = bounded(READY_BLOCKS);
        let started = fast_thread::spawn("rr-blocks", move || {
            for order in todo {
                let (blocks, samples) = match order {
                    Order::Make(blocks, samples) => (blocks, samples),
                    Order::Away(block) => {
                        drop(block);
                        continue;
                    }
                };
                for _ in 0..blocks {
                    if done.send(Arc::new(room(samples))).is_err() {
                        return;
                    }
                }
            }
        });
        Self {
            ch: ch.max(1),
            rate: rate as usize,
            size: 0,
            ready: 0,
            seen: 0,
            amounts: [0; LEARN_FROM],
            free: VecDeque::with_capacity(2 * READY_BLOCKS),
            lent: VecDeque::with_capacity(2 * READY_BLOCKS),
            ordered: 0,
            orders: started.is_ok().then_some(orders),
            made,
        }
    }

    /// Samples to work on at once. After a long wait there is much to do, and nobody is to need
    /// the memory for all of it in one piece.
    pub fn at_once(&self) -> usize {
        match self.size {
            0 => self.quarter(),
            size => size,
        }
    }

    fn quarter(&self) -> usize {
        self.ch * (self.rate / 4).max(1)
    }

    /// So many frames came in at once.
    pub fn learn(&mut self, frames: usize) {
        if self.size > 0 || frames == 0 {
            return;
        }
        // More than 25 ms was a wait and is not what the interface does.
        let most = (self.rate / 40).max(64);
        if let Some(amount) = self.amounts.get_mut(self.seen) {
            *amount = frames.min(most);
        }
        self.seen += 1;
        if self.seen >= LEARN_FROM {
            // The usual amount, not the largest: what waits for a slow drive would take up twice
            // the memory if the blocks were half empty.
            self.amounts.sort_unstable();
            let usual = self.amounts[LEARN_FROM / 2];
            self.size = self.ch * usual.max(64).next_power_of_two();
            let samples = (READY_SECS * self.rate * self.ch).min(READY_SAMPLES);
            self.ready = (samples / self.size).clamp(16, READY_BLOCKS);
            self.look();
        }
    }

    /// Take back what nobody uses any more, and see to it that enough is ready.
    fn look(&mut self) {
        while let Ok(block) = self.made.try_recv() {
            self.ordered = self.ordered.saturating_sub(1);
            self.free.push_back(block);
        }
        for _ in 0..LOOK_AT.min(self.lent.len()) {
            match self.lent.pop_front() {
                Some(b) if Arc::strong_count(&b) == 1 => self.free.push_back(b),
                Some(b) => self.lent.push_back(b),
                None => break,
            }
        }
        let Some(orders) = &self.orders else {
            return;
        };
        let there = self.free.len() + self.ordered;
        if there < self.ready.div_ceil(2) {
            let more = self.ready - there;
            if orders.try_send(Order::Make(more, self.size)).is_ok() {
                self.ordered += more;
            }
        }
        // After a drive was far behind there are many more than are needed.
        while self.free.len() > 2 * self.ready.max(1) {
            let Some(block) = self.free.pop_back() else {
                break;
            };
            if orders.try_send(Order::Away(block)).is_err() {
                break;
            }
        }
    }

    /// A block with this sound in it, for the worker alone. [`Self::lend`] it before it goes on.
    pub fn with(&mut self, sound: &[f32]) -> Block {
        self.look();
        let fits = self.size > 0 && sound.len() <= self.size;
        let ready = if fits { self.free.pop_front() } else { None };
        let mut block =
            ready.unwrap_or_else(|| Arc::new(Vec::with_capacity(sound.len().max(self.size))));
        fill(&mut block, sound);
        block
    }

    /// It goes to others now, and comes back when they are done with it.
    pub fn lend(&mut self, block: &Block) {
        if self.size > 0 && block.capacity() >= self.size {
            self.lent.push_back(Arc::clone(block));
        }
    }
}

/// Put `sound` in place of what is in `block`.
pub(super) fn fill(block: &mut Block, sound: &[f32]) {
    let samples = Arc::make_mut(block);
    samples.clear();
    samples.extend_from_slice(sound);
}

#[cfg(test)]
#[path = "blocks_tests.rs"]
mod tests;

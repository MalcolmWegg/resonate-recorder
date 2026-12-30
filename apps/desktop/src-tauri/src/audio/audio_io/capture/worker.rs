//! The thread between the driver callback and everything that uses the sound.

use super::super::*;
use super::callback::Hole;
use super::sinks::WorkerSinks;
use crate::audio::live_dsp_bridge::room;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Pull the whole frames that are in the ring into `block`, `most` samples of them. Returns
/// frames moved.
pub(super) fn drain_ring(
    cons: &mut rtrb::Consumer<f32>,
    ch: usize,
    most: usize,
    block: &mut Vec<f32>,
) -> usize {
    let avail = cons.slots().min(most);
    let n = avail - avail % ch;
    block.clear();
    if n == 0 {
        return 0;
    }
    if let Ok(chunk) = cons.read_chunk(n) {
        let (a, b) = chunk.as_slices();
        block.extend_from_slice(a);
        block.extend_from_slice(b);
        chunk.commit_all();
    }
    block.len() / ch
}

/// The thread between the driver's callback and everything that uses the sound.
pub(super) struct Worker {
    cons: rtrb::Consumer<f32>,
    holes: rtrb::Consumer<Hole>,
    ch: usize,
    sample_rate: u32,
    live_dsp: Arc<LiveDspTap>,
    sinks: WorkerSinks,
    block: Vec<f32>,
    /// Samples of `block` that are dealt with.
    at: usize,
    /// Samples dealt with since the stream began.
    done: u64,
    /// Where `live_dsp` stands when what is being worked on is done.
    due_abs: u64,
}

pub(super) fn run_capture_worker(mut worker: Worker, cmd_rx: Receiver<WorkerCmd>) {
    loop {
        // The thread must outlive any fault: without it there is no take, no timecode, nothing.
        // A part that failed is never tried again.
        let run = || while worker.turn(&cmd_rx) {};
        if catch_unwind(AssertUnwindSafe(run)).is_ok() {
            break;
        }
        worker.after_fault();
        // Whatever it is, it must not keep a processor busy.
        std::thread::sleep(Duration::from_millis(2));
    }
}

impl Worker {
    pub(super) fn new(
        cons: rtrb::Consumer<f32>,
        holes: rtrb::Consumer<Hole>,
        (ch, sample_rate): (usize, u32),
        live_dsp: Arc<LiveDspTap>,
        sinks: WorkerSinks,
    ) -> Self {
        Self {
            cons,
            holes,
            ch,
            sample_rate,
            live_dsp,
            sinks,
            block: room(ch * (sample_rate as usize / 4).max(1)),
            at: 0,
            done: 0,
            due_abs: 0,
        }
    }

    /// Hand on everything that is in the ring now.
    fn flush(&mut self) {
        let mut due = self.cons.slots() + self.block.len() - self.at;
        while due > 0 {
            let moved = self.pump() * self.ch;
            if moved == 0 {
                break;
            }
            due = due.saturating_sub(moved);
        }
    }

    /// Hand on what has come in, one block at a time ([`Blocks::at_once`]). Returns the frames
    /// of it.
    ///
    /// [`Blocks::at_once`]: super::blocks::Blocks::at_once
    fn pump(&mut self) -> usize {
        let (ch, rate) = (self.ch, self.sample_rate);
        let mut behind = 0;
        if self.at >= self.block.len() {
            behind += self.cons.slots();
            let most = self.sinks.blocks.at_once();
            drain_ring(&mut self.cons, ch, most, &mut self.block);
            self.at = 0;
        }
        self.sinks.slowest.did("the ring");
        let moved = (self.block.len() - self.at) / ch;
        self.sinks.blocks.learn(behind.max(moved * ch) / ch);
        let behind = moved.max(behind / ch);
        self.sinks.behind = Duration::from_secs_f64(behind as f64 / f64::from(rate));
        loop {
            let rest = self.block.len() - self.at;
            let end = self.done + rest as u64;
            let hole = self.holes.peek().ok().copied().filter(|h| h.at <= end);
            let n = hole.map_or(rest, |h| h.at.saturating_sub(self.done) as usize);
            let part = self.at..self.at + n;
            // Counted first: whatever goes wrong with a part, it is not tried again.
            self.at += n;
            self.done += n as u64;
            self.due_abs = self.live_dsp.abs_frames() + (n / ch) as u64;
            #[cfg(test)]
            if n > 0 {
                self.sinks.breaks.at("worker");
            }
            self.sinks
                .process(&self.live_dsp, &self.block[part], ch, rate);
            let Some(hole) = hole else { break };
            let _ = self.holes.pop();
            self.note_hole(hole.samples / ch as u64);
            self.due_abs = self.live_dsp.abs_frames() + hole.samples / ch as u64;
            self.sinks.fill(&self.live_dsp, hole.samples, ch, rate);
        }
        moved
    }

    /// For whoever looks for the cause: if this thread stood still for longer than the ring
    /// lasts, the sound was lost here. If not, it never got as far as the ring.
    fn note_hole(&mut self, frames: u64) {
        let ms = frames * 1_000 / u64::from(self.sample_rate.max(1));
        let longest = self.sinks.slowest.tell();
        crate::system::error_log::note(&format!(
            "{ms} ms of sound are missing; the sound worker had waited {longest}"
        ));
    }

    /// One look at what has come in and what is asked for. `false` = the stream is over.
    fn turn(&mut self, cmd_rx: &Receiver<WorkerCmd>) -> bool {
        #[cfg(test)]
        self.sinks.breaks.turns.fetch_add(1, Ordering::AcqRel);
        self.sinks.slowest.did("the commands and its sleep");
        let moved = self.pump();
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                WorkerCmd::AttachRecord {
                    feed,
                    preroll_frames,
                    reply,
                } => {
                    self.flush();
                    let _ = reply.send(self.attach(feed, preroll_frames));
                }
                WorkerCmd::DetachRecord { reply } => {
                    // Flush everything already captured into the take before detaching.
                    self.flush();
                    self.sinks.take = None;
                    let _ = reply.send(());
                }
            }
        }
        if moved == 0 {
            if self.cons.is_abandoned() && self.cons.slots() < self.ch {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }

    fn attach(&mut self, mut feed: TakeFeed, wanted: u64) -> RecordAttachInfo {
        let ch = self.ch;
        let (pre, now_abs) = self.live_dsp.snapshot_last(wanted);
        let preroll_frames = (pre.len() / ch) as u64;
        let start_abs_frame = now_abs.saturating_sub(preroll_frames);
        for chunk in pre.chunks(ch * PREROLL_CHUNK_FRAMES) {
            feed.push(chunk.to_vec());
        }
        self.sinks.take = Some(feed);
        self.sinks.jobs.worker_fault = false;
        RecordAttachInfo {
            preroll_frames,
            start_abs_frame,
            lost_frames: self.sinks.filled.since(start_abs_frame),
            now_abs_frame: now_abs,
            sample_rate: self.sample_rate,
            ltc_anchor: self.live_dsp.ltc_snapshot().anchor,
        }
    }

    /// Something nobody thought of went wrong. The part that was being worked on becomes silence
    /// where it did not arrive, so that what follows still stands at its time.
    fn after_fault(&mut self) {
        let sinks = &mut self.sinks;
        let real = !std::mem::take(&mut sinks.filling);
        let missing = self.due_abs.saturating_sub(self.live_dsp.abs_frames());
        self.due_abs = 0;
        let quiet = Arc::clone(&sinks.quiet);
        let most = (sinks.blocks.at_once() / self.ch).clamp(1, 4096);
        let mut left = missing as usize;
        if real {
            let samples = missing * self.ch as u64;
            sinks
                .health
                .dropped_samples
                .fetch_add(samples, Ordering::Relaxed);
        }
        while left > 0 {
            let n = left.min(most);
            let part = sinks.blocks.with(&quiet[..n * self.ch]);
            sinks.blocks.lend(&part);
            // Without the count, which is done above.
            sinks.filling = true;
            sinks.feed_take(&part, self.ch);
            sinks.filling = false;
            self.live_dsp.push_block(&part);
            left -= n;
        }
        sinks.filled.note(self.live_dsp.abs_frames(), missing);
        sinks.jobs.worker_fault = true;
        sinks.jobs.tell(&sinks.health);
    }
}

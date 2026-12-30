//! Everything that gets the sound from the worker, the take first.

use super::super::side_job::SideJob;
use super::super::*;
use super::blocks::{fill, Blocks};
use super::slowest::Slowest;
#[cfg(test)]
use std::sync::atomic::AtomicU64;

/// Longer holes than this are not filled: the computer was asleep, or the input long gone.
pub(super) const MAX_FILL_SECS: u64 = 600;

/// The jobs that hang on the worker beside the take, each with its own faults.
#[derive(Default)]
pub(super) struct SideJobs {
    pub(super) talkback: SideJob,
    pub(super) tape: SideJob,
    pub(super) phones: SideJob,
    pub(super) ltc_fails: bool,
    /// The worker itself had a fault, and with it went a piece of sound.
    pub(super) worker_fault: bool,
    /// What the operator was told last.
    pub(super) told: [bool; 5],
}

pub(super) struct WorkerSinks {
    pub(super) take: Option<TakeFeed>,
    pub(super) ar_sink: RecordSinkSlot,
    pub(super) bus_slot: BusMonitorSlot,
    pub(super) health: Arc<CaptureHealth>,
    pub(super) talkback: Arc<TalkbackInput>,
    pub(super) slate_gate: SlateGate,
    /// How long ago the first sample of what is being processed came in.
    pub(super) behind: Duration,
    pub(super) filled: Filled,
    /// Silence is being put in for sound that is counted as lost already.
    pub(super) filling: bool,
    pub(super) jobs: SideJobs,
    pub(super) slowest: Slowest,
    pub(super) blocks: Blocks,
    /// Silence of 4096 frames.
    pub(super) quiet: Arc<[f32]>,
    #[cfg(test)]
    pub(super) breaks: Arc<Faults>,
}

/// Silence for the talkback mic, whatever state the talkback is in.
fn silence_mic(kept: &mut [f32], ch: usize, mic: Option<usize>) {
    if let Some(mic) = mic.filter(|m| *m < ch) {
        for frame in kept.chunks_mut(ch) {
            if let Some(s) = frame.get_mut(mic) {
                *s = 0.0;
            }
        }
    }
}

/// Where silence stands in for lost sound: a take that begins with sound from before REC has to
/// tell of the holes in it.
#[derive(Default)]
pub(super) struct Filled(std::collections::VecDeque<(u64, u64)>);

/// Where tests put their faults, and see how often the worker has looked for work.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Faults {
    pub(super) step: Mutex<&'static str>,
    pub(super) turns: AtomicU64,
}

impl SideJobs {
    /// Tell what does not work now, if that has changed.
    pub(super) fn tell(&mut self, health: &CaptureHealth) {
        let now = [
            self.worker_fault,
            self.talkback.is_failing(),
            self.tape.is_failing(),
            self.phones.is_failing(),
            self.ltc_fails,
        ];
        if now == self.told {
            return;
        }
        self.told = now;
        let missing = [
            "some sound was lost by a fault in the recorder itself",
            "SLATE is not recorded",
            "Always-Record gets no sound",
            "headphones and outputs get no live sound",
            "the LTC input is not read",
        ];
        let what: Vec<&str> = (now.iter().zip(missing))
            .filter_map(|(on, what)| on.then_some(what))
            .collect();
        health.tell_side_fault((!what.is_empty()).then(|| what.join(", ")));
    }
}

impl WorkerSinks {
    pub(super) fn new(
        (ch, sr): (usize, u32),
        ar_sink: RecordSinkSlot,
        bus_slot: BusMonitorSlot,
        health: Arc<CaptureHealth>,
        talkback: Arc<TalkbackInput>,
    ) -> Self {
        Self {
            take: None,
            ar_sink,
            bus_slot,
            health,
            talkback,
            slate_gate: SlateGate::default(),
            behind: Duration::ZERO,
            filled: Filled::default(),
            filling: false,
            jobs: SideJobs::default(),
            slowest: Slowest::default(),
            blocks: Blocks::new(ch, sr),
            quiet: vec![0.0; ch * 4096].into(),
            #[cfg(test)]
            breaks: Arc::default(),
        }
    }
}

impl WorkerSinks {
    /// Silence standing in for lost audio. Headphones never waited for it, so they skip it.
    pub(super) fn fill(&mut self, live_dsp: &LiveDspTap, samples: u64, ch: usize, sr: u32) {
        if samples > MAX_FILL_SECS * u64::from(sr) * ch as u64 {
            self.health.left_out.fetch_add(samples, Ordering::Relaxed);
            return;
        }
        let quiet = Arc::clone(&self.quiet);
        let mut left = samples as usize - samples as usize % ch;
        self.filling = true;
        while left > 0 {
            let n = left.min(quiet.len()).min(self.blocks.at_once());
            self.process(live_dsp, &quiet[..n], ch, sr);
            left -= n;
        }
        self.filling = false;
        self.filled
            .note(live_dsp.abs_frames(), samples / ch.max(1) as u64);
    }

    /// The take comes first. Everything else has its faults to itself ([`SideJob`]).
    pub(super) fn process(&mut self, live_dsp: &LiveDspTap, block: &[f32], ch: usize, sr: u32) {
        if block.is_empty() {
            return;
        }
        let frames = (block.len() / ch) as u64;
        #[cfg(test)]
        let breaks = Arc::clone(&self.breaks);
        // PRIVATE LINE must never be recorded (Q62): in all that is kept the talkback mic is
        // silence. Only SLATE gets through, if a track is chosen for it. If that decision
        // fails, nothing of the mic gets through.
        let mut kept = self.blocks.with(block);
        let clean = self.jobs.talkback.run(frames, sr, || {
            #[cfg(test)]
            breaks.at("talkback");
            let kept = Arc::make_mut(&mut kept);
            let gate = &mut self.slate_gate;
            self.talkback.clean(kept, ch, sr, self.behind, gate);
        });
        if clean.is_none() {
            self.slate_gate = SlateGate::default();
            fill(&mut kept, block);
            let kept = Arc::make_mut(&mut kept).as_mut_slice();
            silence_mic(kept, ch, self.talkback.get());
        }
        self.blocks.lend(&kept);
        self.slowest.did("talkback");
        self.feed_take(&kept, ch);
        self.slowest.did("the take");

        let (start_abs, ltc_works) = live_dsp.push_block(&kept);
        self.jobs.ltc_fails = !ltc_works;
        self.slowest.did("timecode and pre-roll");

        let real = !self.filling;
        let taped = self.jobs.tape.run(frames, sr, || {
            let sink = open_slot(&self.ar_sink);
            #[cfg(test)]
            breaks.at("tape");
            if let Some(tape) = sink.as_ref() {
                // Never waits. What does not fit is told, and the writer sees the gap via
                // `abs_frame` and starts a new segment with the correct TimeReference.
                let fits = tape.send(ArChunk {
                    abs_frame: start_abs,
                    samples: Arc::clone(&kept),
                });
                if !fits && real {
                    tape.lost(frames);
                }
            }
        });
        if taped.is_none() && real {
            if let Some(tape) = open_slot(&self.ar_sink).as_ref() {
                tape.lost(frames);
            }
        }
        self.slowest.did("the tape");
        if real {
            self.jobs.phones.run(frames, sr, || {
                let slot = open_slot(&self.bus_slot);
                #[cfg(test)]
                breaks.at("phones");
                if let Some(tx) = slot.as_ref().filter(|tx| !tx.is_full()) {
                    let heard = self.blocks.with(block);
                    self.blocks.lend(&heard);
                    let _ = tx.try_send((heard, ch, sr));
                }
            });
        }
        self.jobs.tell(&self.health);
        self.slowest.did("headphones");
    }

    /// Never waits for a drive, so a bad one cannot hold up timecode or headphones.
    pub(super) fn feed_take(&mut self, kept: &Arc<Vec<f32>>, ch: usize) {
        let Some(take) = self.take.as_mut() else {
            return;
        };
        let fed = take.push(Arc::clone(kept));
        if !self.filling {
            self.health
                .dropped_samples
                .fetch_add(fed.lost * ch as u64, Ordering::Relaxed);
        }
        if !fed.recording {
            self.take = None;
        }
    }
}

#[cfg(test)]
impl Faults {
    pub(super) fn at(&self, name: &str) {
        let broken = *open_slot(&self.step);
        assert!(broken != name, "{name}: fault on purpose");
    }
}

impl Filled {
    /// `frames` of silence end at the absolute frame `end`.
    pub(super) fn note(&mut self, end: u64, frames: u64) {
        if self.0.len() >= 256 {
            self.0.pop_front();
        }
        self.0.push_back((end, frames));
    }

    /// Frames of silence after the absolute frame `start`.
    pub(super) fn since(&self, start: u64) -> u64 {
        let after = |(end, frames): &(u64, u64)| end.saturating_sub(start).min(*frames);
        self.0.iter().map(after).sum()
    }
}

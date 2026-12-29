//! Real-time capture: `cpal` callback -> lock-free SPSC ring -> capture worker thread.
//! The callback never allocates or locks; the worker feeds the pre-roll/LTC ring, the disk
//! sink, Always-Record and the bus monitor. Only the bus monitor gets the talkback mic.

use super::device_gap::DeviceGap;
use super::keep_alive::{keep_alive, start_stream, ToldIfItDies};
use super::open_gate::{open_timeout, opening};
use super::side_job::SideJob;
use super::*;
use crate::system::fast_thread;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Longer holes than this are not filled: the computer was asleep, or the input long gone.
const MAX_FILL_SECS: u64 = 600;

/// Audio went missing after `at` samples: the worker puts `samples` of silence there, so what
/// follows still matches its timecode.
#[derive(Clone, Copy)]
pub(super) struct Hole {
    at: u64,
    samples: u64,
}

/// Real-time capture state owned by the `cpal` callback closure.
pub(super) struct RtCapture {
    producer: rtrb::Producer<f32>,
    holes: rtrb::Producer<Hole>,
    /// Samples pushed to `producer` so far.
    pushed: u64,
    /// Lost samples not yet handed to `holes`.
    missing: u64,
    scratch: Vec<f32>,
    tap: Arc<LiveMeterTap>,
    health: Arc<CaptureHealth>,
    /// The device opened in time. Before that its sound and errors touch nothing: another
    /// device may be in use.
    pub(super) in_use: Arc<AtomicBool>,
    channels: usize,
    sample_rate: u32,
    gap: DeviceGap,
    started: std::time::Instant,
    /// WASAPI stamps every packet with the computer's clock.
    wasapi: bool,
    first_packet: Option<cpal::StreamInstant>,
}

impl RtCapture {
    fn lose(&mut self, samples: u64) {
        self.health
            .dropped_samples
            .fetch_add(samples, Ordering::Relaxed);
        self.missing += samples;
    }

    /// Sound from an ASIO driver's own process.
    #[cfg(any(test, all(windows, feature = "asio")))]
    pub(super) fn driver_block(&mut self, b: &super::asio_pump::Block<'_>) {
        let frames = b.samples.len() / self.channels.max(1);
        self.health.runs_at.store(b.runs_at, Ordering::Relaxed);
        if b.skipped > 0 {
            self.lose(b.skipped * self.channels.max(1) as u64);
            self.gap.skipped(b.skipped, self.sample_rate);
        }
        let len = frames as f64 / f64::from(self.sample_rate.max(1));
        let at = self.started.elapsed().as_secs_f64() - b.age.as_secs_f64() - len;
        self.place(at, frames);
        self.process(b.samples, conv_f32);
    }

    /// The same stream goes on after a pause.
    pub(super) fn resumed(&mut self) {
        self.gap.resumed();
    }

    /// Notice audio that was lost before it reached us.
    pub(super) fn check_gap(&mut self, samples: usize, ts: cpal::InputStreamTimestamp) {
        let ch = self.channels.max(1);
        let at = if self.wasapi {
            let first = self.first_packet.get_or_insert(ts.capture);
            let at = ts.capture.duration_since(first).unwrap_or_default();
            at.as_secs_f64()
        } else {
            // Elsewhere stamps start over after a hiccup. A packet holds everything up to now,
            // unless the sound system says its audio is older still.
            let age = ts.callback.duration_since(&ts.capture).unwrap_or_default();
            let len = (samples / ch) as f64 / f64::from(self.sample_rate.max(1));
            self.started.elapsed().as_secs_f64() - age.as_secs_f64().max(len)
        };
        self.place(at, samples / ch);
    }

    /// The first of these frames was captured at `at` seconds.
    fn place(&mut self, at: f64, frames: usize) {
        let lost = self.gap.packet(at, frames, self.sample_rate);
        if lost > 0 {
            self.lose(lost * self.channels.max(1) as u64);
        }
    }

    #[inline]
    pub(super) fn process<T: Copy>(&mut self, data: &[T], conv: fn(T) -> f32) {
        let ch = self.channels.max(1);
        let frames = data.len() / ch;
        self.health.timing.on_callback(frames, self.sample_rate);
        self.health
            .frames_captured
            .fetch_add(frames as u64, Ordering::Relaxed);
        self.health
            .last_buffer_frames
            .store(frames as u32, Ordering::Relaxed);
        if self.scratch.len() < data.len() {
            // Only if the driver delivers a larger buffer than pre-allocated (rare).
            self.scratch.resize(data.len(), 0.0);
        }
        let n = data.len() - data.len() % ch;
        let buf = &mut self.scratch[..n];
        for (d, &s) in buf.iter_mut().zip(data.iter()) {
            let v = conv(s);
            *d = if v.is_finite() { v } else { 0.0 };
        }
        self.tap.push_interleaved_f32(buf, ch);
        let free = self.producer.slots();
        let fit = n.min(free - free % ch);
        if fit > 0 {
            // Announce the hole before the audio that follows it.
            let hole = Hole {
                at: self.pushed,
                samples: self.missing,
            };
            if hole.samples > 0 && self.holes.push(hole).is_ok() {
                self.missing = 0;
            }
            if self.producer.push_entire_slice(&buf[..fit]).is_ok() {
                self.pushed += fit as u64;
            }
        }
        if fit < n {
            self.lose((n - fit) as u64);
        }
    }
}

pub(super) fn conv_f32(s: f32) -> f32 {
    s
}
pub(super) fn conv_i16(s: i16) -> f32 {
    f32::from(s) / 32_768.0
}
pub(super) fn conv_u16(s: u16) -> f32 {
    (f32::from(s) - 32_768.0) / 32_768.0
}
pub(super) fn conv_i32(s: i32) -> f32 {
    (f64::from(s) / 2_147_483_648.0) as f32
}
pub(super) fn conv_u32(s: u32) -> f32 {
    ((f64::from(s) - 2_147_483_648.0) / 2_147_483_648.0) as f32
}
pub(super) fn conv_f64(s: f64) -> f32 {
    s as f32
}

/// Open a capture stream (blocks for up to [`open_timeout`]). Must NOT be called with the engine lock held.
pub fn open_capture(req: OpenRequest) -> Result<OpenedStream, String> {
    let (opener, waiting) = opening::<(usize, u32, Option<String>)>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let OpenRequest {
        input_id,
        output_id,
        desired_sample_rate,
        tap,
        live_dsp,
        health,
        ar_sink,
        bus_slot,
        talkback,
    } = req;
    let target_id = input_id.clone();
    let both_ways = output_id.trim_start_matches("out:") == input_id;
    #[cfg(all(windows, feature = "asio"))]
    super::asio::prepare(&target_id);

    fast_thread::spawn("rr-capture", move || {
        let _told = ToldIfItDies(Arc::clone(&health));
        let need = Need {
            rate: Some(desired_sample_rate),
            both: both_ways,
        };
        let dev = match find_device(&target_id, true, need) {
            Ok(d) => d,
            Err(e) => {
                opener.answer(Err(format!("Input: {e}")));
                return;
            }
        };
        let (cfg, warning) = match pick_config(&dev, true, desired_sample_rate) {
            Ok(v) => v,
            Err(e) => {
                opener.answer(Err(e));
                return;
            }
        };
        let ch = (cfg.channels() as usize).max(1);
        let sr = cfg.sample_rate().0;
        let in_time = opener.in_time(|| {
            live_dsp.configure_stream(ch, sr);
            tap.reset();
        });
        if in_time.is_none() {
            return;
        }
        let (producer, consumer) =
            rtrb::RingBuffer::<f32>::new(ch * sr as usize * CAPTURE_RING_SECS);
        let (holes, hole_rx) = rtrb::RingBuffer::<Hole>::new(1024);
        let in_use = Arc::new(AtomicBool::new(false));
        let rt = RtCapture {
            producer,
            holes,
            pushed: 0,
            missing: 0,
            scratch: vec![0.0; ch * 16_384],
            tap: Arc::clone(&tap),
            health: Arc::clone(&health),
            in_use: Arc::clone(&in_use),
            channels: ch,
            sample_rate: sr,
            gap: if dev.is_asio() {
                DeviceGap::for_asio()
            } else {
                DeviceGap::default()
            },
            started: std::time::Instant::now(),
            wasapi: cfg!(windows) && !dev.is_asio(),
            first_packet: None,
        };
        let (back_tx, back_rx) = mpsc::channel();
        let stream = match start_stream(&dev, &cfg, rt, &health, &back_tx) {
            Ok(s) => s,
            Err(e) => {
                opener.answer(Err(e));
                return;
            }
        };
        let worker_dsp = Arc::clone(&live_dsp);
        let worker_health = Arc::clone(&health);
        let worker = opener.in_time(|| {
            let sinks = WorkerSinks::new(ar_sink, bus_slot, worker_health, talkback);
            let worker = Worker::new(consumer, hole_rx, (ch, sr), worker_dsp, sinks);
            let started = fast_thread::spawn("rr-sound", move || {
                fast_thread::for_disk();
                run_capture_worker(worker, cmd_rx)
            });
            match started {
                Ok(worker) => {
                    in_use.store(true, Ordering::Release);
                    opener.answer(Ok((ch, sr, warning)));
                    Some(worker)
                }
                Err(e) => {
                    opener.answer(Err(e));
                    None
                }
            }
        });
        // Too late, or nobody to take the sound: close it again.
        let Some(worker) = worker.flatten() else {
            return;
        };
        keep_alive(
            (stream, dev),
            (&target_id, need),
            (ch, sr),
            &health,
            (back_tx, back_rx),
            &worker,
            &stop_rx,
        );
        let _ = worker.join();
    })?;

    let (channels, sample_rate, warning) = waiting.wait(
        open_timeout(&input_id),
        "Timed out opening audio input stream",
    )?;
    Ok(OpenedStream {
        input_id,
        output_id,
        channels,
        sample_rate,
        warning,
        stop_tx,
        cmd_tx,
    })
}

/// Pull every whole frame currently in the ring into `block`. Returns frames moved.
fn drain_ring(cons: &mut rtrb::Consumer<f32>, ch: usize, block: &mut Vec<f32>) -> usize {
    let avail = cons.slots();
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

/// The jobs that hang on the worker beside the take, each with its own faults.
#[derive(Default)]
struct SideJobs {
    talkback: SideJob,
    tape: SideJob,
    phones: SideJob,
    ltc_fails: bool,
    /// The worker itself had a fault, and with it went a piece of sound.
    worker_fault: bool,
    /// What the operator was told last.
    told: [bool; 5],
}

impl SideJobs {
    /// Tell what does not work now, if that has changed.
    fn tell(&mut self, health: &CaptureHealth) {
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

struct WorkerSinks {
    take: Option<TakeFeed>,
    ar_sink: RecordSinkSlot,
    bus_slot: BusMonitorSlot,
    health: Arc<CaptureHealth>,
    talkback: Arc<TalkbackInput>,
    slate_gate: SlateGate,
    /// How long ago the first sample of what is being processed came in.
    behind: Duration,
    filled: Filled,
    /// Silence is being put in for sound that is counted as lost already.
    filling: bool,
    jobs: SideJobs,
    #[cfg(test)]
    breaks: Arc<Faults>,
}

impl WorkerSinks {
    fn new(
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
            #[cfg(test)]
            breaks: Arc::default(),
        }
    }
}

/// Where tests put their faults, and see how often the worker has looked for work.
#[cfg(test)]
#[derive(Default)]
struct Faults {
    step: Mutex<&'static str>,
    turns: AtomicU64,
}

#[cfg(test)]
impl Faults {
    fn at(&self, name: &str) {
        let broken = *open_slot(&self.step);
        assert!(broken != name, "{name}: fault on purpose");
    }
}

/// The block without the talkback mic, whatever state the talkback is in.
fn without_mic(block: &[f32], ch: usize, mic: Option<usize>) -> Vec<f32> {
    let mut kept = block.to_vec();
    if let Some(mic) = mic.filter(|m| *m < ch) {
        for frame in kept.chunks_mut(ch) {
            if let Some(s) = frame.get_mut(mic) {
                *s = 0.0;
            }
        }
    }
    kept
}

/// Where silence stands in for lost sound: a take that begins with sound from before REC has to
/// tell of the holes in it.
#[derive(Default)]
struct Filled(std::collections::VecDeque<(u64, u64)>);

impl Filled {
    /// `frames` of silence end at the absolute frame `end`.
    fn note(&mut self, end: u64, frames: u64) {
        if self.0.len() >= 256 {
            self.0.pop_front();
        }
        self.0.push_back((end, frames));
    }

    /// Frames of silence after the absolute frame `start`.
    fn since(&self, start: u64) -> u64 {
        let after = |(end, frames): &(u64, u64)| end.saturating_sub(start).min(*frames);
        self.0.iter().map(after).sum()
    }
}

impl WorkerSinks {
    /// Silence standing in for lost audio. Headphones never waited for it, so they skip it.
    fn fill(&mut self, live_dsp: &LiveDspTap, samples: u64, ch: usize, sr: u32) {
        if samples > MAX_FILL_SECS * u64::from(sr) * ch as u64 {
            self.health.left_out.fetch_add(samples, Ordering::Relaxed);
            return;
        }
        let block = vec![0.0; ch * 4096];
        let mut left = samples as usize - samples as usize % ch;
        self.filling = true;
        while left > 0 {
            let n = left.min(block.len());
            self.process(live_dsp, &block[..n], ch, sr);
            left -= n;
        }
        self.filling = false;
        self.filled
            .note(live_dsp.abs_frames(), samples / ch.max(1) as u64);
    }

    /// The take comes first. Everything else has its faults to itself ([`SideJob`]).
    fn process(&mut self, live_dsp: &LiveDspTap, block: &[f32], ch: usize, sr: u32) {
        if block.is_empty() {
            return;
        }
        let frames = (block.len() / ch) as u64;
        #[cfg(test)]
        let breaks = Arc::clone(&self.breaks);
        // PRIVATE LINE must never be recorded (Q62): in all that is kept the talkback mic is
        // silence. Only SLATE gets through, if a track is chosen for it. If that decision
        // fails, nothing of the mic gets through.
        let kept = self.jobs.talkback.run(frames, sr, || {
            #[cfg(test)]
            breaks.at("talkback");
            (self.talkback)
                .kept(block, ch, sr, self.behind, &mut self.slate_gate)
                .into_owned()
        });
        let kept = Arc::new(kept.unwrap_or_else(|| {
            self.slate_gate = SlateGate::default();
            without_mic(block, ch, self.talkback.get())
        }));
        self.feed_take(&kept, ch);

        let (start_abs, ltc_works) = live_dsp.push_block(&kept);
        self.jobs.ltc_fails = !ltc_works;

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
        if real {
            self.jobs.phones.run(frames, sr, || {
                let slot = open_slot(&self.bus_slot);
                #[cfg(test)]
                breaks.at("phones");
                if let Some(tx) = slot.as_ref().filter(|tx| !tx.is_full()) {
                    let _ = tx.try_send((block.to_vec(), ch, sr));
                }
            });
        }
        self.jobs.tell(&self.health);
    }

    /// Never waits for a drive, so a bad one cannot hold up timecode or headphones.
    fn feed_take(&mut self, kept: &Arc<Vec<f32>>, ch: usize) {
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

/// The thread between the driver's callback and everything that uses the sound.
struct Worker {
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

impl Worker {
    fn new(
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
            block: Vec::with_capacity(ch * 8192),
            at: 0,
            done: 0,
            due_abs: 0,
        }
    }

    /// Hand on everything that has come in. Returns the frames of it.
    fn pump(&mut self) -> usize {
        let (ch, rate) = (self.ch, self.sample_rate);
        if self.at >= self.block.len() {
            drain_ring(&mut self.cons, ch, &mut self.block);
            self.at = 0;
        }
        let moved = (self.block.len() - self.at) / ch;
        self.sinks.behind = Duration::from_secs_f64(moved as f64 / f64::from(rate));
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
            self.due_abs = self.live_dsp.abs_frames() + hole.samples / ch as u64;
            self.sinks.fill(&self.live_dsp, hole.samples, ch, rate);
        }
        moved
    }

    /// One look at what has come in and what is asked for. `false` = the stream is over.
    fn turn(&mut self, cmd_rx: &Receiver<WorkerCmd>) -> bool {
        #[cfg(test)]
        self.sinks.breaks.turns.fetch_add(1, Ordering::AcqRel);
        let moved = self.pump();
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                WorkerCmd::AttachRecord {
                    feed,
                    preroll_frames,
                    reply,
                } => {
                    let _ = reply.send(self.attach(feed, preroll_frames));
                }
                WorkerCmd::DetachRecord { reply } => {
                    // Flush everything already captured into the take before detaching.
                    self.pump();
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
        let quiet = vec![0.0; self.ch * 4096];
        let mut left = missing as usize;
        if real {
            let samples = missing * self.ch as u64;
            sinks
                .health
                .dropped_samples
                .fetch_add(samples, Ordering::Relaxed);
        }
        while left > 0 {
            let n = left.min(4096);
            let part = Arc::new(quiet[..n * self.ch].to_vec());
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

fn run_capture_worker(mut worker: Worker, cmd_rx: Receiver<WorkerCmd>) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::type_complexity)]
    fn worker_fixture(
        ch: usize,
    ) -> (
        rtrb::Producer<f32>,
        rtrb::Producer<Hole>,
        Sender<WorkerCmd>,
        Arc<LiveDspTap>,
        std::thread::JoinHandle<()>,
    ) {
        worker_with(
            ch,
            WorkerSinks::new(
                Arc::default(),
                Arc::default(),
                Arc::default(),
                Arc::default(),
            ),
        )
    }

    #[allow(clippy::type_complexity)]
    fn worker_with(
        ch: usize,
        sinks: WorkerSinks,
    ) -> (
        rtrb::Producer<f32>,
        rtrb::Producer<Hole>,
        Sender<WorkerCmd>,
        Arc<LiveDspTap>,
        std::thread::JoinHandle<()>,
    ) {
        let (prod, cons) = rtrb::RingBuffer::<f32>::new(ch * 48_000);
        let (hole_tx, holes) = rtrb::RingBuffer::new(16);
        let dsp = Arc::new(LiveDspTap::new(None));
        dsp.configure_stream(ch, 48_000);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let d = Arc::clone(&dsp);
        let h = std::thread::spawn(move || {
            run_capture_worker(Worker::new(cons, holes, (ch, 48_000), d, sinks), cmd_rx)
        });
        (prod, hole_tx, cmd_tx, dsp, h)
    }

    /// A hole from before REC is in the take when its pre-roll reaches back that far.
    #[test]
    fn a_hole_in_the_preroll_is_told() {
        let (mut prod, mut holes, cmd_tx, dsp, h) = worker_fixture(2);
        assert!(holes
            .push(Hole {
                at: 4_000,
                samples: 3_000
            })
            .is_ok());
        prod.push_entire_slice(&[0.5; 8_000]).expect("fits");
        while dsp.abs_frames() < 5_500 {
            std::thread::sleep(Duration::from_millis(1));
        }
        // 2000 frames of sound, 1500 of silence, 2000 of sound.
        for (preroll_frames, lost) in [(0, 0), (2_000, 0), (2_500, 500), (9_000, 1_500)] {
            let (feed, _rx) = TakeFeed::into_memory(2);
            let (reply, info) = mpsc::channel();
            let attach = WorkerCmd::AttachRecord {
                feed,
                preroll_frames,
                reply,
            };
            cmd_tx.send(attach).expect("attach");
            assert_eq!(
                info.recv().expect("reply").lost_frames,
                lost,
                "{preroll_frames}"
            );
        }
        drop((prod, cmd_tx));
        h.join().expect("worker");
    }

    /// Pre-roll + live audio must arrive as one contiguous, frame-aligned stream for
    /// channel counts that do not divide the chunk size (regression: channel rotation).
    #[test]
    fn preroll_handoff_is_contiguous_and_frame_aligned_for_odd_channel_counts() {
        for ch in [1usize, 2, 6, 10, 12] {
            let (mut prod, _holes, cmd_tx, dsp, h) = worker_fixture(ch);
            // Sample value encodes (frame index * 100 + channel) so misalignment is detectable.
            let mut frame_idx = 0u64;
            let mut push_frames = |prod: &mut rtrb::Producer<f32>, n: usize| {
                let mut v = Vec::with_capacity(n * ch);
                for _ in 0..n {
                    for c in 0..ch {
                        v.push((frame_idx * 100 + c as u64) as f32);
                    }
                    frame_idx += 1;
                }
                while prod.push_entire_slice(&v).is_err() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            for _ in 0..30 {
                push_frames(&mut prod, 1000);
            }
            while dsp.abs_frames() < 30_000 {
                std::thread::sleep(Duration::from_millis(1));
            }
            let (feed, rx) = TakeFeed::into_memory(ch);
            let (reply, reply_rx) = mpsc::channel();
            cmd_tx
                .send(WorkerCmd::AttachRecord {
                    feed,
                    preroll_frames: 48_000,
                    reply,
                })
                .expect("attach");
            let info = reply_rx.recv().expect("reply");
            assert_eq!(info.preroll_frames, 30_000);
            assert_eq!(info.start_abs_frame, 0);
            for _ in 0..7 {
                push_frames(&mut prod, 777);
            }
            let (dreply, dreply_rx) = mpsc::channel();
            // Let the worker drain what we pushed, then detach.
            std::thread::sleep(Duration::from_millis(50));
            cmd_tx
                .send(WorkerCmd::DetachRecord { reply: dreply })
                .expect("detach");
            dreply_rx.recv().expect("detached");
            let got = rx.samples(ch);
            assert_eq!(got.len() % ch, 0, "ch={ch}");
            assert_eq!(got.len() / ch, 30_000 + 7 * 777, "ch={ch}");
            for (i, frame) in got.chunks_exact(ch).enumerate() {
                for (c, &s) in frame.iter().enumerate() {
                    assert_eq!(s, (i as u64 * 100 + c as u64) as f32, "ch={ch} frame={i}");
                }
            }
            drop(prod);
            drop(cmd_tx);
            let _ = h.join();
        }
    }

    /// A driver crashes after a second and is back 0.5 s later. Then this computer is held up
    /// and three blocks are gone. The holes are known at once and stand in the right place.
    #[test]
    fn sound_from_a_driver_that_was_started_again_goes_on_in_the_right_place() {
        let (producer, mut sound) = rtrb::RingBuffer::<f32>::new(2 * 480_000);
        let (holes, mut hole_rx) = rtrb::RingBuffer::<Hole>::new(16);
        let health = Arc::new(CaptureHealth::default());
        let mut rt = RtCapture {
            producer,
            holes,
            pushed: 0,
            missing: 0,
            scratch: Vec::new(),
            tap: Arc::new(LiveMeterTap::new(2)),
            health: Arc::clone(&health),
            in_use: Arc::default(),
            channels: 2,
            sample_rate: 48_000,
            gap: DeviceGap::for_asio(),
            // All blocks below lie in the past, each at its exact time.
            started: Instant::now()
                .checked_sub(Duration::from_secs(60))
                .expect("on for a minute"),
            wasapi: false,
            first_packet: None,
        };
        let samples = [0.25_f32; 960];
        let block = |rt: &mut RtCapture, at_ms: u64, skipped: u64| {
            let end = Duration::from_millis(at_ms + 10);
            rt.driver_block(&super::super::asio_pump::Block {
                samples: &samples,
                age: rt.started.elapsed() - end,
                skipped,
                runs_at: 0,
            });
        };
        (0..100).for_each(|i| block(&mut rt, i * 10, 0));
        rt.resumed();
        (0..100).for_each(|i| block(&mut rt, 1_500 + i * 10, 0));
        block(&mut rt, 2_530, 3 * 480);
        (0..300).for_each(|i| block(&mut rt, 2_540 + i * 10, 0));
        let mut found = Vec::new();
        while let Ok(h) = hole_rx.pop() {
            found.push((h.at / 2, h.samples / 2));
        }
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!((found[0].0, found[1]), (48_000, (96_000, 1_440)));
        assert!(found[0].1.abs_diff(24_000) < 48, "{found:?}");
        assert_eq!(sound.slots(), 501 * 960);
        assert!(sound.pop().is_ok_and(|s| s == 0.25));
        let lost = health.dropped_samples.load(Ordering::Relaxed);
        assert_eq!(lost, 2 * (found[0].1 + 1_440));
    }

    /// Q62: whatever the mixer says into the talkback mic reaches the output mixer, and is digital
    /// silence in the take, its pre-roll, Always-Record and the rehearsal buffer.
    #[test]
    fn the_talkback_mic_reaches_the_output_mixer_and_no_recording() {
        let (ar_tx, ar_rx) = TapeSink::into_memory(1 << 20);
        let (bus_tx, bus_rx) = crossbeam_channel::bounded(64);
        let talkback = Arc::new(TalkbackInput::default());
        talkback.set(Some(2));
        // Also when a track is chosen for SLATE.
        talkback.keep_slate(true);
        talkback.open(false, true);
        let (mut prod, _holes, cmd_tx, dsp, h) = worker_with(
            4,
            WorkerSinks::new(
                Arc::new(Mutex::new(Some(ar_tx))),
                Arc::new(Mutex::new(Some(bus_tx))),
                Arc::default(),
                talkback,
            ),
        );
        let frame = [0.1_f32, 0.2, 0.9, 0.4];
        let mut push = |frames: usize| {
            let block: Vec<f32> = frame.iter().copied().cycle().take(frames * 4).collect();
            prod.push_entire_slice(&block).expect("fits");
        };
        push(4_800);
        while dsp.abs_frames() < 4_800 {
            std::thread::sleep(Duration::from_millis(1));
        }
        let (feed, take) = TakeFeed::into_memory(4);
        let (reply, reply_rx) = mpsc::channel();
        cmd_tx
            .send(WorkerCmd::AttachRecord {
                feed,
                preroll_frames: 48_000,
                reply,
            })
            .expect("attach");
        reply_rx.recv().expect("attached");
        push(4_800);
        let (reply, reply_rx) = mpsc::channel();
        cmd_tx
            .send(WorkerCmd::DetachRecord { reply })
            .expect("detach");
        reply_rx.recv().expect("detached");

        let always: Vec<f32> = ar_rx.try_iter().flat_map(|c| c.samples.to_vec()).collect();
        let (rehearsal, _, _) = dsp.snapshot_last_secs(60);
        for (what, kept) in [
            ("take with pre-roll", take.samples(4)),
            ("Always-Record", always),
            ("rehearsal buffer", rehearsal),
        ] {
            assert_eq!(kept.len(), 9_600 * 4, "{what}");
            let clean = kept
                .as_chunks::<4>()
                .0
                .iter()
                .all(|f| *f == [0.1, 0.2, 0.0, 0.4]);
            assert!(clean, "{what}: the mic is silent, the rest untouched");
        }
        let heard: Vec<f32> = bus_rx.try_iter().flat_map(|(b, _, _)| b).collect();
        assert!(!heard.is_empty() && heard.as_chunks::<4>().0.iter().all(|f| *f == frame));
        drop((prod, cmd_tx));
        let _ = h.join();
    }

    /// Lost audio is replaced by silence exactly where it went missing, frame-aligned, so the
    /// file stays as long as real time.
    #[test]
    fn lost_audio_becomes_silence_in_the_file() {
        let (mut prod, mut holes, cmd_tx, _dsp, h) = worker_fixture(2);
        let (feed, rx) = TakeFeed::into_memory(2);
        let (reply, reply_rx) = mpsc::channel();
        cmd_tx
            .send(WorkerCmd::AttachRecord {
                feed,
                preroll_frames: 0,
                reply,
            })
            .expect("attach");
        reply_rx.recv().expect("attached");
        for part in 1..=3u32 {
            if part > 1 {
                let at = u64::from(part - 1) * 2_000;
                assert!(holes.push(Hole { at, samples: 9_000 }).is_ok());
            }
            prod.push_entire_slice(&[part as f32; 2_000]).expect("fits");
        }
        let (dreply, dreply_rx) = mpsc::channel();
        cmd_tx
            .send(WorkerCmd::DetachRecord { reply: dreply })
            .expect("detach");
        dreply_rx.recv().expect("detached");
        let got = rx.samples(2);
        let mut want = Vec::new();
        for (value, n) in [
            (1.0, 2_000),
            (0.0, 9_000),
            (2.0, 2_000),
            (0.0, 9_000),
            (3.0, 2_000),
        ] {
            want.resize(want.len() + n, value);
        }
        assert!(got == want, "{} samples", got.len());
        drop((prod, cmd_tx));
        let _ = h.join();
    }
}

#[cfg(test)]
#[path = "capture_fault_tests.rs"]
mod fault_tests;

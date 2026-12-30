//! Faults on purpose in everything that hangs on the capture worker beside the take.

use super::*;
use crate::takes::drive_writer::Memory;

const CH: usize = 4;
const MIC: usize = 2;

struct Rig {
    sound: rtrb::Producer<f32>,
    holes: rtrb::Producer<Hole>,
    cmd: Sender<WorkerCmd>,
    dsp: Arc<LiveDspTap>,
    health: Arc<CaptureHealth>,
    talkback: Arc<TalkbackInput>,
    breaks: Arc<Faults>,
    tape: Receiver<ArChunk>,
    ar_sink: RecordSinkSlot,
    phones: crossbeam_channel::Receiver<LiveSound>,
    worker: std::thread::JoinHandle<()>,
    pushed: u64,
}

/// Frame `n` of the sound: every sample says where it belongs. The mic is always at 0.9.
fn frame(n: u64) -> [f32; CH] {
    let n = n as f32;
    [n, n + 0.25, 0.9, n + 0.5]
}

impl Rig {
    fn new() -> Self {
        let (sound, cons) = rtrb::RingBuffer::<f32>::new(CH * 96_000);
        let (holes, hole_rx) = rtrb::RingBuffer::new(16);
        let (cmd, cmd_rx) = mpsc::channel();
        let (tape_tx, tape) = TapeSink::into_memory(1 << 30);
        let (phones_tx, phones) = crossbeam_channel::unbounded();
        let dsp = Arc::new(LiveDspTap::new(Some(0)));
        dsp.configure_stream(CH, 48_000);
        let talkback = Arc::new(TalkbackInput::default());
        talkback.set(Some(MIC));
        let health = Arc::<CaptureHealth>::default();
        let ar_sink = Arc::new(Mutex::new(Some(tape_tx)));
        let sinks = WorkerSinks::new(
            (CH, 48_000),
            Arc::clone(&ar_sink),
            Arc::new(Mutex::new(Some(phones_tx))),
            Arc::clone(&health),
            Arc::clone(&talkback),
        );
        let breaks = Arc::clone(&sinks.breaks);
        let w = Worker::new(cons, hole_rx, (CH, 48_000), Arc::clone(&dsp), sinks);
        let worker = std::thread::spawn(move || run_capture_worker(w, cmd_rx));
        Self {
            sound,
            holes,
            cmd,
            dsp,
            health,
            talkback,
            breaks,
            tape,
            ar_sink,
            phones,
            worker,
            pushed: 0,
        }
    }

    /// `blocks` of 10 ms, as fast as the worker takes them.
    fn pour(&mut self, blocks: usize) {
        for _ in 0..blocks {
            let block: Vec<f32> = (self.pushed..self.pushed + 480).flat_map(frame).collect();
            while self.sound.push_entire_slice(&block).is_err() {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.pushed += 480;
        }
        self.settle();
    }

    /// The same, each worked on by itself.
    fn push(&mut self, blocks: usize) {
        (0..blocks).for_each(|_| self.pour(1));
    }

    /// Everything that was pushed is dealt with.
    fn settle(&self) {
        let alive = || assert!(!self.worker.is_finished(), "the worker is gone");
        while self.sound.slots() < CH * 96_000 {
            alive();
            std::thread::yield_now();
        }
        // The look it is at now, and a whole one.
        let turns = || self.breaks.turns.load(Ordering::Acquire);
        let now = turns();
        while turns() < now + 2 {
            alive();
            std::thread::yield_now();
        }
    }

    fn roll(&self, preroll_frames: u64) -> Memory {
        let (feed, take) = TakeFeed::into_memory(CH);
        let (reply, info) = mpsc::channel();
        let attach = WorkerCmd::AttachRecord {
            feed: feed.endless(),
            preroll_frames,
            reply,
        };
        self.cmd.send(attach).expect("attach");
        info.recv().expect("attached");
        take
    }

    fn cut(&self) {
        let (reply, done) = mpsc::channel();
        self.cmd
            .send(WorkerCmd::DetachRecord { reply })
            .expect("detach");
        done.recv().expect("detached");
    }

    fn fault(&self, name: &'static str) {
        *open_slot(&self.breaks.step) = name;
    }

    fn told(&self) -> String {
        self.health.side_fault().unwrap_or_default()
    }

    fn lost(&self) -> u64 {
        self.health.dropped_samples.load(Ordering::Relaxed)
    }
}

/// Every frame at its place, the mic silent.
fn check(what: &str, got: &[f32], from: u64) {
    for (i, f) in got.as_chunks::<CH>().0.iter().enumerate() {
        let mut want = frame(from + i as u64);
        want[MIC] = 0.0;
        assert_eq!(*f, want, "{what}: frame {i}");
    }
}

fn taped(rig: &Rig) -> Vec<f32> {
    rig.tape
        .try_iter()
        .flat_map(|c| c.samples.to_vec())
        .collect()
}

/// Headphones, LTC, tape and talkback fail one after the other for 3 s each, in a rolling take.
/// The take and its pre-roll have every sample, and the operator is told each time.
#[test]
fn no_fault_beside_the_take_costs_it_a_sample() {
    let mut rig = Rig::new();
    rig.push(50);
    let take = rig.roll(4_800);
    let from = 50 * 480 - 4_800;
    for (step, said) in [
        ("phones", "headphones"),
        ("ltc", "LTC input"),
        ("tape", "Always-Record"),
        ("talkback", "SLATE"),
    ] {
        assert_eq!(rig.told(), "", "{step}");
        if step == "ltc" {
            rig.dsp.break_ltc(true);
        } else {
            rig.fault(step);
        }
        for _ in 0..30 {
            rig.pour(10);
        }
        assert!(rig.told().contains(said), "{step}: {}", rig.told());
        rig.dsp.break_ltc(false);
        rig.fault("");
        // 4 s of rest at most, then 10 s that go well.
        for _ in 0..20 {
            rig.pour(100);
        }
    }
    assert_eq!(rig.told(), "", "all is well again");
    rig.cut();
    let got = take.samples(CH);
    assert_eq!(got.len() as u64 / CH as u64, rig.pushed - from);
    check("take", &got, from);
    assert_eq!(rig.dsp.abs_frames(), rig.pushed);
    let (kept, end) = rig.dsp.snapshot_last(rig.pushed);
    check("pre-roll", &kept, end - kept.len() as u64 / CH as u64);
    assert_eq!(rig.lost(), 0);
    let (last, ..) = rig.phones.try_iter().last().expect("they play again");
    assert_eq!(last[last.len() - CH..], frame(rig.pushed - 1));
    assert!(!rig.worker.is_finished());
}

/// Q62: the mic never gets into anything that is kept, also while the talkback itself fails,
/// with the PRIVATE LINE key or the SLATE key down.
#[test]
fn a_fault_in_the_talkback_silences_the_mic() {
    for (slate, private) in [(false, true), (true, false)] {
        let mut rig = Rig::new();
        rig.talkback.keep_slate(true);
        rig.fault("talkback");
        rig.talkback.open(slate, private);
        let take = rig.roll(0);
        rig.push(150);
        rig.cut();
        let got = take.samples(CH);
        assert_eq!(got.len(), 150 * 480 * CH);
        check("take", &got, 0);
        check("tape", &taped(&rig), 0);
        check("pre-roll", &rig.dsp.snapshot_last(150 * 480).0, 0);
        // The mixer is still heard.
        let mut heard = rig.phones.try_iter().flat_map(|(b, _, _)| b.to_vec());
        assert!(heard.nth(MIC) == Some(0.9));
    }
}

/// While the tape gets nothing, its own fault says so too. Blocks after it carry their place.
#[test]
fn a_fault_in_the_tape_is_a_hole_and_no_shift() {
    let mut rig = Rig::new();
    rig.push(10);
    rig.fault("tape");
    rig.push(1);
    rig.fault("");
    rig.push(150);
    assert!(rig.ar_sink.is_poisoned(), "it had the lock");
    let mut next = 0;
    let mut holes = Vec::new();
    for c in rig.tape.try_iter() {
        if c.abs_frame != next {
            holes.push((next, c.abs_frame - next));
        }
        check("tape", &c.samples, c.abs_frame);
        next = c.abs_frame + (c.samples.len() / CH) as u64;
    }
    // One block and a second of rest.
    assert_eq!(holes, [(4_800, 101 * 480)]);
    assert_eq!(next, rig.pushed);
}

/// A fault in the worker itself, which nothing is there for: it goes on, the part it was at is
/// silence of the same length, and it is counted and told.
#[test]
fn the_worker_outlives_a_fault_of_its_own() {
    let mut rig = Rig::new();
    let take = rig.roll(0);
    rig.push(20);
    // Also with a hole from the driver in the middle of the block that fails.
    let at = (rig.pushed + 240) * CH as u64;
    assert!(rig.holes.push(Hole { at, samples: 400 }).is_ok());
    rig.fault("worker");
    rig.push(1);
    rig.fault("");
    rig.push(20);
    assert!(rig.told().contains("fault in the recorder itself"));
    assert_eq!(rig.lost(), 480 * CH as u64, "the hole is not counted twice");
    rig.cut();
    let got = take.samples(CH);
    let (before, rest) = got.split_at(20 * 480 * CH);
    let (gone, after) = rest.split_at((480 + 100) * CH);
    check("before", before, 0);
    assert!(gone.iter().all(|s| *s == 0.0));
    assert_eq!(after.len(), 20 * 480 * CH);
    check("after", after, 21 * 480);
    assert_eq!(rig.dsp.abs_frames(), rig.pushed + 100);
    // The next take is told of the hole if it reaches back that far, and starts with a clean slate.
    let _next = rig.roll(0);
    rig.push(1);
    assert_eq!(rig.told(), "");
}

/// And if it ends in spite of everything, the operator hears of it.
#[test]
fn a_worker_that_is_gone_is_told() {
    let gone = std::thread::spawn(|| ());
    while !gone.is_finished() {
        std::thread::yield_now();
    }
    let health = Arc::<CaptureHealth>::default();
    assert!(!super::super::keep_alive::told_if_gone(
        &std::thread::spawn(|| std::thread::sleep(Duration::from_secs(1))),
        &health
    ));
    assert_eq!(health.trouble(), None);
    assert!(super::super::keep_alive::told_if_gone(&gone, &health));
    assert!(health.trouble().is_some_and(|t| t.contains("has stopped")));

    // The same for the thread that watches over the input.
    let health = Arc::<CaptureHealth>::default();
    let h = Arc::clone(&health);
    let dead = std::thread::spawn(move || {
        let _told = ToldIfItDies(h);
        panic!("on purpose");
    });
    assert!(dead.join().is_err());
    assert!(health.trouble().is_some());
}

#[test]
fn an_input_without_a_thread_is_an_error_and_not_the_end() {
    let mut audio = LiveAudioSession::new(2);
    let req = audio.prepare_open("Line", "none", 48_000).expect("request");
    fast_thread::NO_ROOM.set(true);
    let r = open_capture(req);
    fast_thread::NO_ROOM.set(false);
    assert!(r.is_err_and(|e| e.contains("another thread")));
}

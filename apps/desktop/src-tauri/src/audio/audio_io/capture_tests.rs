use super::*;
use crate::audio::audio_io::device_gap::DeviceGap;
use std::time::Instant;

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
            (ch, 48_000),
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

/// Something keeps the sound worker waiting. What came in meanwhile is worked off in parts, all
/// of it, and a REC pressed in that moment has it in its pre-roll.
#[test]
fn after_a_long_wait_everything_is_there_and_rec_begins_behind_it() {
    let (mut prod, _holes, cmd_tx, dsp, h) = worker_fixture(2);
    let sound: Vec<f32> = (0..90_000).map(|i| i as f32).collect();
    let (feed, rx) = TakeFeed::into_memory(2);
    let (reply, info) = mpsc::channel();
    dsp.while_held(|| {
        prod.push_entire_slice(&sound).expect("fits");
        let attach = WorkerCmd::AttachRecord {
            feed,
            preroll_frames: 45_000,
            reply,
        };
        cmd_tx.send(attach).expect("attach");
        std::thread::sleep(Duration::from_millis(100));
    });
    let info = info.recv().expect("reply");
    assert_eq!((info.preroll_frames, info.now_abs_frame), (45_000, 45_000));
    drop((prod, cmd_tx));
    h.join().expect("worker");
    assert!(rx.samples(2) == sound, "every sample, in order");
}

#[test]
fn the_ring_is_long_but_never_huge() {
    let secs = |ch: usize, rate: usize| capture_ring(ch * rate).0.slots() / (ch * rate);
    assert_eq!((secs(2, 48_000), secs(8, 48_000)), (20, 20));
    assert_eq!((secs(32, 48_000), secs(64, 96_000)), (15, 4));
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

/// Linux: the input was started again by itself after the computer stood still. The silence goes
/// exactly where the sound is missing.
#[test]
fn the_silence_is_where_an_input_started_again() {
    let (producer, _sound) = rtrb::RingBuffer::<f32>::new(48_000 * 2 * 4);
    let (holes, mut hole_rx) = rtrb::RingBuffer::<Hole>::new(16);
    let health = Arc::new(CaptureHealth::default());
    let mut rt = RtCapture::new(
        (producer, holes),
        (2, 48_000),
        &Arc::new(LiveMeterTap::new(2)),
        &health,
        false,
    );
    let samples = [0.25_f32; 960];
    let packet = |rt: &mut RtCapture, ms: u64| {
        rt.place(ms as f64 / 1_000.0, 480);
        rt.process(&samples, conv_f32);
    };
    (0..100).for_each(|i| packet(&mut rt, i * 10));
    rt.resumed();
    (0..100).for_each(|i| packet(&mut rt, 1_700 + i * 10));
    let hole = hole_rx.pop().expect("found");
    assert_eq!(hole.at, 100 * 960, "in front of the first new packet");
    assert!(
        (hole.samples / 2).abs_diff(700 * 48) < 48,
        "{}",
        hole.samples
    );
    assert!(hole_rx.pop().is_err(), "only once");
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
            (4, 48_000),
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
    let heard: Vec<f32> = bus_rx.try_iter().flat_map(|(b, _, _)| b.to_vec()).collect();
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

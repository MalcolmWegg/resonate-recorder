//! The safety tape records what the cart records, and never says it runs when it does not.

use super::*;
use crate::cart::engine_bridge::DesktopEngine;
use crate::takes::always_record_bridge::segments::open_next_segment;
use crate::takes::always_record_bridge::tape::Recovery;
use rr_bwf::BwfWriter;
use std::fs;
use std::path::PathBuf;

fn config(dir: &Path, track_mode: AlwaysRecordTrackMode) -> AlwaysRecordConfigDto {
    AlwaysRecordConfigDto {
        enabled: true,
        target_dir: dir.to_string_lossy().into_owned(),
        max_gb: 10.0,
        track_mode,
        custom_track_indices: vec![0, 1],
    }
}

/// 10 ms for two channels.
fn block(abs_frame: u64) -> ArChunk {
    ArChunk {
        abs_frame,
        samples: Arc::new(vec![0.1; 960]),
    }
}

/// A tape of a stereo input at 48 kHz.
fn tape(dir: &Path) -> (AlwaysRecordEngine, TapeSink) {
    let mut ar = AlwaysRecordEngine::new();
    ar.min_free_gb = 0.0;
    let cfg = config(dir, AlwaysRecordTrackMode::MixOnly);
    let state = DesktopEngine::new().state;
    let sink = ar.configure_and_start(cfg, &state, 2, 48_000, (0, 0));
    (ar, sink.expect("start").expect("sink"))
}

fn wait(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1_000 {
        if done() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("not {what} after 10 s");
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-ar3-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_tape_that_cannot_write_does_not_say_it_is_running() {
    let dir = temp("fault");
    let e = DesktopEngine::new();
    let mut ar = AlwaysRecordEngine::new();
    ar.min_free_gb = 0.0;
    let tx = ar
        .configure_and_start(
            config(&dir, AlwaysRecordTrackMode::MixOnly),
            &e.state,
            2,
            48_000,
            (0, 0),
        )
        .expect("start")
        .expect("sink");
    assert!(ar.status().active);
    // The drive goes: a plain file is where the folder was.
    let tape = dir.join("_AlwaysRecord");
    while !tape.is_dir() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    fs::remove_dir_all(&tape).expect("rm");
    fs::write(&tape, b"x").expect("file");
    for n in 0..100 {
        let _ = tx.send(ArChunk {
            abs_frame: n * 480,
            samples: Arc::new(vec![0.1; 960]),
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
        if !ar.status().active {
            break;
        }
    }
    let s = ar.status();
    assert!(!s.active, "nothing is recorded: {}", s.status_message);
    assert!(!s.status_message.contains("ARMED"), "{}", s.status_message);
    ar.stop();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_new_arm_or_patch_reaches_the_tape() {
    let dir = temp("follow");
    let mut e = DesktopEngine::new();
    for t in &mut e.state.tracks {
        t.armed = t.index < 2;
    }
    let mut ar = AlwaysRecordEngine::new();
    ar.min_free_gb = 0.0;
    let cfg = config(&dir, AlwaysRecordTrackMode::ArmedTracks);
    ar.configure_and_start(cfg.clone(), &e.state, 8, 48_000, (0, 0))
        .expect("start");
    assert!(!ar.is_behind(&e.state));
    e.state.tracks[4].armed = true;
    assert!(ar.is_behind(&e.state), "a mic was armed");
    ar.configure_and_start(cfg, &e.state, 8, 48_000, (0, 0))
        .expect("again");
    assert!(!ar.is_behind(&e.state));
    e.state.tracks[0].input_source = Some(7);
    assert!(ar.is_behind(&e.state), "a mic was patched");
    ar.stop();
    assert!(!ar.is_behind(&e.state), "off stays off");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn what_is_still_queued_when_the_tape_stops_is_kept() {
    let dir = temp("queue");
    let e = DesktopEngine::new();
    let mut ar = AlwaysRecordEngine::new();
    ar.min_free_gb = 0.0;
    let tx = ar
        .configure_and_start(
            config(&dir, AlwaysRecordTrackMode::MixOnly),
            &e.state,
            2,
            48_000,
            (0, 0),
        )
        .expect("start")
        .expect("sink");
    for n in 0..100 {
        assert!(tx.send(block(n * 480)), "queued");
    }
    ar.stop();
    drop(tx);
    let tape = dir.join("_AlwaysRecord");
    let held = || -> u64 {
        list_ar_segments_sorted(&tape)
            .iter()
            .filter_map(|(p, _)| rr_bwf::read_metadata(p).ok())
            .map(|m| m.frame_count)
            .sum()
    };
    for _ in 0..200 {
        if held() == 48_000 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(held(), 48_000);
    let _ = fs::remove_dir_all(&dir);
}

/// The limit is in seconds of sound, whatever the size of the driver's blocks, and in memory.
#[test]
fn a_slow_drive_gets_20_seconds_and_what_is_lost_then_is_told() {
    let (sink, rx) = TapeSink::into_memory(MAX_WAIT_SECS * 48_000 * 2);
    let mut ar = AlwaysRecordEngine::new();
    ar.config.enabled = true;
    ar.queue = Arc::clone(&sink.queue);
    // An ASIO buffer of 2.7 ms. The drive takes nothing.
    let small = Arc::new(vec![0.1; 2 * 128]);
    let offer = |n: u64| {
        let fits = sink.send(ArChunk {
            abs_frame: n * 128,
            samples: Arc::clone(&small),
        });
        if !fits {
            sink.lost(128);
        }
        fits
    };
    let kept = (0..15_000).filter(|n| offer(*n)).count();
    assert_eq!(kept, 7_500, "20 s");
    let e = ar.hole().expect("told");
    assert_eq!(ar.fault(), None, "it goes on");
    assert!(e.contains("20.0 s of sound are missing"), "{e}");

    // The drive is back. Told until ten seconds went well.
    let mut recovery = Recovery {
        kept_up: 96_000,
        lost: 0,
        good: 0,
    };
    // Catching up does not count.
    (0..30).for_each(|_| recovery.wrote(48_000, 48_000, &sink.queue));
    assert!(ar.hole().is_some());
    for c in rx.try_iter() {
        sink.queue
            .waiting
            .fetch_sub(c.samples.len() as u64, Ordering::AcqRel);
    }
    assert!(offer(15_000));
    let seconds = |r: &mut Recovery| {
        (1..)
            .find(|_| {
                r.wrote(48_000, 48_000, &sink.queue);
                ar.hole().is_none()
            })
            .expect("clears")
    };
    assert_eq!(seconds(&mut recovery), 10);
    sink.lost(480);
    recovery.wrote(48_000, 48_000, &sink.queue);
    recovery.wrote(48_000, 48_000, &sink.queue);
    assert!(ar.hole().is_some(), "again");
    sink.lost(480);
    assert_eq!(seconds(&mut recovery), 11, "counted from the last hole");
}

/// A real tape: the queue is let down once, the hole is told, and forgotten after 10 s of tape.
#[test]
fn a_hole_in_the_tape_is_told_until_it_goes_well_again() {
    let dir = temp("hole");
    let (mut ar, sink) = tape(&dir);
    assert!(ar.status().active);
    sink.lost(48_000);
    let s = ar.status();
    assert!(s.active && s.status_message.contains("1.0 s"), "{s:?}");
    let alert = ar.alert().expect("told");
    assert!(!alert.contains("NOT RECORDING"), "{alert}");
    let mut told = 0;
    for n in 100..1_500 {
        assert!(sink.send(block(n * 480)));
        if n % 50 == 0 {
            let waiting = || sink.queue.waiting.load(Ordering::Acquire);
            wait("written", || waiting() == 0);
        }
        told += u64::from(ar.hole().is_some());
    }
    assert!(
        (950..1_110).contains(&told),
        "for about 10 s: {told} blocks"
    );
    wait("well again", || ar.alert().is_none());
    ar.stop();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_tape_that_dies_or_cannot_start_says_so() {
    let dir = temp("dies");
    let (mut ar, sink) = tape(&dir);
    assert!(sink.send(ArChunk {
        abs_frame: 0,
        samples: Arc::new(vec![f32::MAX]),
    }));
    wait("told", || ar.fault().is_some());
    assert!(!ar.status().active);
    assert!(ar.alert().is_some_and(|a| a.contains("NOT RECORDING")));
    wait("refused", || !sink.send(block(0)));

    crate::system::fast_thread::NO_ROOM.set(true);
    let cfg = config(&dir, AlwaysRecordTrackMode::MixOnly);
    let r = ar.configure_and_start(cfg, &DesktopEngine::new().state, 2, 48_000, (0, 0));
    crate::system::fast_thread::NO_ROOM.set(false);
    assert!(r.is_err());
    let e = ar.fault().expect("told");
    assert!(e.contains("another thread"), "{e}");
    assert!(!ar.status().active);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_segment_never_replaces_another_one() {
    let dir = temp("names");
    fs::create_dir_all(&dir).expect("mkdir");
    let track = TrackInfo {
        channel_index: 1,
        interleave_index: 1,
        name: "A".into(),
        function: TrackFunction::Iso,
    };
    // All in one or two seconds, so most of these names are taken.
    let mut all: Vec<BwfWriter> = Vec::new();
    for n in 0..12 {
        let mut w = open_next_segment(&dir, std::slice::from_ref(&track), 48_000, "25", 0)
            .expect("a free name");
        w.write_interleaved_f32(&vec![0.1; 480 * (n + 1)])
            .expect("write");
        all.push(w);
    }
    for w in all {
        w.finalize().expect("close");
    }
    let mut frames: Vec<u64> = list_ar_segments_sorted(&dir)
        .iter()
        .map(|(p, _)| rr_bwf::read_metadata(p).expect("whole").frame_count)
        .collect();
    frames.sort_unstable();
    assert_eq!(frames, (1..=12).map(|n| n * 480).collect::<Vec<u64>>());
    let _ = fs::remove_dir_all(&dir);
}

/// Every hole is a new file. A drive that manages a quarter of what comes makes a few long ones,
/// not one for each block.
#[test]
fn a_drive_that_is_too_slow_makes_few_holes() {
    let (sink, rx) = TapeSink::into_memory(MAX_WAIT_SECS * 48_000 * 2);
    let (mut holes, mut kept, mut whole) = (0, 0, true);
    // Ten minutes in blocks of 10 ms.
    for n in 0..60_000 {
        let fits = sink.send(block(n * 480));
        holes += u64::from(whole && !fits);
        kept += u64::from(fits);
        whole = fits;
        if n % 4 == 0 {
            if let Ok(c) = rx.try_recv() {
                let n = c.samples.len() as u64;
                sink.queue.waiting.fetch_sub(n, Ordering::AcqRel);
            }
        }
    }
    assert!((5..=20).contains(&holes), "{holes} holes");
    // As much as the drive could write, and what waits.
    assert!((15_000..=17_000).contains(&kept), "{kept} blocks");
}

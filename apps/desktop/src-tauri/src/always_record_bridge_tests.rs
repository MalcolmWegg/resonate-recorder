//! The safety tape records what the cart records, and never says it runs when it does not.

use super::*;
use crate::engine_bridge::DesktopEngine;

fn config(dir: &Path, track_mode: AlwaysRecordTrackMode) -> AlwaysRecordConfigDto {
    AlwaysRecordConfigDto {
        enabled: true,
        target_dir: dir.to_string_lossy().into_owned(),
        max_gb: 10.0,
        track_mode,
        custom_track_indices: vec![0, 1],
    }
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
        let _ = tx.try_send(ArChunk {
            abs_frame: n * 480,
            samples: vec![0.1; 960],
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
        tx.try_send(ArChunk {
            abs_frame: n * 480,
            samples: vec![0.1; 960],
        })
        .expect("queued");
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

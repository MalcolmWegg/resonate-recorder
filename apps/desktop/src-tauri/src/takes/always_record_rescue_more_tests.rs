use super::*;
use crate::cart::engine_bridge::DesktopEngine;
use rr_bwf::BwfWriter;
use rr_bwf::IxmlMetadata;
use rr_bwf::SampleFormat;
use rr_bwf::WavFormat;
use rr_bwf::WriterConfig;
use rr_bwf::{read_metadata, BextChunk};
use std::fs;
use std::path::PathBuf;

fn write_segment(dir: &Path, name: &str, tref: u64, frames: usize, value: f32) {
    let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
    let bext = BextChunk {
        time_reference: tref,
        ..BextChunk::default()
    };
    let mut w = BwfWriter::create(
        dir.join(name),
        WriterConfig::new(fmt, bext, IxmlMetadata::default()),
    )
    .expect("create");
    w.write_interleaved_f32(&vec![value; frames * 2])
        .expect("write");
    w.finalize().expect("finalize");
}

fn temp(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rr-ar-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ar = dir.join("_AlwaysRecord");
    fs::create_dir_all(&ar).expect("mkdir");
    (dir, ar)
}

#[test]
fn rescues_exact_timecode_range_across_two_ar_segments() {
    let (dir, ar) = temp("tc");
    let sr = 48_000_u32;
    let t0 = parse_tc_to_samples("01:00:00:00", sr, "24").expect("tc");
    write_segment(&ar, "AR_1000.WAV", t0, 48_000, 0.15);
    write_segment(&ar, "AR_2000.WAV", t0 + 48_000, 48_000, 0.15);

    let mut engine = DesktopEngine::new();
    engine.state.fps = "24".into();
    let take = rescue_timecode_range_to_roll(
        dir.to_str().expect("str"),
        "01:00:00:12",
        "01:00:01:12",
        &engine.state,
        &dir,
    )
    .expect("rescue tc");

    assert_eq!(take.tc_start, "01:00:00:12");
    assert!(!take.verified);
    let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
    assert_eq!(meta.frame_count, 48_000);
    assert_eq!(
        meta.bext.expect("bext").time_reference,
        parse_tc_to_samples("01:00:00:12", sr, "24").expect("tref")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gap_between_segments_is_filled_with_silence_to_keep_sync() {
    let (dir, ar) = temp("gap");
    // 0.5 s, then a 0.25 s hole, then 0.5 s.
    write_segment(&ar, "AR_1000.WAV", 1_000_000, 24_000, 0.2);
    write_segment(&ar, "AR_2000.WAV", 1_036_000, 24_000, 0.2);
    let engine = DesktopEngine::new();
    let ram = RamTail {
        samples: &[],
        channels: 2,
        sample_rate: 48_000,
        end_time_reference: 0,
    };
    let take = rescue_last_secs_to_roll(dir.to_str().expect("s"), 60, ram, &engine.state, &dir)
        .expect("rescue");
    let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
    assert_eq!(
        meta.frame_count, 60_000,
        "audio + silence spans the real time"
    );
    assert_eq!(meta.bext.expect("bext").time_reference, 1_000_000);
    assert!(take.notes.contains("250 ms of missing audio"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn last_secs_rescue_spans_segment_boundary() {
    let (dir, ar) = temp("span");
    write_segment(&ar, "AR_1000.WAV", 500_000, 48_000, 0.1);
    write_segment(&ar, "AR_2000.WAV", 548_000, 9_600, 0.1);
    let engine = DesktopEngine::new();
    let ram = RamTail {
        samples: &[],
        channels: 2,
        sample_rate: 48_000,
        end_time_reference: 0,
    };
    let take = rescue_last_secs_to_roll(dir.to_str().expect("s"), 1, ram, &engine.state, &dir)
        .expect("rescue");
    let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
    assert_eq!(meta.frame_count, 48_000);
    assert_eq!(meta.bext.expect("bext").time_reference, 509_600);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn falls_back_to_ram_ring_with_correct_time_reference() {
    let (dir, _ar) = temp("ram");
    let engine = DesktopEngine::new();
    let buf = vec![0.3_f32; 4_800 * 2];
    let ram = RamTail {
        samples: &buf,
        channels: 2,
        sample_rate: 48_000,
        end_time_reference: 100_000,
    };
    let take = rescue_last_secs_to_roll("", 10, ram, &engine.state, &dir).expect("rescue");
    let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
    assert_eq!(meta.frame_count, 4_800);
    assert_eq!(meta.bext.expect("bext").time_reference, 95_200);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stale_always_record_is_ignored_when_live_input_is_newer() {
    let (dir, ar) = temp("stale");
    // AR stopped an hour before "now"; the live ring holds the real recent audio.
    write_segment(&ar, "AR_1000.WAV", 10_000_000, 48_000, 0.1);
    let engine = DesktopEngine::new();
    let buf = vec![0.3_f32; 9_600 * 2];
    let now = 10_048_000 + 3_600 * 48_000;
    let ram = RamTail {
        samples: &buf,
        channels: 2,
        sample_rate: 48_000,
        end_time_reference: now,
    };
    let take = rescue_last_secs_to_roll(dir.to_str().expect("s"), 30, ram, &engine.state, &dir)
        .expect("rescue");
    let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
    assert_eq!(meta.bext.expect("bext").time_reference, now - 9_600);
    assert!(take.notes.contains("live input buffer"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn nothing_to_rescue_is_an_error_and_writes_no_file() {
    let (dir, _ar) = temp("none");
    let engine = DesktopEngine::new();
    let ram = RamTail {
        samples: &[],
        channels: 2,
        sample_rate: 48_000,
        end_time_reference: 0,
    };
    let err = rescue_last_secs_to_roll(dir.to_str().expect("s"), 30, ram, &engine.state, &dir)
        .expect_err("must fail");
    assert!(err.contains("Nothing to rescue"));
    assert!(!dir.join(&engine.state.roll).exists());
    let _ = fs::remove_dir_all(&dir);
}

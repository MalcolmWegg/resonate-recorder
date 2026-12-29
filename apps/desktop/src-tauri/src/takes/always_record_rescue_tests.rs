//! Rescue on a tape that is still running, was paused, passed midnight or holds yesterday too.

use super::*;
use crate::cart::engine_bridge::DesktopEngine;
use crate::timecode::tc_clock::samples_to_tc_str;
use rr_bwf::BwfWriter;
use rr_bwf::IxmlMetadata;
use rr_bwf::SampleFormat;
use rr_bwf::WavFormat;
use rr_bwf::WriterConfig;
use rr_bwf::{read_metadata, BextChunk};
use std::fs;
use std::path::PathBuf;

const SR: u32 = 48_000;

fn segment(dir: &Path, name: &str, tref: u64, frames: usize, value: f32) -> BwfWriter {
    let fmt = WavFormat::new(2, SR, SampleFormat::Pcm24).expect("fmt");
    let bext = BextChunk {
        time_reference: tref,
        ..BextChunk::default()
    };
    let cfg = WriterConfig::new(fmt, bext, IxmlMetadata::default());
    let mut w = BwfWriter::create(dir.join(name), cfg).expect("create");
    w.write_interleaved_f32(&vec![value; frames * 2])
        .expect("write");
    w
}

/// Mono-per-track segment: every named track carries its own level.
fn named(dir: &Path, name: &str, tref: u64, frames: usize, tracks: &[(&str, f32)]) {
    let fmt = WavFormat::new(tracks.len() as u16, SR, SampleFormat::Pcm24).expect("fmt");
    let bext = BextChunk {
        time_reference: tref,
        ..BextChunk::default()
    };
    let ixml = IxmlMetadata {
        tracks: (1u16..)
            .zip(tracks)
            .map(|(n, (name, _))| TrackInfo {
                channel_index: n,
                interleave_index: n,
                name: (*name).to_owned(),
                function: TrackFunction::Iso,
            })
            .collect(),
        ..IxmlMetadata::default()
    };
    let mut w = BwfWriter::create(dir.join(name), WriterConfig::new(fmt, bext, ixml)).expect("new");
    let frame: Vec<f32> = tracks.iter().map(|(_, v)| *v).collect();
    w.write_interleaved_f32(&frame.repeat(frames))
        .expect("write");
    w.finalize().expect("finalize");
}

fn temp(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rr-ar2-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ar = dir.join("_AlwaysRecord");
    fs::create_dir_all(&ar).expect("mkdir");
    (dir, ar)
}

fn no_ram() -> RamTail<'static> {
    RamTail {
        samples: &[],
        channels: 2,
        sample_rate: SR,
        end_time_reference: 0,
    }
}

fn last(dir: &Path, secs: u32) -> TakeDto {
    let e = DesktopEngine::new();
    rescue_last_secs_to_roll(dir.to_str().expect("s"), secs, no_ram(), &e.state, dir)
        .expect("rescue")
}

/// Left channel of the rescued file, and its TimeReference.
fn sound(take: &TakeDto) -> (Vec<f32>, u64) {
    let mut r = BwfReader::open(take.file_path.as_deref().expect("path")).expect("open");
    let frames = r.metadata().frame_count as usize;
    let tref = r.metadata().bext.as_ref().expect("bext").time_reference;
    let mut buf = Vec::new();
    r.read_frames_f32(frames, &mut buf).expect("read");
    (buf.iter().step_by(2).copied().collect(), tref)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

#[test]
fn the_same_timecode_yesterday_is_never_rescued_instead_of_today() {
    let (dir, ar) = temp("yesterday");
    let t = 36_000 * u64::from(SR); // 10:00:00 on both days
    segment(&ar, "AR_1000.WAV", t, 48_000, 0.1)
        .finalize()
        .expect("day 1");
    segment(
        &ar,
        "AR_50000.WAV",
        t + 20 * 3_600 * u64::from(SR) / 4,
        48_000,
        0.2,
    )
    .finalize()
    .expect("evening");
    segment(&ar, "AR_87400.WAV", t, 48_000, 0.3)
        .finalize()
        .expect("day 2");

    let (s, _) = sound(&last(&dir, 1));
    assert!(s.iter().all(|v| near(*v, 0.3)), "got {}", s[0]);

    let e = DesktopEngine::new();
    let tc = |n: u64| samples_to_tc_str(n, parse_frame_rate(&e.state.fps), SR);
    let (from, to) = (tc(t + 4_004), tc(t + 40_040));
    let take = rescue_timecode_range_to_roll(dir.to_str().expect("s"), &from, &to, &e.state, &dir)
        .expect("by timecode");
    let (s, _) = sound(&take);
    assert!(s.iter().all(|v| near(*v, 0.3)), "got {}", s[0]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_segment_that_is_being_written_is_part_of_the_rescue() {
    let (dir, ar) = temp("open");
    segment(&ar, "AR_1000.WAV", 1_000_000, 48_000, 0.1)
        .finalize()
        .expect("first");
    let mut open = segment(&ar, "AR_2000.WAV", 1_048_000, 48_000, 0.3);
    open.flush_header().expect("header");
    // Sound that the header does not know of yet: there nearly always is some.
    open.write_interleaved_f32(&vec![0.3; 4_800 * 2])
        .expect("more");

    let (s, tref) = sound(&last(&dir, 1));
    assert!(near(s[0], 0.3) && s.len() == 48_000, "{} {}", s[0], s.len());
    assert_eq!(tref, 1_048_000);
    drop(open);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sound_after_a_pause_of_the_tape_is_kept() {
    let (dir, ar) = temp("pause");
    segment(&ar, "AR_1000.WAV", 1_000_000, 48_000, 0.1)
        .finalize()
        .expect("before");
    // 20 s later the tape runs again: this is what the operator wants.
    segment(&ar, "AR_2000.WAV", 1_048_000 + 960_000, 48_000, 0.3)
        .finalize()
        .expect("after");
    let take = last(&dir, 60);
    let (s, tref) = sound(&take);
    assert!(s.iter().all(|v| near(*v, 0.3)), "got {}", s[0]);
    assert_eq!(tref, 2_008_000);
    assert!(take.notes.contains("only 1 s"), "{}", take.notes);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_rescue_goes_back_over_midnight() {
    let (dir, ar) = temp("midnight");
    let e = DesktopEngine::new();
    let day = tc_day_samples(parse_frame_rate(&e.state.fps), SR);
    segment(&ar, "AR_1000.WAV", day - 48_000, 48_000, 0.1)
        .finalize()
        .expect("before");
    segment(&ar, "AR_2000.WAV", 0, 48_000, 0.3)
        .finalize()
        .expect("after");
    let (s, tref) = sound(&last(&dir, 2));
    assert_eq!(s.len(), 96_000);
    assert!(near(s[0], 0.1) && near(s[95_999], 0.3));
    assert_eq!(tref, day - 48_000);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_rescued_file_says_when_it_was_recorded_and_at_which_frame_rate() {
    let (dir, ar) = temp("meta");
    // 2025-12-22 12:00 UTC
    segment(&ar, "AR_1766404800.WAV", 1_000_000, 48_000, 0.1)
        .finalize()
        .expect("tape");
    let mut e = DesktopEngine::new();
    e.state.fps = "25".into();
    e.state.roll = "A/B".into();
    let take = rescue_last_secs_to_roll(dir.to_str().expect("s"), 1, no_ram(), &e.state, &dir)
        .expect("rescue");
    let path = take.file_path.expect("path");
    assert_eq!(
        Path::new(&path).parent(),
        Some(dir.join(rr_bwf::sanitize_component("A/B")).as_path()),
        "in the folder of the roll"
    );
    let meta = read_metadata(&path).expect("read");
    assert_eq!(meta.ixml.expect("ixml").speed.timecode_rate, "25/1");
    let date = meta.bext.expect("bext").origination_date;
    assert!(
        date.starts_with("2025-12-2"),
        "when the sound was recorded: {date}"
    );
    let _ = fs::remove_dir_all(&dir);
}

fn hours(h: u64) -> u64 {
    h * 3_600 * u64::from(SR)
}

fn range(dir: &Path, fps: &str, from: &str, to: &str) -> Result<TakeDto, String> {
    let mut e = DesktopEngine::new();
    e.state.fps = fps.into();
    rescue_timecode_range_to_roll(dir.to_str().expect("s"), from, to, &e.state, dir)
}

#[test]
fn a_timecode_range_may_cross_midnight() {
    let (dir, ar) = temp("range-midnight");
    let sec = u64::from(SR);
    // 23:59:50 to 23:59:58, then a segment that runs through midnight to 00:00:06.
    segment(&ar, "AR_1000.WAV", hours(24) - 10 * sec, 384_000, 0.1)
        .finalize()
        .expect("before");
    segment(&ar, "AR_1008.WAV", hours(24) - 2 * sec, 384_000, 0.3)
        .finalize()
        .expect("through");
    for (from, to, secs, at) in [
        ("23:59:55:00", "00:00:03:00", 8, hours(24) - 5 * sec),
        ("00:00:01:00", "00:00:03:00", 2, sec),
    ] {
        let (s, tref) = sound(&range(&dir, "24", from, to).expect(from));
        assert_eq!((s.len() as u64, tref), (secs * sec, at), "{from}");
    }
    assert!(range(&dir, "24", "00:00:03:00", "00:00:01:00").is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn arming_a_track_costs_a_rescue_nothing() {
    let (dir, ar) = temp("armed");
    // The tape starts anew when LAV is armed, and again when BOOM is let go.
    named(&ar, "AR_1000.WAV", 1_000_000, 48_000, &[("BOOM", 0.1)]);
    named(
        &ar,
        "AR_1001.WAV",
        1_048_000,
        48_000,
        &[("BOOM", 0.1), ("LAV", 0.3)],
    );
    named(&ar, "AR_1002.WAV", 1_096_000, 48_000, &[("LAV", 0.3)]);
    let take = last(&dir, 3);
    assert_eq!(take.track_names, ["LAV", "BOOM"]);
    let mut r = BwfReader::open(take.file_path.as_deref().expect("path")).expect("open");
    let mut buf = Vec::new();
    r.read_frames_f32(144_000, &mut buf).expect("read");
    assert_eq!(buf.len(), 288_000, "all three seconds");
    let at = |sec: usize| (buf[sec * 96_000 + 48_000], buf[sec * 96_000 + 48_001]);
    for (sec, (lav, boom)) in [(0.0, 0.1), (0.3, 0.1), (0.3, 0.0)].into_iter().enumerate() {
        assert!(
            near(at(sec).0, lav) && near(at(sec).1, boom),
            "{sec}: {:?}",
            at(sec)
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn two_tracks_of_the_same_name_stay_two_tracks() {
    let (dir, ar) = temp("twins");
    named(
        &ar,
        "AR_1000.WAV",
        1_000_000,
        48_000,
        &[("LAV", 0.1), ("LAV", 0.3)],
    );
    let take = last(&dir, 1);
    assert_eq!(take.track_names, ["LAV", "LAV"]);
    let mut r = BwfReader::open(take.file_path.as_deref().expect("path")).expect("open");
    let mut buf = Vec::new();
    r.read_frames_f32(1, &mut buf).expect("read");
    assert!(near(buf[0], 0.1) && near(buf[1], 0.3), "{buf:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_timecode_range_comes_from_the_piece_that_holds_it() {
    let (dir, ar) = temp("piece");
    let sec = u64::from(SR);
    let day = 86_400;
    // Yesterday the whole range, today the whole range and then, after the clock was set back,
    // its last second once more.
    segment(
        &ar,
        &format!("AR_{}.WAV", 1_000_000),
        hours(10),
        480_000,
        0.1,
    )
    .finalize()
    .expect("yesterday");
    segment(
        &ar,
        &format!("AR_{}.WAV", 1_000_000 + day),
        hours(10),
        480_000,
        0.2,
    )
    .finalize()
    .expect("today");
    segment(
        &ar,
        &format!("AR_{}.WAV", 1_000_020 + day),
        hours(10) + 7 * sec,
        48_000,
        0.3,
    )
    .finalize()
    .expect("again");
    let (s, tref) = sound(&range(&dir, "24", "10:00:02:00", "10:00:08:00").expect("range"));
    assert_eq!((s.len() as u64, tref), (6 * sec, hours(10) + 2 * sec));
    assert!(
        s.iter().all(|v| near(*v, 0.2)),
        "today's whole range, got {}",
        s[0]
    );
    let _ = fs::remove_dir_all(&dir);
}

//! Files with a known sound at a known time, placed beside a take and read back.

use std::path::{Path, PathBuf};

use rr_bwf::{read_metadata, BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat};
use rr_bwf::{TrackFunction, TrackInfo, WavFormat, WriterConfig};
use rr_storage::{from_to, place_by_timecode, Lane, Piece, StorageError};

const RATE: u32 = 48_000;
const DAY: u64 = 86_400 * RATE as u64;

/// Sample `t` of the day on channel `c`: tells where it belongs. Exact in 24 bits.
fn sound(t: u64, c: usize) -> f32 {
    ((t * 7 + c as u64 * 1_000_003) % 8_000_000) as f32 / 8_388_608.0 - 0.375
}

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-place-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

fn file(path: &Path, start: u64, frames: u64, names: &[&str], fmt: SampleFormat) {
    let bext = BextChunk {
        time_reference: start,
        ..BextChunk::default()
    };
    let tracks = names.iter().zip(1..).map(|(name, n)| TrackInfo {
        channel_index: n,
        interleave_index: n,
        name: (*name).into(),
        function: TrackFunction::Iso,
    });
    let ixml = IxmlMetadata {
        scene: "12A".into(),
        tracks: tracks.collect(),
        ..IxmlMetadata::default()
    };
    let format = WavFormat::new(names.len() as u16, RATE, fmt).expect("format");
    let mut w = BwfWriter::create(path, WriterConfig::new(format, bext, ixml)).expect("file");
    let all = (0..frames).flat_map(|f| (0..names.len()).map(move |c| sound((start + f) % DAY, c)));
    w.write_interleaved_f32(&all.collect::<Vec<_>>())
        .expect("sound");
    w.finalize().expect("end");
}

fn read(path: &Path) -> Vec<f32> {
    let mut all = Vec::new();
    let mut r = BwfReader::open(path).expect("file");
    while r.read_frames_f32(9_999, &mut all).expect("sound") > 0 {}
    all
}

fn lane(names: &[&str], pieces: &[(&Path, i64)]) -> Lane {
    let piece = |(path, at): &(&Path, i64)| Piece {
        path: path.to_path_buf(),
        at: *at,
    };
    Lane {
        names: names.iter().map(|n| (*n).into()).collect(),
        pieces: pieces.iter().map(piece).collect(),
    }
}

#[test]
fn every_sample_of_a_pack_is_where_the_take_was_at_that_time() {
    let d = dir("all");
    let begin = 10 * 3_600 * u64::from(RATE);
    let take = d.join("take.wav");
    file(&take, begin, 100_000, &["Mix", "Boom"], SampleFormat::Pcm24);
    // A pack that ran before and after, one in two files with a hole of 1000 between them.
    let long = d.join("long.wav");
    file(
        &long,
        begin - 50_001,
        300_000,
        &["Anna"],
        SampleFormat::Pcm24,
    );
    let (a, b) = (d.join("a.wav"), d.join("b.wav"));
    file(&a, begin + 20_000, 30_000, &["L", "R"], SampleFormat::Pcm24);
    file(&b, begin + 51_000, 90_000, &["L", "R"], SampleFormat::Pcm24);
    let lanes = [
        lane(&["Anna"], &[(&long, -50_001)]),
        lane(&["Plant L", "Plant R"], &[(&a, 20_000), (&b, 51_000)]),
    ];
    let out = d.join("out.wav");
    let had = place_by_timecode(&take, &lanes, true, &out, &mut || true).expect("placed");
    assert_eq!(had, [100_000, 79_000]);

    let got = read(&out);
    assert_eq!(got.len(), 100_000 * 5);
    for (f, frame) in got.as_chunks::<5>().0.iter().enumerate() {
        let t = begin + f as u64;
        assert_eq!(
            frame[..3],
            [sound(t, 0), sound(t, 1), sound(t, 0)],
            "frame {f}"
        );
        let plant = (20_000..50_000).contains(&f) || f >= 51_000;
        let want = if plant {
            [sound(t, 0), sound(t, 1)]
        } else {
            [0.0, 0.0]
        };
        assert_eq!(frame[3..], want, "frame {f}");
    }
    let (m, old) = (
        read_metadata(&out).expect("meta"),
        read_metadata(&take).expect("meta"),
    );
    assert_eq!(m.bext.expect("bext").time_reference, begin);
    assert_eq!(m.format.sample_format, SampleFormat::Pcm24);
    let (m, old) = (m.ixml.expect("ixml"), old.ixml.expect("ixml"));
    let names: Vec<_> = m.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Mix", "Boom", "Anna", "Plant L", "Plant R"]);
    assert_eq!(m.scene, "12A");
    assert_ne!(m.file_uid, old.file_uid);
    // Never over a file that is there.
    assert!(place_by_timecode(&take, &lanes, true, &out, &mut || true).is_err());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn packs_alone_are_as_long_as_the_take_and_keep_their_better_format() {
    let d = dir("alone");
    let (take, pack) = (d.join("take.wav"), d.join("pack.wav"));
    file(&take, 500_000, 40_000, &["Mix"], SampleFormat::Pcm16);
    file(&pack, 510_000, 5_000, &["Ben"], SampleFormat::Float32);
    let out = d.join("out.wav");
    let lanes = [lane(&["Ben"], &[(&pack, 10_000)])];
    let had = place_by_timecode(&take, &lanes, false, &out, &mut || true).expect("placed");
    assert_eq!(had, [5_000]);
    let got = read(&out);
    assert_eq!(got.len(), 40_000);
    assert_eq!(
        (got[9_999], got[10_000], got[15_000]),
        (0.0, sound(510_000, 0), 0.0)
    );
    let format = read_metadata(&out).expect("meta").format;
    assert_eq!(format.sample_format, SampleFormat::Float32);
    let mut n = 0;
    let stop = &mut || {
        n += 1;
        n < 2
    };
    let stopped = place_by_timecode(&take, &lanes, true, &d.join("no.wav"), stop);
    assert!(matches!(stopped, Err(StorageError::Stopped)));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn midnight_is_a_time_like_any_other() {
    assert_eq!(from_to(1_000, 1_500, DAY), 500);
    assert_eq!(from_to(1_500, 1_000, DAY), -500);
    assert_eq!(from_to(DAY - 100, 200, DAY), 300);
    assert_eq!(from_to(200, DAY - 100, DAY), -300);
}

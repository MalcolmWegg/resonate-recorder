use super::*;
use rr_bwf::WriterConfig;
use std::path::Path;

use rr_bwf::{BextChunk, IxmlMetadata, SampleFormat, WavFormat};

const DAY: u64 = 48_000 * 86_400;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn config() -> WriterConfig {
    let format = WavFormat::new(1, 48_000, SampleFormat::Pcm24).expect("format");
    WriterConfig::new(format, BextChunk::default(), IxmlMetadata::default())
}

fn open(dir: &Path) -> DriveWriter {
    begin(dir, config()).keep_new("T.WAV")
}

fn begin(dir: &Path, config: WriterConfig) -> OpeningDrive {
    let map = ChannelMap::new(1, &[0], false);
    let d = OpeningDrive::begin(dir.into(), config, map, DAY).expect("starts");
    d.names(soon()).expect("answers");
    d
}

impl OpeningDrive {
    fn keep_new(self, name: &str) -> DriveWriter {
        self.open(name);
        self.opened(soon()).expect("opens");
        self.keep(name)
    }
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rr-drive-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// One second of sound that says which second it is.
fn second(n: usize) -> Vec<f32> {
    vec![(n % 100) as f32 / 100.0; 48_000]
}

#[test]
fn channel_map_routes_unpatched_and_out_of_range_to_silence() {
    let map = ChannelMap::new(2, &[1, UNPATCHED_SRC, 5], false);
    let mut out = Vec::new();
    let s = map.map(&[0.1, 0.2, 0.3, 2.0], &mut out);
    assert_eq!(s, &[0.2, 0.0, 0.0, 1.0, 0.0, 0.0]);
}

#[test]
fn float_output_keeps_headroom() {
    let map = ChannelMap::new(1, &[0], true);
    let mut out = Vec::new();
    assert_eq!(map.map(&[1.5, -2.0], &mut out), &[1.5, -2.0]);
    let map16 = ChannelMap::new(1, &[0], false);
    assert_eq!(map16.map(&[1.5, -2.0], &mut out), &[1.0, -1.0]);
}

/// The backup drive hangs for good. The main file must not notice, and nobody may wait.
#[test]
fn a_hung_drive_never_touches_the_other_copy() {
    let dir = temp("hung");
    let good = open(&dir);
    let (hung, memory) = DriveWriter::hung(PathBuf::from("hung"), 1);
    let mut feed = TakeFeed::new([&good, &hung].into_iter(), 48_000);
    let began = Instant::now();
    for n in 0..75 {
        // As in real life the good drive keeps up.
        while good.status.waiting() > 0 {
            std::thread::yield_now();
        }
        let fed = feed.push(second(n));
        assert_eq!(
            fed,
            Fed {
                lost: 0,
                recording: true
            },
            "second {n}"
        );
        assert_eq!(hung.status.error().is_some(), n >= 60, "second {n}");
    }
    assert!(began.elapsed() < Duration::from_secs(20));
    drop(feed);
    good.end();
    assert!(good.status.wait_closed(Duration::from_secs(10)));
    assert_eq!(
        (good.status.error(), good.status.written()),
        (None, 75 * 48_000)
    );
    let meta = rr_bwf::read_metadata(dir.join("T.WAV")).expect("whole file");
    assert_eq!(meta.frame_count, 75 * 48_000);
    // The hung one still has its first minute if it ever wakes up.
    assert_eq!(memory.samples(1).len(), 60 * 48_000);
    assert!(!hung.status.is_closed());
    let _ = std::fs::remove_dir_all(&dir);
}

/// With no other copy the lost part is counted, and becomes silence of exactly its length.
#[test]
fn the_only_drive_hangs_too_long_and_comes_back() {
    let (only, memory) = DriveWriter::hung(PathBuf::from("only"), 1);
    let mut feed = TakeFeed::new(std::iter::once(&only), 48_000);
    let lost: u64 = (0..70).map(|n| feed.push(second(n)).lost).sum();
    assert_eq!(lost, 10 * 48_000);
    assert_eq!(
        only.status.error(),
        None,
        "the only drive is never given up"
    );
    only.status.waiting.store(0, Ordering::Release);
    assert_eq!(
        feed.push(second(70)),
        Fed {
            lost: 0,
            recording: true
        }
    );
    drop(feed);
    let got = memory.samples(1);
    let want: Vec<f32> = (0..71)
        .flat_map(|n| {
            if (60..70).contains(&n) {
                vec![0.0; 48_000]
            } else {
                second(n)
            }
        })
        .collect();
    assert!(got == want, "{} samples", got.len());
}

#[test]
fn a_drive_that_fails_is_reported_and_the_feed_says_when_nobody_is_left() {
    let (a, _ma) = DriveWriter::hung(PathBuf::from("a"), 1);
    let (b, mb) = DriveWriter::hung(PathBuf::from("b"), 1);
    let mut feed = TakeFeed::new([&a, &b].into_iter(), 48_000);
    assert!(feed.push(second(1)).recording);
    a.status.fail("unplugged".into());
    a.status.fail("and more trouble".into());
    assert_eq!(a.status.error().as_deref(), Some("unplugged"));
    assert!(feed.push(second(2)).recording, "the other one goes on");
    assert_eq!(mb.samples(1).len(), 2 * 48_000);
    drop(mb);
    assert!(!feed.push(second(3)).recording);
}

/// Another program makes a file of that name after the drive was asked for its names.
#[test]
fn a_name_that_is_taken_after_all_is_never_overwritten() {
    let dir = temp("taken");
    let d = begin(&dir, config());
    let theirs = dir.join("T.WAV");
    std::fs::write(&theirs, b"theirs").expect("write");
    d.open("T.WAV");
    let r = d.opened(soon());
    assert!(matches!(r, Err(NotOpened::NameTaken(_))), "{r:?}");
    // The other drive could not take the next one, so this one is asked for a third.
    d.open("T_01.WAV");
    d.opened(soon()).expect("free");
    assert!(dir.join("T_01.WAV").exists());
    let d = d.keep_new("T_02.WAV");
    let mut feed = TakeFeed::new(std::iter::once(&d), 48_000);
    feed.push(second(1));
    drop(feed);
    d.end();
    assert!(d.status.wait_closed(Duration::from_secs(10)));
    assert_eq!(std::fs::read(&theirs).expect("read"), b"theirs");
    assert!(!dir.join("T_01.WAV").exists(), "nothing is left behind");
    let meta = rr_bwf::read_metadata(dir.join("T_02.WAV")).expect("take");
    assert_eq!(meta.frame_count, 48_000);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_nobody_wants_any_more_goes_away() {
    let dir = temp("unwanted");
    let d = begin(&dir, config());
    d.open("T.WAV");
    d.opened(soon()).expect("opens");
    let status = Arc::clone(&d.status);
    drop(d);
    assert!(status.wait_closed(Duration::from_secs(10)));
    assert!(!dir.join("T.WAV").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_drive_without_a_thread_is_an_error_and_not_the_end() {
    let dir = temp("nothread");
    crate::system::fast_thread::NO_ROOM.set(true);
    let r = OpeningDrive::begin(dir, config(), ChannelMap::new(1, &[0], false), DAY);
    crate::system::fast_thread::NO_ROOM.set(false);
    assert!(r.is_err_and(|e| e.contains("another thread")));
}

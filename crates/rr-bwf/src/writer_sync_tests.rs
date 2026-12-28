use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use super::*;
use crate::samples::SampleFormat;

const BLOCK: usize = 480;

fn writer(name: &str) -> BwfWriter {
    let dir = std::env::temp_dir().join(format!("rr-sync-{}-{name}", std::process::id()));
    let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).unwrap();
    let mut cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
    cfg.flush_interval_secs = 1;
    BwfWriter::create(dir.join("a.wav"), cfg).unwrap()
}

fn on_disk(w: &BwfWriter) -> u64 {
    std::fs::metadata(w.path()).unwrap().len() - w.data_payload_offset
}

/// Writes for `ms`; the longest one block took.
fn write_for(w: &mut BwfWriter, ms: u64) -> Result<Duration> {
    let (t, mut longest) = (Instant::now(), Duration::ZERO);
    while t.elapsed() < Duration::from_millis(ms) {
        let a = Instant::now();
        w.write_interleaved_f32(&[0.25; BLOCK * 2])?;
        longest = longest.max(a.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(longest)
}

#[test]
fn a_slow_drive_does_not_keep_sound_in_the_app() {
    let mut w = writer("slow");
    let asked = Arc::new(AtomicU32::new(0));
    let n = Arc::clone(&asked);
    w.sync = BackgroundSync::start(move || {
        n.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(900));
        Ok(())
    })
    .ok();
    let longest = write_for(&mut w, 1_700).unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert!(longest < Duration::from_millis(400), "{longest:?}");
    assert_eq!(on_disk(&w), w.data_bytes_written());
}

#[test]
fn a_drive_that_hangs_holds_the_writer_after_two_seconds() {
    let mut w = writer("hung");
    w.sync = BackgroundSync::start(|| {
        std::thread::sleep(Duration::from_millis(3_500));
        Ok(())
    })
    .ok();
    let longest = write_for(&mut w, 3_300).unwrap();
    assert!(longest > Duration::from_millis(1_000), "{longest:?}");
}

/// Only what was in the file when the drive was asked, and only once it has answered.
#[test]
fn frames_are_safe_when_the_drive_says_so() {
    let mut w = writer("safe");
    let (ask, asked) = std::sync::mpsc::channel();
    let (say, answer) = std::sync::mpsc::channel::<std::io::Result<()>>();
    w.sync = BackgroundSync::start(move || {
        let _ = ask.send(());
        answer.recv().unwrap()
    })
    .ok();
    let block = [0.25; BLOCK * 2];
    w.write_interleaved_f32(&block).unwrap();
    assert_eq!(w.frames_safe(), 0);
    std::thread::sleep(Duration::from_millis(1_050));
    w.write_interleaved_f32(&block).unwrap();
    asked.recv().unwrap();
    w.write_interleaved_f32(&block).unwrap();
    assert_eq!((w.frames_written(), w.frames_safe()), (3 * 480, 0));
    say.send(Ok(())).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    w.write_interleaved_f32(&block).unwrap();
    assert_eq!((w.frames_written(), w.frames_safe()), (4 * 480, 2 * 480));
    // The next one goes wrong: nothing more is safe.
    std::thread::sleep(Duration::from_millis(1_000));
    w.write_interleaved_f32(&block).unwrap();
    asked.recv().unwrap();
    say.send(Err(std::io::Error::other("bad block"))).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(w.write_interleaved_f32(&block).is_err());
    assert_eq!(w.frames_safe(), 2 * 480);
}

#[test]
fn an_error_of_the_drive_reaches_the_writer() {
    let mut w = writer("error");
    w.sync = BackgroundSync::start(|| Err(std::io::Error::other("drive is full"))).ok();
    let e = write_for(&mut w, 1_500).unwrap_err();
    assert!(e.to_string().contains("drive is full"), "{e}");

    let mut w = writer("error-at-the-end");
    w.sync = BackgroundSync::start(|| Err(std::io::Error::other("drive is full"))).ok();
    w.write_interleaved_f32(&[0.25; BLOCK * 2]).unwrap();
    w.sync.as_mut().unwrap().begin().unwrap();
    assert!(w.finalize().is_err());
}

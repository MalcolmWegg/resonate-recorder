use super::*;
use rr_bwf::{
    BextChunk, BwfWriter, IxmlMetadata, SampleFormat, SpeedInfo, WavFormat, WriterConfig,
};

const SEC: usize = 48_000;

struct Room {
    dir: PathBuf,
    shared: Shared,
    worker: Worker,
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn room(tag: &str) -> Room {
    let dir = std::env::temp_dir().join(format!("rr-listen-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut e = DesktopEngine::with_folders(Some(&dir.display().to_string()), None);
    e.state.takes.clear();
    let mut r = Room {
        dir,
        shared: Arc::new(Mutex::new(e)),
        worker: Worker::default(),
    };
    r.worker.round(&r.shared);
    r
}

fn noise(secs: usize) -> Vec<f32> {
    let mut x = 7u32;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32 - 0.5) * 0.05
    };
    (0..secs * SEC * 2).map(|_| next()).collect()
}

fn writer(path: &Path, format: SampleFormat) -> BwfWriter {
    let bext = BextChunk {
        time_reference: 48_000 * 3600,
        ..Default::default()
    };
    let ixml = IxmlMetadata {
        speed: SpeedInfo {
            timecode_rate: "25/1".into(),
            timecode_flag: Some("NDF".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let fmt = WavFormat::new(2, 48_000, format).expect("format");
    BwfWriter::create(path, WriterConfig::new(fmt, bext, ixml)).expect("create")
}

impl Room {
    fn take(&self, id: &str, samples: &[f32], format: SampleFormat) {
        let path = self.dir.join(format!("{id}.wav"));
        let mut w = writer(&path, format);
        w.write_interleaved_f32(samples).expect("write");
        w.finalize().expect("finalize");
        self.enter(id, &path, samples.len() as f64 / 96e3);
    }

    fn enter(&self, id: &str, path: &Path, duration_secs: f64) {
        let mut t = crate::cart::seed::test_take();
        t.id = id.into();
        t.file_path = Some(path.display().to_string());
        t.duration_secs = duration_secs;
        (t.edit_owed, t.moving) = (false, None);
        lock(&self.shared).state.takes.insert(0, t);
    }

    fn report(&mut self, id: &str) -> Option<ReportDto> {
        self.worker.round(&self.shared);
        let g = lock(&self.shared);
        g.listening
            .reports
            .iter()
            .find(|r| r.take_id == id)
            .cloned()
    }
}

#[test]
fn a_new_take_is_checked_by_itself_and_told_by_track_and_timecode() {
    let mut r = room("new");
    let mut s = noise(6);
    s[(2 * SEC) * 2 + 1] = 1.0;
    (4 * SEC..4 * SEC + 4800).for_each(|f| s[f * 2] = 0.0);
    r.take("a", &s, SampleFormat::Pcm24);
    let got = r.report("a").expect("report");
    assert!(got.done && got.failed.is_none(), "{got:?}");
    let all: Vec<_> = got
        .found
        .iter()
        .map(|f| (f.track, f.kind, f.tc.as_str()))
        .collect();
    assert_eq!(
        all,
        [(1, "CLIP", "01:00:02:00"), (0, "DROPOUT", "01:00:04:00")]
    );
    assert_eq!(got.found[1].detail, "100 ms");
    assert_eq!(got.loudest, "Mix R +0.0 dBFS");
}

#[test]
fn thirty_two_bit_float_says_how_far_over() {
    let mut r = room("float");
    r.take("a", &[0.0, 2.0, 0.0, 0.0], SampleFormat::Float32);
    assert_eq!(r.report("a").expect("report").found[0].detail, "+6.0 dBFS");
}

#[test]
fn off_means_only_when_asked() {
    let mut r = room("off");
    lock(&r.shared).listening.when = When::Off;
    r.take("a", &noise(1), SampleFormat::Pcm24);
    assert_eq!(r.report("a"), None);
    lock(&r.shared).listening.asked = Some("a".into());
    assert!(r.report("a").expect("report").done);
    assert_eq!(lock(&r.shared).listening.asked, None);
}

#[test]
fn a_file_that_cannot_be_read_is_never_called_clean() {
    let mut r = room("bad");
    let path = r.dir.join("bad.wav");
    std::fs::write(&path, b"this is no sound").expect("write");
    r.enter("bad", &path, 9.0);
    let got = r.report("bad").expect("report");
    assert!(!got.done && got.failed.is_some(), "{got:?}");
    // Shorter than the take was.
    r.take("a", &noise(3), SampleFormat::Pcm24);
    lock(&r.shared).state.takes[0].duration_secs = 60.0;
    let got = r.report("a").expect("report");
    assert!(got
        .failed
        .expect("failed")
        .contains("ONLY THE FIRST 3 OF 60"));
}

#[test]
fn a_growing_file_gives_the_same_as_the_finished_one() {
    let r = room("grow");
    let mut s = noise(8);
    (3 * SEC..3 * SEC + 2400).for_each(|f| s[f * 2] = 0.0);
    s[(7 * SEC) * 2] = 1.0;
    let path = r.dir.join("grow.wav");
    let mut w = writer(&path, SampleFormat::Pcm24);
    let mut live: Option<Reader> = None;
    for part in s.chunks(SEC * 3) {
        w.write_interleaved_f32(part).expect("write");
        w.flush_header().expect("header");
        let mut reader = match live.take() {
            Some(l) => l,
            None => Reader::open(&path, &BTreeSet::new())
                .expect("open")
                .expect("sound"),
        };
        assert!(reader.catch_up(&mut || true).expect("read"));
        live = Some(reader);
        // The start of the take is known only when the file is there already.
        w.set_start(48_000 * 3600 * 2, 0).expect("start");
    }
    w.finalize().expect("finalize");
    let live = live.expect("live").report("x");
    let mut after = Reader::open(&path, &BTreeSet::new())
        .expect("open")
        .expect("sound");
    after.catch_up(&mut || true).expect("read");
    assert_eq!(live, after.report("x"));
    let tcs: Vec<_> = live.found.iter().map(|f| f.tc.as_str()).collect();
    assert_eq!(tcs, ["02:00:03:00", "02:00:07:00"], "{live:?}");
}

#[test]
fn timecode_and_slate_tracks_are_not_judged() {
    let r = room("ltc");
    let path = r.dir.join("a.wav");
    let mut w = writer(&path, SampleFormat::Pcm24);
    w.write_interleaved_f32(&vec![1.0; SEC * 2]).expect("write");
    w.finalize().expect("finalize");
    let no_mic = BTreeSet::from(["Mix L".to_owned()]);
    let mut c = Reader::open(&path, &no_mic).expect("open").expect("sound");
    c.catch_up(&mut || true).expect("read");
    assert!(c.report("x").found.iter().all(|f| f.track == 1));
}

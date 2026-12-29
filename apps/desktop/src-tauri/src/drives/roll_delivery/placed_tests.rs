use crate::drives::roll_delivery::placed::look::start_of;
use rr_bwf::read_metadata;
use rr_bwf::{BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, TrackFunction};
use rr_bwf::{TrackInfo, WavFormat, WriterConfig};

use super::*;

struct Cart {
    shared: Shared,
    base: PathBuf,
}

impl Drop for Cart {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Cart {
    /// One take of a tenth of a second at 01:00:00:00.
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!("rr-placed-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("packs")).expect("dir");
        fs::create_dir_all(base.join("out")).expect("dir");
        let mut e = DesktopEngine::new();
        e.allow_offline_record = true;
        e.set_storage_paths(base.join("main").display().to_string(), None)
            .expect("folder");
        e.start_record().expect("roll");
        let armed = |t: &&crate::cart::types::TrackDto| t.armed && !t.ltc_channel;
        let n = e.state.tracks.iter().filter(armed).count();
        e.recorder.try_push_frames(vec![0.25; 4_800 * n]);
        e.recorder.set_start(HOUR, 0);
        e.stop_record().expect("stop");
        Self {
            shared: Arc::new(Mutex::new(e)),
            base,
        }
    }

    fn take(&self) -> (TakeDto, BwfMetadata) {
        let t = lock(&self.shared).state.takes[0].clone();
        let meta = read_metadata(t.file_path.as_deref().expect("file")).expect("meta");
        (t, meta)
    }

    fn pack(&self, name: &str, start: u64, frames: usize, track: &str, rate: u32) {
        let path = self.base.join("packs").join(name);
        fs::create_dir_all(path.parent().expect("dir")).expect("dir");
        let bext = BextChunk {
            time_reference: start,
            ..BextChunk::default()
        };
        let mut ixml = IxmlMetadata {
            tracks: vec![TrackInfo {
                channel_index: 1,
                interleave_index: 1,
                name: track.into(),
                function: TrackFunction::Iso,
            }],
            ..IxmlMetadata::default()
        };
        let fps = self.take().1.ixml.expect("ixml").speed;
        ixml.speed = fps;
        let format = WavFormat::new(1, rate, SampleFormat::Pcm24).expect("format");
        let mut w = BwfWriter::create(path, WriterConfig::new(format, bext, ixml)).expect("file");
        w.write_interleaved_f32(&vec![0.5; frames]).expect("sound");
        w.finalize().expect("end");
    }

    fn wish(&self) -> Wish {
        Wish {
            roll: self.take().0.roll,
            folder: self.base.join("packs").display().to_string(),
            ahead_ms: 0.0,
        }
    }

    fn plan(&self, ahead_ms: f64) -> Plan {
        let wish = Wish {
            ahead_ms,
            ..self.wish()
        };
        look(&self.shared, &wish).expect("look").1
    }
}

const HOUR: u64 = 3_600 * 48_000;

fn read(path: &Path) -> (Vec<String>, usize, Vec<f32>) {
    let mut r = BwfReader::open(path).expect("file");
    let x = r.metadata().ixml.clone().expect("ixml");
    let n = usize::from(r.metadata().format.channels);
    let mut all = Vec::new();
    while r.read_frames_f32(4_096, &mut all).expect("sound") > 0 {}
    (x.tracks.into_iter().map(|t| t.name).collect(), n, all)
}

#[test]
fn files_of_packs_are_found_by_their_time_and_become_tracks_of_the_take() {
    let c = Cart::new("one");
    let (take, meta) = c.take();
    assert_eq!((start_of(&meta), meta.frame_count), (HOUR, 4_800));
    // Began before and stopped in the middle; a second file of the same pack goes on.
    c.pack("Anna/T1.wav", HOUR - 1_000, 3_000, "Anna", 48_000);
    c.pack("Anna/T2.wav", HOUR + 2_000, 9_000, "Anna", 48_000);
    c.pack("Ben.wav", HOUR + 1_200, 2_400, "", 48_000);
    c.pack("Lunch.wav", HOUR * 5, 2_400, "Ben", 48_000);
    c.pack("Wrong.wav", HOUR, 2_400, "Wrong", 44_100);
    c.pack("Zero.wav", 0, 2_400, "Zero", 48_000);
    fs::write(c.base.join("packs/broken.wav"), "no sound").expect("file");
    fs::write(c.base.join("packs/._Ben.wav"), "of a Mac").expect("file");

    let plan = c.plan(0.0);
    let packs = &plan.takes[0].packs;
    assert_eq!(*packs, [("Anna".to_owned(), 100), ("Ben".to_owned(), 50)]);
    let of = |name: &str| {
        let f = plan
            .files
            .iter()
            .find(|f| f.name.ends_with(name))
            .expect(name);
        (f.takes, f.problem.clone().unwrap_or_default())
    };
    assert_eq!(plan.files.len(), 7);
    assert_eq!((of("T1.wav").0, of("T2.wav").0, of("Ben.wav").0), (1, 1, 1));
    assert_eq!(of("Lunch.wav"), (0, String::new()));
    assert!(of("Wrong.wav").1.contains("44100 Hz"));
    assert!(of("Zero.wav").1.contains("no timecode"));
    assert!(of("broken.wav").1.contains("cannot be read"));

    let before = fs::read(take.file_path.as_deref().expect("file")).expect("read");
    let text = place(&c.shared, &c.wish(), true, &c.base.join("out")).expect("placed");
    assert!(text.contains("1 file for 1 take"), "{text}");
    let out = c.base.join("out").join(format!("PLACED_{}", take.roll));
    let (names, n, sound) = read(&out.join(&take.filename));
    assert_eq!(
        (names.len(), n),
        (usize::from(meta.format.channels) + 2, names.len())
    );
    assert_eq!(names[n - 2..], ["Anna", "Ben"]);
    for (f, frame) in sound.chunks_exact(n).enumerate() {
        let ben = if (1_200..3_600).contains(&f) {
            0.5
        } else {
            0.0
        };
        assert_eq!(frame[n - 2..], [0.5, ben], "frame {f}");
    }
    let lists = fs::read_dir(&out).expect("dir").count();
    assert!(lists >= 2, "a checksum list is there too");
    let after = fs::read(take.file_path.as_deref().expect("file")).expect("read");
    assert!(before == after, "the recording was touched");

    // Once more: beside the first one, one file for each pack.
    let text = place(&c.shared, &c.wish(), false, &c.base.join("out")).expect("placed");
    assert!(text.contains("_2: 2 files"), "{text}");
    let stem = take.filename.rsplit_once('.').expect("ending").0;
    let out = c.base.join("out").join(format!("PLACED_{}_2", take.roll));
    let (names, n, sound) = read(&out.join(format!("{stem}_Ben.WAV")));
    assert_eq!((names, n, sound.len()), (vec!["Ben".to_owned()], 1, 4_800));
    assert_eq!((sound[1_199], sound[1_200]), (0.0, 0.5));
}

#[test]
fn a_clock_that_was_ahead_is_put_right() {
    let c = Cart::new("ahead");
    // Half a second ahead: by its own clock it was too late for the take.
    c.pack("Cleo.wav", HOUR + 24_000, 4_800, "Cleo", 48_000);
    assert!(c.plan(0.0).takes[0].packs.is_empty());
    let err = place(&c.shared, &c.wish(), true, &c.base.join("out"));
    assert!(err.is_err_and(|e| e.contains("no file in that folder")));
    assert_eq!(fs::read_dir(c.base.join("out")).expect("dir").count(), 0);
    assert_eq!(c.plan(500.0).takes[0].packs, [("Cleo".to_owned(), 100)]);
}

#[test]
fn a_pack_with_two_files_at_the_same_time_gets_two_tracks() {
    let c = Cart::new("two");
    c.pack("A.wav", HOUR, 4_800, "Lav", 48_000);
    c.pack("B.wav", HOUR, 4_800, "Lav", 48_000);
    assert_eq!(c.plan(0.0).takes[0].packs.len(), 2);
    let text = place(&c.shared, &c.wish(), false, &c.base.join("out")).expect("placed");
    assert!(text.contains("2 files"), "{text}");
}

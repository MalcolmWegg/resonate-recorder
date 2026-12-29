use super::super::{ChannelMap, DriveWriter, OpeningDrive, TakeFeed};
use super::*;

use std::io::{Error, ErrorKind};
use std::sync::atomic::AtomicU64;
use std::sync::Mutex;

use rr_bwf::reader::read_metadata_for_recovery;
use rr_bwf::{
    read_metadata, BextChunk, BwfReader, CueChunk, IxmlMetadata, SampleFormat, WavFormat,
};

const RATE: usize = 48_000;
/// One block of 10 ms at 48 kHz.
const BLOCK: usize = 480;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rr-parts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("mkdir");
    d
}

/// Sound that is different in every frame and channel, exact in 24 bits.
fn sample(frame: u64, ch: usize) -> f32 {
    let n = (frame * 7 + ch as u64 * 1_000_003 + 1) % 8_000_000;
    n as f32 / 8_388_608.0
}

fn block(at: u64, frames: usize, ch: usize) -> Vec<f32> {
    let frame = |f: usize| (0..ch).map(move |c| sample(at + f as u64, c));
    (0..frames).flat_map(frame).collect()
}

struct Rig {
    drive: DriveWriter,
    feed: Option<TakeFeed>,
    ch: usize,
    pushed: u64,
}

struct Setup {
    ch: usize,
    rate: u32,
    start: u64,
    pre_roll: Option<u32>,
}

const PLAIN: Setup = Setup {
    ch: 2,
    rate: RATE as u32,
    start: 4_800_000,
    pre_roll: None,
};

fn rig(dir: &Path, s: &Setup, fault: Option<Fault>) -> Rig {
    let format = WavFormat::new(s.ch as u16, s.rate, SampleFormat::Pcm24).expect("format");
    let bext = BextChunk {
        origination_date: "2026-12-31".into(),
        origination_time: "23:59:58".into(),
        coding_history: "A=PCM,T=Resonate Recorder,2026-12-31,23:59:58,0001\r\n".into(),
        ..BextChunk::default()
    };
    let mut config = WriterConfig::new(format, bext, IxmlMetadata::default());
    config.flush_interval_secs = 1;
    config.cues = s.pre_roll.map(CueChunk::pre_roll_marker);
    let all: Vec<usize> = (0..s.ch).collect();
    let map = ChannelMap::new(s.ch, &all, false);
    super::super::FAULT.set(fault);
    let d = OpeningDrive::begin(dir.into(), config, map, u64::from(s.rate) * 86_400);
    super::super::FAULT.set(None);
    let d = d.expect("starts");
    let soon = Instant::now() + Duration::from_secs(10);
    d.names(soon).expect("answers");
    d.open("1_T01.WAV");
    d.opened(soon).expect("opens");
    let drive = d.keep("1_T01.WAV");
    let feed = TakeFeed::new(std::iter::once(&drive), s.rate);
    drive.set_start(s.start, s.pre_roll.unwrap_or(0));
    Rig {
        drive,
        feed: Some(feed),
        ch: s.ch,
        pushed: 0,
    }
}

impl Rig {
    /// One block of 10 ms.
    fn push(&mut self) -> bool {
        self.push_frames(BLOCK)
    }

    fn push_frames(&mut self, frames: usize) -> bool {
        let sound = block(self.pushed, frames, self.ch);
        let fed = self.feed.as_mut().expect("rolling").push(sound);
        self.pushed += frames as u64;
        fed.recording
    }

    /// Sound as it comes from an interface.
    fn live(&mut self, ms: u64) {
        let began = Instant::now();
        for n in 1..=ms / 10 {
            self.push();
            let due = Duration::from_millis(n * 10);
            std::thread::sleep(due.saturating_sub(began.elapsed()));
        }
    }

    fn stop(&mut self) {
        self.feed = None;
        self.drive.end();
    }

    fn stop_and_wait(&mut self) -> Vec<Part> {
        self.stop();
        assert!(self.drive.status.wait_closed(Duration::from_secs(90)));
        self.drive.status.parts()
    }
}

fn wait(what: &str, mut is: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is() {
        assert!(began.elapsed() < Duration::from_secs(30), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every sample of the first `frames` is in the parts, in its place, with no hole. Where two
/// parts have the same frame, the later one counts: the end of a file that failed may be damaged.
/// Returns the length of the parts, and how many frames are in two of them.
fn check(parts: &[Part], ch: usize, start: u64, frames: u64) -> (Vec<u64>, u64) {
    let mut at = 0;
    let mut twice = 0;
    let mut lengths = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        assert!(p.whole, "{p:?}");
        let mut r = BwfReader::open(&p.path).expect("opens");
        let meta = r.metadata().clone();
        assert_eq!(meta.frame_count, p.frames, "{p:?}");
        assert!(!rr_bwf::needs_recovery(&p.path).expect("readable"));
        let rate = u64::from(meta.format.sample_rate);
        let time = meta.bext.as_ref().expect("bext").time_reference;
        let want = match p.first {
            0 => start,
            n => (start + n) % (rate * 86_400),
        };
        assert_eq!(time, want, "time of {}", p.path.display());
        assert!(
            p.first <= at,
            "a hole of {} frames before {p:?}",
            p.first - at
        );
        twice += at - p.first;
        let next = parts.get(i + 1).map_or(u64::MAX, |n| n.first);
        let sound = p.frames.min(next - p.first) as usize;
        let mut got = Vec::new();
        r.read_frames_f32(sound, &mut got).expect("reads");
        assert_eq!(got.len(), sound * ch);
        for (f, frame) in got.chunks_exact(ch).enumerate() {
            for (c, s) in frame.iter().enumerate() {
                let n = p.first + f as u64;
                let want = sample(n, c);
                assert!(
                    (s - want).abs() < 2e-7,
                    "part {i}, frame {n}, channel {c}: {s} {want}"
                );
            }
        }
        at = p.first + p.frames;
        lengths.push(p.frames);
    }
    assert_eq!(at, frames, "all of the take");
    (lengths, twice)
}

/// Goes wrong `times` times at frame `at`, and spoils what the drive had not confirmed.
fn breaks_at(at: u64, times: u32) -> Fault {
    let left = AtomicU64::new(u64::from(times));
    Arc::new(move |step| {
        let Step::Write {
            file,
            at: now,
            safe,
        } = step
        else {
            return Ok(());
        };
        if now < at || left.load(Ordering::SeqCst) == 0 {
            return Ok(());
        }
        left.fetch_sub(1, Ordering::SeqCst);
        spoil(file, safe);
        Err(Error::other("bad block"))
    })
}

/// What the system took and the drive did not is garbage now.
fn spoil(file: &Path, safe: u64) {
    use std::io::{Seek, SeekFrom, Write};
    let meta = rr_bwf::reader::read_metadata_for_recovery(file).expect("header");
    let from = meta.data_payload_offset + safe * u64::from(meta.format.block_align());
    let len = std::fs::metadata(file).expect("size").len();
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open(file)
        .expect("open");
    f.seek(SeekFrom::Start(from)).expect("seek");
    f.write_all(&vec![0x55; len.saturating_sub(from) as usize])
        .expect("spoil");
}

#[test]
fn after_an_error_the_take_goes_on_in_a_second_file_without_a_hole() {
    let dir = temp("one");
    let mut r = rig(&dir, &PLAIN, Some(breaks_at(2 * 48_000 + 24_000, 1)));
    r.live(4_000);
    let t = r.drive.status.trouble().expect("told");
    assert_eq!(t.goes_on_in.as_deref(), Some("1_T01_PART2.WAV"));
    assert!(t.why.contains("bad block"), "{t:?}");
    let parts = r.stop_and_wait();
    assert_eq!((parts.len(), r.drive.status.error()), (2, None));
    let (_, twice) = check(&parts, 2, PLAIN.start, 4 * 48_000);
    assert!((1..=2 * 48_000).contains(&twice), "{twice}");
    assert!(
        parts[1].first > 24_000,
        "the first second was safe: {parts:?}"
    );
    assert_eq!(r.drive.status.written(), 4 * 48_000);
    assert_eq!(r.drive.status.waiting(), 0);

    // Each file is right by itself.
    let [a, b] = [&parts[0], &parts[1]].map(|p| read_metadata(&p.path).expect("meta"));
    let (x, y) = (a.ixml.expect("ixml"), b.ixml.expect("ixml"));
    assert_eq!((&x.scene, &x.take), (&y.scene, &y.take));
    assert!(y.file_uid.starts_with(&format!("{}-PART2-", x.file_uid)));
    let b = b.bext.expect("bext");
    assert!(
        b.description.contains("1_T01_PART2.WAV"),
        "{}",
        b.description
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_take_without_an_error_is_byte_for_byte_what_the_writer_makes() {
    let dir = temp("same");
    let mut r = rig(&dir, &PLAIN, None);
    let config = |r: &Rig| {
        let meta = read_metadata(&r.drive.path).expect("meta");
        let mut c = WriterConfig::new(meta.format, meta.bext.expect("bext"), meta.ixml.expect("x"));
        c.bext.time_reference = 0;
        c
    };
    wait("open", || r.drive.path.is_file());
    let mut plain = PolyBwfWriter::create(dir.join("plain.wav"), config(&r)).expect("plain");
    plain.set_start(PLAIN.start, 0).expect("start");
    r.live(2_500);
    plain
        .write_interleaved_f32(&block(0, 120_000, 2))
        .expect("write");
    plain.finalize().expect("closes");
    let parts = r.stop_and_wait();
    assert_eq!(parts.len(), 1);
    assert!(r.drive.status.trouble().is_none());
    let (a, b) = (
        std::fs::read(&parts[0].path),
        std::fs::read(dir.join("plain.wav")),
    );
    assert!(a.expect("take") == b.expect("plain"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_channel_at_96_khz_and_many_channels_have_no_hole_either() {
    for (ch, rate) in [(1, 96_000), (64, 48_000)] {
        let dir = temp(&format!("ch{ch}"));
        let setup = Setup { ch, rate, ..PLAIN };
        let mut r = rig(&dir, &setup, Some(breaks_at(60_000, 1)));
        // 1.3 s in blocks of an odd size.
        for _ in 0..180 {
            r.push_frames(701);
            std::thread::sleep(Duration::from_millis(8));
        }
        let frames = r.pushed;
        let parts = r.stop_and_wait();
        assert_eq!(parts.len(), 2, "{ch} channels");
        check(&parts, ch, setup.start, frames);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The drive takes everything and says at the very end that it could not keep it.
#[test]
fn an_error_when_the_file_is_closed_saves_the_end_again() {
    let dir = temp("close");
    let once = AtomicU64::new(0);
    let fault: Fault = Arc::new(move |step| match step {
        Step::Close(file) if once.fetch_add(1, Ordering::SeqCst) == 0 => {
            spoil(file, 0); // nothing was confirmed in half a second
            Err(Error::other("lost"))
        }
        _ => Ok(()),
    });
    let mut r = rig(&dir, &PLAIN, Some(fault));
    r.live(500);
    let parts = r.stop_and_wait();
    assert_eq!((parts.len(), parts[1].first), (2, 0));
    check(&parts[1..], 2, PLAIN.start, 24_000);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failure_right_at_the_start_leaves_the_whole_take_in_one_further_file() {
    let dir = temp("start");
    let setup = Setup {
        pre_roll: Some(24_000),
        ..PLAIN
    };
    let mut r = rig(&dir, &setup, Some(breaks_at(0, 1)));
    r.live(1_000);
    let parts = r.stop_and_wait();
    assert_eq!((parts[0].frames, parts[1].first), (0, 0));
    check(&parts[1..], 2, setup.start, 48_000);
    let cues = read_metadata(&parts[1].path)
        .expect("meta")
        .cues
        .expect("REC is in it");
    assert_eq!(cues.points[0].sample_offset, 24_000);
    let _ = std::fs::remove_dir_all(&dir);
}

/// REC START belongs to the file REC was pressed in. The date goes on past midnight.
#[test]
fn marker_time_and_date_of_a_further_file_are_its_own() {
    let dir = temp("midnight");
    let day = 48_000 * 86_400;
    let setup = Setup {
        start: day - 30_000,
        pre_roll: Some(24_000),
        ..PLAIN
    };
    let mut r = rig(&dir, &setup, Some(breaks_at(3 * 48_000, 1)));
    r.live(3_500);
    let parts = r.stop_and_wait();
    assert!(parts[1].first > 48_000, "{parts:?}");
    check(&parts, 2, setup.start, 168_000);
    let meta = |i: usize| read_metadata(&parts[i].path).expect("meta");
    assert!(meta(0).cues.is_some());
    assert!(meta(1).cues.is_none_or(|c| c.points.is_empty()));
    let b = meta(1).bext.expect("bext");
    assert!(b.time_reference < 3 * 48_000, "after midnight");
    let secs = parts[1].first / 48_000;
    assert!(secs >= 2, "{secs}");
    let time = format!("00:00:{:02}", secs - 2);
    assert_eq!(
        (b.origination_date.as_str(), b.origination_time),
        ("2027-01-01", time.clone())
    );
    assert!(
        b.coding_history.contains(&format!("2027-01-01,{time}")),
        "{}",
        b.coding_history
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_full_drive_gets_no_further_file() {
    let dir = temp("full");
    let fault: Fault = Arc::new(|step| match step {
        Step::Write { at, .. } if at >= 24_000 => Err(ErrorKind::StorageFull.into()),
        _ => Ok(()),
    });
    let mut r = rig(&dir, &PLAIN, Some(fault));
    r.live(700);
    wait("given up", || r.drive.status.error().is_some());
    assert!(!r.push(), "nobody records any more");
    let parts = r.stop_and_wait();
    assert_eq!((parts.len(), parts[0].frames), (1, 24_000));
    assert!(r.drive.status.trouble().is_none());
    assert_eq!(std::fs::read_dir(&dir).expect("folder").count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn several_errors_make_a_few_files_and_not_endlessly_many() {
    let dir = temp("several");
    // Not at once: each file lasts a while longer than the last one.
    let mut r = rig(&dir, &PLAIN, Some(breaks_at(48_000, 1)));
    r.live(1_500);
    wait("goes on", || !r.drive.status.is_trying());
    let parts = r.stop_and_wait();
    check(&parts, 2, PLAIN.start, 72_000);
    let _ = std::fs::remove_dir_all(&dir);

    // Again and again at once: two further files and no more.
    let dir = temp("again");
    let mut r = rig(&dir, &PLAIN, Some(breaks_at(24_000, u32::MAX)));
    r.live(1_000);
    wait("given up", || r.drive.status.error().is_some());
    let parts = r.stop_and_wait();
    assert!(parts.len() <= 3, "{parts:?}");
    assert!(std::fs::read_dir(&dir).expect("folder").count() <= 3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Three errors at three places, each a while after the last file was opened.
#[test]
fn three_errors_in_one_take() {
    let dir = temp("three");
    let places = Mutex::new(vec![30_000u64, 6 * 48_000, 12 * 48_000]);
    let fault: Fault = Arc::new(move |step| {
        let Step::Write { file, at, safe } = step else {
            return Ok(());
        };
        let mut left = places.lock().expect("places");
        if left.first().is_none_or(|p| at < *p) {
            return Ok(());
        }
        left.remove(0);
        spoil(file, safe);
        Err(Error::other("bad block"))
    });
    let mut r = rig(&dir, &PLAIN, Some(fault));
    r.live(13_000);
    let parts = r.stop_and_wait();
    assert_eq!(parts.len(), 4, "{parts:?}");
    check(&parts, 2, PLAIN.start, 13 * 48_000);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A drive that fails and comes back `ready` after that.
fn comes_back(at: u64, ready: Duration) -> Fault {
    let since: Mutex<Option<Instant>> = Mutex::new(None);
    Arc::new(move |step| {
        let mut since = since.lock().expect("since");
        let gone = since.is_some_and(|s| s.elapsed() < ready);
        match step {
            Step::Write { at: now, .. } if now >= at && since.is_none() => {
                *since = Some(Instant::now());
                Err(Error::other("unplugged"))
            }
            _ if gone => Err(Error::other("still away")),
            _ => Ok(()),
        }
    })
}

#[test]
fn stop_while_it_tries_still_saves_what_waits() {
    let dir = temp("stop");
    let mut r = rig(
        &dir,
        &PLAIN,
        Some(comes_back(24_000, Duration::from_millis(2_500))),
    );
    r.live(1_500);
    assert!(r.drive.status.is_trying());
    let total = r.drive.status.written() + r.drive.status.waiting();
    assert_eq!(total, 72_000, "every frame is counted");
    let parts = r.stop_and_wait();
    assert_eq!(parts.len(), 2);
    // The first one could not even be closed when the drive went.
    check(&parts, 2, PLAIN.start, 72_000);
    let _ = std::fs::remove_dir_all(&dir);
}

/// With no other drive, too: after the time that fits in memory it is over, and the memory free.
#[test]
fn a_drive_that_does_not_come_back_is_given_up_when_the_memory_is_full() {
    let dir = temp("gone");
    let mut r = rig(
        &dir,
        &PLAIN,
        Some(comes_back(24_000, Duration::from_secs(3_600))),
    );
    r.live(600);
    wait("trying", || r.drive.status.is_trying());
    let mut secs = 0;
    while r.push_frames(RATE) {
        secs += 1;
        assert!(secs < 70);
    }
    assert!((57..=60).contains(&secs), "{secs} s");
    let e = r.drive.status.error().expect("told");
    assert!(e.contains("did not come back in time"), "{e}");
    let parts = r.stop_and_wait();
    assert_eq!(parts.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The folder is a link here, so that another disk can take its place without being root.
#[cfg(target_os = "linux")]
#[test]
fn never_onto_another_drive_that_is_now_at_the_same_path() {
    use std::os::unix::fs::symlink;
    let real = temp("volume");
    let is_other = |d: &&&str| volume_of(Path::new(d)) != volume_of(&real);
    let Some(disk) = ["/dev/shm", "/var/tmp"].iter().find(is_other) else {
        panic!("one disk is all there is");
    };
    let other = Path::new(disk).join(format!("rr-parts-other-{}", std::process::id()));
    std::fs::create_dir_all(&other).expect("mkdir");
    let link = real.with_extension("mount");
    let _ = std::fs::remove_file(&link);
    symlink(&real, &link).expect("link");
    let (at, to) = (link.clone(), other.clone());
    let once = AtomicU64::new(0);
    let fault: Fault = Arc::new(move |step| match step {
        Step::Write { at: 24_000.., .. } if once.fetch_add(1, Ordering::SeqCst) == 0 => {
            std::fs::remove_file(&at).expect("unplug");
            symlink(&to, &at).expect("another one");
            Err(Error::other("unplugged"))
        }
        _ => Ok(()),
    });
    let mut r = rig(&link, &PLAIN, Some(fault));
    r.live(2_500);
    assert!(r.drive.status.is_trying());
    assert_eq!(std::fs::read_dir(&other).expect("folder").count(), 0);
    // The right one is back.
    std::fs::remove_file(&link).expect("unplug");
    symlink(&real, &link).expect("the right one");
    wait("goes on", || !r.drive.status.is_trying());
    let frames = r.pushed;
    let parts = r.stop_and_wait();
    check(&parts, 2, PLAIN.start, frames);
    assert_eq!(std::fs::read_dir(&other).expect("folder").count(), 0);
    for d in [&real, &other] {
        let _ = std::fs::remove_dir_all(d);
    }
    let _ = std::fs::remove_file(&link);
}

/// The same drive under another number (plugged in again): the take's first file proves it.
#[test]
fn a_drive_with_a_new_number_is_known_by_the_take_on_it() {
    let dir = temp("number");
    let r = rig(&dir, &PLAIN, None);
    wait("open", || !r.drive.status.parts().is_empty());
    let config = |uid: &str| {
        let meta = read_metadata_for_recovery(&r.drive.path).expect("meta");
        let mut ixml = meta.ixml.expect("ixml");
        if !uid.is_empty() {
            ixml.file_uid = uid.into();
        }
        WriterConfig::new(meta.format, meta.bext.expect("bext"), ixml)
    };
    let known = [config(""), config("another-take")];
    let home = |uid: &str| Home {
        folder: dir.clone(),
        config: known[usize::from(!uid.is_empty())].clone(),
        map: ChannelMap::new(2, &[0, 1], false),
        day: 1,
        fault: None,
    };
    let is_home = |home: &Home, volume: Option<u64>| {
        let take = Take {
            home,
            status: &r.drive.status,
            file: None,
            stem: String::new(),
            volume,
            first: 0,
            taken: 0,
            done: 0,
            kept: VecDeque::new(),
            start: None,
            opened: Instant::now(),
            left: 1,
            mapped: Vec::new(),
            quiet: Vec::new(),
        };
        take.is_home().is_ok()
    };
    let number = volume_of(&dir);
    assert!(is_home(&home(""), number) && is_home(&home(""), number.map(|n| n + 1)));
    assert!(!is_home(&home("another-take"), number.map(|n| n + 1)));
    // The next stick got the number of the last one, but the take is not on it.
    std::fs::remove_file(&r.drive.path).expect("another stick");
    assert!(!is_home(&home(""), number));
    drop(r);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Somebody else's file has the name. It stays, and the part takes the next one.
#[test]
fn a_further_file_never_replaces_another_one() {
    let dir = temp("theirs");
    let theirs = dir.join("1_T01_PART2.WAV");
    std::fs::write(&theirs, b"theirs").expect("write");
    let mut r = rig(&dir, &PLAIN, Some(breaks_at(24_000, 1)));
    r.live(1_000);
    let parts = r.stop_and_wait();
    assert!(parts[1].path.ends_with("1_T01_PART2_01.WAV"), "{parts:?}");
    check(&parts, 2, PLAIN.start, 48_000);
    assert_eq!(std::fs::read(&theirs).expect("read"), b"theirs");
    let _ = std::fs::remove_dir_all(&dir);
}

/// For a real drive that is made to fail from outside: `RR_FAULTY_DRIVE` is its folder. The file
/// `break` in the folder `RR_FAULTY_SIGNS` asks for the fault, `mend` for its end, and `broken`
/// and `mended` answer.
#[test]
#[ignore = "needs a drive that can be made to fail"]
fn a_real_drive_that_fails_and_comes_back() {
    let var = |n: &str| PathBuf::from(std::env::var(n).expect(n));
    let (dir, signs) = (var("RR_FAULTY_DRIVE").join("roll"), var("RR_FAULTY_SIGNS"));
    let ask = |r: &mut Rig, what: &str, done: &str| {
        std::fs::write(signs.join(what), b"").expect("sign");
        while !signs.join(done).exists() {
            r.live(50);
        }
    };
    let mut r = rig(&dir, &PLAIN, None);
    r.live(3_300);
    ask(&mut r, "break", "broken");
    let began = Instant::now();
    while !r.drive.status.is_trying() {
        assert!(began.elapsed() < Duration::from_secs(20), "no error came");
        r.live(50);
    }
    println!(
        "told after {:?}: {:?}",
        began.elapsed(),
        r.drive.status.trouble()
    );
    r.live(2_000);
    ask(&mut r, "mend", "mended");
    r.live(4_000);
    let frames = r.pushed;
    let parts = r.stop_and_wait();
    println!("{parts:?} {:?}", r.drive.status.error());
    let (lengths, twice) = check(&parts, 2, PLAIN.start, frames);
    println!("{frames} frames in {lengths:?}, {twice} twice");
}

use super::*;
use crate::takes::drive_writer::Memory;
use crate::takes::recorder_meta::build_bwf_metadata;
use rr_bwf::SampleFormat;
use rr_bwf::WavFormat;
use std::path::Path;

fn params() -> RecordStartParams {
    RecordStartParams {
        project: "P".into(),
        roll: "R1".into(),
        scene: "1".into(),
        take: 1,
        wild_track: false,
        notes: String::new(),
        fps: "25".into(),
        sample_rate: 48_000,
        bit_depth: 24,
        input_channels: 2,
        armed_tracks: vec![
            (1, "A".into(), "ISO".into(), 0),
            (2, "B".into(), "ISO".into(), 1),
        ],
        utc_offset_secs: 0,
        pre_roll_secs: 0,
        user_bits: "12 22 26 00".into(),
    }
}

/// A recorder with a main and a backup folder of its own.
fn recorder(name: &str) -> (DiskRecorder, PathBuf) {
    let base = std::env::temp_dir().join(format!("rr-rec-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("mkdir");
    let mut rec = DiskRecorder::new();
    rec.primary_dir = base.join("main");
    rec.backup_dir = Some(base.join("backup"));
    (rec, base)
}

/// A folder that cannot be used: a regular file is in its place.
fn broken(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::write(dir, b"x").expect("write");
}

fn roll(rec: &mut DiskRecorder, blocks: usize) {
    let feed = rec.start(params()).expect("rolls");
    rec.set_start(4_800_000, 0);
    rec.keep_feed(feed);
    for _ in 0..blocks {
        rec.try_push_frames(vec![0.1; 2 * 4_800]);
    }
}

fn stop(rec: &mut DiskRecorder) -> RecordedTakeSummary {
    rec.stop().expect("stops").expect("summary")
}

#[test]
fn both_copies_are_the_same_file_under_the_same_name() {
    let (mut rec, base) = recorder("same");
    // Yesterday's take is still on the backup drive (in lower case, as some systems do).
    std::fs::create_dir_all(base.join("backup/R1")).expect("mkdir");
    std::fs::write(base.join("backup/R1/1_t01.wav"), b"old").expect("old");
    roll(&mut rec, 3);
    let s = stop(&mut rec);
    assert_eq!(s.filename, "1_T01_01.WAV");
    let copy = s.backup_path.expect("backup");
    assert!(copy.ends_with("1_T01_01.WAV"), "{copy}");
    let whole = std::fs::read(&s.file_path).expect("main");
    assert!(whole == std::fs::read(copy).expect("backup"));
    assert!(s.verified && !s.backup_failed && s.note.is_none());
    assert_eq!(s.frames_written, 3 * 4_800);
    let old = std::fs::read(base.join("backup/R1/1_t01.wav")).expect("old");
    assert_eq!(old, b"old", "never overwritten");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_broken_backup_is_reported_and_the_take_rolls() {
    let (mut rec, base) = recorder("nobackup");
    broken(&base.join("backup"));
    roll(&mut rec, 1);
    let e = rec.active_status().and_then(|s| s.backup_error());
    assert!(e.is_some_and(|e| e.contains("goes on on the main drive")));
    let s = stop(&mut rec);
    assert!(s.verified && s.backup_failed && s.backup_path.is_none());
    assert_eq!(s.frames_written, 4_800);
    let meta = rr_bwf::read_metadata(&s.file_path).expect("meta");
    assert_eq!(meta.bext.map(|b| b.time_reference), Some(4_800_000));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_broken_main_drive_does_not_stop_the_take() {
    let (mut rec, base) = recorder("nomain");
    broken(&base.join("main"));
    roll(&mut rec, 2);
    assert!(!rec.main_is_open());
    let e = rec.active_status().and_then(|s| s.primary_error());
    assert!(e.is_some_and(|e| e.contains("goes on on the backup drive")));
    let s = stop(&mut rec);
    assert!(Path::new(&s.file_path).starts_with(base.join("backup")));
    assert_eq!(
        (s.verified, s.backup_failed, s.frames_written),
        (true, true, 9_600)
    );
    assert!(s
        .note
        .is_some_and(|n| n.contains("this is the backup copy")));

    broken(&base.join("backup"));
    let e = rec.start(params()).err().expect("nowhere to record");
    assert!(
        e.contains("Cannot record") && e.contains("Backup drive"),
        "{e}"
    );
    assert!(!rec.is_active());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_main_drive_that_dies_mid_take_leaves_the_backup_as_the_take() {
    let (mut rec, base) = recorder("dies");
    roll(&mut rec, 5);
    let status = rec.active_status().expect("rolling");
    status.main.fail("unplugged".into());
    for _ in 0..5 {
        rec.try_push_frames(vec![0.1; 2 * 4_800]);
    }
    let s = stop(&mut rec);
    assert!(Path::new(&s.file_path).starts_with(base.join("backup")));
    assert_eq!(s.frames_written, 10 * 4_800);
    assert!(s.primary_error.is_some_and(|e| e.contains("unplugged")));
    let _ = std::fs::remove_dir_all(&base);
}

/// Swap one drive of the rolling take for one that hangs.
fn hang(rec: &mut DiskRecorder, main: bool) -> Memory {
    let a = rec.active.as_mut().expect("rolling");
    let slot = if main { &mut a.main } else { &mut a.backup };
    let (d, memory) = DriveWriter::hung(slot.as_ref().expect("open").path.clone(), 2);
    let status = Arc::clone(&d.status);
    *slot = Some(d);
    let old = &a.status;
    a.status = Arc::new(RecorderStatus {
        main: if main {
            Arc::clone(&status)
        } else {
            Arc::clone(&old.main)
        },
        backup: if main {
            old.backup.clone()
        } else {
            Some(status)
        },
    });
    a.feed = Some(TakeFeed::new(a.main.iter().chain(&a.backup), 48_000));
    memory
}

#[test]
fn stop_does_not_wait_for_a_backup_that_hangs() {
    let (mut rec, base) = recorder("hangs");
    roll(&mut rec, 0);
    let memory = hang(&mut rec, false);
    for _ in 0..60 {
        rec.try_push_frames(vec![0.1; 2 * 4_800]);
    }
    let status = rec.active_status().expect("rolling");
    while status.main.waiting() > 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        rec.behind().is_none(),
        "not while the pre-roll is on its way"
    );
    let long_ago = Instant::now()
        .checked_sub(Duration::from_secs(9))
        .expect("up a while");
    rec.active.as_mut().expect("rolling").started = long_ago;
    let (severity, msg) = rec.behind().expect("warned");
    assert!(
        severity == "WARNING" && msg.contains("BACKUP") && msg.contains("6 s"),
        "{msg}"
    );

    let began = Instant::now();
    let s = stop(&mut rec);
    assert!(began.elapsed() < Duration::from_secs(3));
    assert!(s.verified && !s.backup_failed, "it may still finish");
    assert_eq!(s.frames_written, 60 * 4_800);
    let copy = s.backup_path.expect("on its way");
    assert_eq!(rec.still_writing(&[&copy]).len(), 1);
    assert!(rec.must_stay_open() && rec.behind().is_some());
    drop(memory); // it is done
    assert!(!rec.must_stay_open() && rec.behind().is_none());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn stop_uses_the_backup_if_the_main_drive_hangs() {
    let (mut rec, base) = recorder("mainhangs");
    roll(&mut rec, 0);
    let memory = hang(&mut rec, true);
    for _ in 0..10 {
        rec.try_push_frames(vec![0.1; 2 * 4_800]);
    }
    let s = stop(&mut rec);
    assert!(Path::new(&s.file_path).starts_with(base.join("backup")));
    assert_eq!((s.verified, s.frames_written), (true, 10 * 4_800));
    let (severity, msg) = rec.behind().expect("told to keep it connected");
    assert!(
        severity == "CRITICAL" && msg.starts_with("MAIN DRIVE IS STILL WRITING"),
        "{msg}"
    );
    drop(memory); // it caught up
    assert!(rec.behind().is_none());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn refuses_to_record_with_nothing_armed() {
    let (mut rec, base) = recorder("unarmed");
    let p = RecordStartParams {
        armed_tracks: Vec::new(),
        ..params()
    };
    assert!(rec.start(p).is_err());
    let _ = std::fs::remove_dir_all(&base);
}

/// REC at 00:00:02 with 5 s of pre-roll: the file begins yesterday.
#[test]
fn the_date_in_the_file_is_that_of_its_first_sample() {
    let at = |pre_roll_secs| {
        let p = RecordStartParams {
            pre_roll_secs,
            ..params()
        };
        let wav = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("format");
        let (bext, _) = build_bwf_metadata(&p, 48_000, &wav);
        let t = bext.origination_time;
        let n = |r: std::ops::Range<usize>| t[r].parse::<i64>().expect("digits");
        n(0..2) * 3600 + n(3..5) * 60 + n(6..8)
    };
    let (now, before) = (at(0), at(10));
    let earlier = (now - before).rem_euclid(86_400);
    assert!((9..=10).contains(&earlier), "{earlier} s");
}

/// Both writers would write into one file, and it would be called a checked backup.
#[test]
fn the_backup_cannot_be_the_recording_folder() {
    let (mut rec, base) = recorder("twice");
    let before = rec.storage_paths();
    let one = base.join("one");
    let again = base.join("one").join("..").join("one");
    let name = |p: &Path| p.display().to_string();
    let r = rec.set_storage_paths(name(&one), Some(name(&again)));
    assert!(r.is_err());
    assert_eq!(rec.storage_paths().primary_dir, before.primary_dir);
    let inside = rec.set_storage_paths(name(&one), Some(name(&one.join("backup"))));
    assert!(inside.is_ok(), "a folder inside it is another folder");
    let _ = std::fs::remove_dir_all(&base);
}

/// Where the marker of a file is, and what it says.
fn marker(path: &str) -> Option<(u32, Option<String>)> {
    let cues = rr_bwf::read_metadata(path).expect("meta").cues?;
    let point = cues.points.first()?;
    Some((point.sample_offset, point.label.clone()))
}

#[test]
fn a_marker_shows_where_rec_was_pressed() {
    let (mut rec, base) = recorder("marker");
    let mut with_pre_roll = params();
    with_pre_roll.pre_roll_secs = 5;
    let feed = rec.start(with_pre_roll).expect("rolls");
    // Only 1.5 s were there, and a bit: the marker follows the sound, not the setting.
    rec.set_start(4_800_000, 72_013);
    rec.keep_feed(feed);
    for _ in 0..20 {
        rec.try_push_frames(vec![0.1; 2 * 4_800]);
    }
    let s = stop(&mut rec);
    let there = Some((72_013, Some("REC START".to_owned())));
    assert_eq!(marker(&s.file_path), there);
    assert_eq!(marker(&s.backup_path.expect("backup")), there);
    let meta = rr_bwf::read_metadata(&s.file_path).expect("meta");
    assert_eq!(meta.bext.map(|b| b.time_reference), Some(4_800_000));
    assert_eq!(s.frames_written, 20 * 4_800);

    // Without a pre-roll REC is where the file begins: no marker.
    roll(&mut rec, 1);
    let s = stop(&mut rec);
    assert_eq!(marker(&s.file_path), None);
    let _ = std::fs::remove_dir_all(&base);
}

/// The lists of names say nothing, as if every name on the drives were written another way.
fn blind<T>(f: impl FnOnce() -> T) -> T {
    crate::takes::drive_writer::BLIND.set(true);
    let r = f();
    crate::takes::drive_writer::BLIND.set(false);
    r
}

#[test]
fn a_take_never_replaces_a_file_and_both_copies_keep_one_name() {
    let (mut rec, base) = recorder("fooled");
    // The first name is taken on the backup, the next one on the main drive.
    let theirs = [
        base.join("backup/R1/1_T01.WAV"),
        base.join("main/R1/1_T01_01.WAV"),
    ];
    for f in &theirs {
        std::fs::create_dir_all(f.parent().expect("folder")).expect("mkdir");
        std::fs::write(f, b"old").expect("old");
    }
    blind(|| roll(&mut rec, 3));
    let s = stop(&mut rec);
    assert_eq!(s.filename, "1_T01_02.WAV");
    let copy = s.backup_path.expect("backup");
    let whole = std::fs::read(&s.file_path).expect("main");
    assert!(whole == std::fs::read(&copy).expect("backup"));
    assert!(s.verified && copy.ends_with("1_T01_02.WAV"), "{copy}");
    for f in &theirs {
        assert_eq!(std::fs::read(f).expect("old"), b"old", "{}", f.display());
    }
    for drive in ["main/R1", "backup/R1"] {
        let files = std::fs::read_dir(base.join(drive)).expect("folder").count();
        assert_eq!(files, 2, "{drive}: theirs and the take, nothing else");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// One drive has every name there is: the take rolls on the other one.
#[test]
fn a_drive_with_no_free_name_is_left_out() {
    let (mut rec, base) = recorder("full-of-names");
    let folder = base.join("backup/R1");
    std::fs::create_dir_all(&folder).expect("mkdir");
    std::fs::write(folder.join("1_T01.WAV"), b"old").expect("old");
    for n in 1..NAMES_TO_TRY {
        std::fs::write(folder.join(format!("1_T01_{n:02}.WAV")), b"old").expect("old");
    }
    blind(|| roll(&mut rec, 1));
    let s = stop(&mut rec);
    assert!(s.verified && s.backup_failed && s.backup_error.is_some());
    assert_eq!(s.frames_written, 4_800);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn no_thread_for_the_drives_refuses_rec_and_nothing_worse() {
    let (mut rec, base) = recorder("nothreads");
    crate::system::fast_thread::NO_ROOM.set(true);
    let r = rec.start(params());
    crate::system::fast_thread::NO_ROOM.set(false);
    let e = r.err().expect("refused");
    assert!(e.contains("another thread"), "{e}");
    assert!(!rec.is_active());
    roll(&mut rec, 1);
    assert!(stop(&mut rec).verified, "the next one rolls");
    let _ = std::fs::remove_dir_all(&base);
}

/// Drives whose path has `drive` in it fail once at frame `at` of the take, and are `away` for
/// a while after that.
fn failing(faults: &'static [(&'static str, u64, std::io::ErrorKind, u64)]) -> impl Drop {
    use crate::takes::drive_writer::{Step, FAULT};
    let since: Vec<_> = faults
        .iter()
        .map(|_| std::sync::Mutex::new(None::<Instant>))
        .collect();
    let fault = move |step: Step| {
        let (path, now) = match step {
            Step::Write { file, at, .. } => (file, Some(at)),
            Step::Open(file) | Step::Close(file) => (file, None),
        };
        let path = path.to_string_lossy().into_owned();
        for ((drive, at, kind, away_ms), since) in faults.iter().zip(&since) {
            if !path.contains(drive) {
                continue;
            }
            let mut since = since.lock().expect("since");
            let begins = since.is_none() && now.is_some_and(|n| n >= *at);
            let away = since.is_some_and(|s| s.elapsed() < Duration::from_millis(*away_ms));
            if begins {
                *since = Some(Instant::now());
            }
            if begins || away {
                return Err(std::io::Error::new(*kind, "bad block"));
            }
        }
        Ok(())
    };
    FAULT.set(Some(Arc::new(fault)));
    struct Off;
    impl Drop for Off {
        fn drop(&mut self) {
            crate::takes::drive_writer::FAULT.set(None);
        }
    }
    Off
}

const BAD: std::io::ErrorKind = std::io::ErrorKind::Other;

fn wait_for(what: &str, mut is: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is() {
        assert!(began.elapsed() < Duration::from_secs(20), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_whole_backup_is_the_take_when_the_main_drive_had_an_error() {
    let (mut rec, base) = recorder("split-main");
    let _off = failing(&[("/main/", 48_000, BAD, 0)]);
    roll(&mut rec, 30);
    let status = rec.active_status().expect("rolling");
    wait_for("told", || {
        status.primary_error().is_some_and(|e| e.contains("_PART2"))
    });
    assert!(status.backup_error().is_none());
    let s = stop(&mut rec);
    assert!(Path::new(&s.file_path).starts_with(base.join("backup")));
    assert!(s.verified && s.backup_failed && s.parts.is_empty() && s.backup_path.is_none());
    assert_eq!(
        (s.filename.as_str(), s.frames_written),
        ("1_T01.WAV", 144_000)
    );
    let note = s.note.expect("told");
    assert!(note.contains("this is the backup copy"), "{note}");
    assert!(
        note.contains("main drive has it as 1_T01.WAV, 1_T01_PART2.WAV"),
        "{note}"
    );
    let there = |n: &str| base.join("main/R1").join(n).is_file();
    assert!(there("1_T01.WAV") && there("1_T01_PART2.WAV"), "both stay");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_backup_in_two_files_does_not_change_the_take_on_the_main_drive() {
    let (mut rec, base) = recorder("split-backup");
    let _off = failing(&[("/backup/", 48_000, BAD, 0)]);
    roll(&mut rec, 30);
    let status = rec.active_status().expect("rolling");
    wait_for("told", || status.backup_error().is_some());
    assert!(status.primary_error().is_none());
    let s = stop(&mut rec);
    assert!(Path::new(&s.file_path).starts_with(base.join("main")));
    assert!(s.verified && s.backup_failed && s.parts.is_empty() && s.backup_path.is_none());
    assert_eq!(s.duration_secs, 3.0);
    let note = s.note.expect("told");
    assert!(
        note.contains("backup drive has it as 1_T01.WAV, 1_T01_PART2.WAV"),
        "{note}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// Nobody has it in one file: the parts of the drive with the most sound, the main one if equal.
#[test]
fn errors_on_both_drives_at_different_times_lose_nothing() {
    let (mut rec, base) = recorder("both");
    let off = failing(&[("/main/", 48_000, BAD, 0), ("/backup/", 96_000, BAD, 0)]);
    roll(&mut rec, 30);
    let status = rec.active_status().expect("rolling");
    wait_for("told", || {
        status.primary_error().is_some() && status.backup_error().is_some()
    });
    let s = stop(&mut rec);
    assert_eq!(
        (s.parts.len(), s.frames_written),
        (2, 144_000),
        "{:?}",
        s.parts
    );
    assert!(s
        .parts
        .iter()
        .all(|p| p.whole && p.path.starts_with(base.join("main"))));
    assert!(
        s.backup_failed
            && s.note
                .is_some_and(|n| n.contains("the backup drive has it as"))
    );
    drop(off);

    // The main drive is full after a second: the backup has more, in two files.
    const FULL: std::io::ErrorKind = std::io::ErrorKind::StorageFull;
    let _off = failing(&[
        ("/main/", 48_000, FULL, 60_000),
        ("/backup/", 96_000, BAD, 0),
    ]);
    roll(&mut rec, 30);
    let status = rec.active_status().expect("rolling");
    wait_for("told", || {
        status.primary_error().is_some() && status.backup_error().is_some()
    });
    let s = stop(&mut rec);
    assert_eq!(
        (s.parts.len(), s.frames_written),
        (2, 144_000),
        "{:?}",
        s.parts
    );
    assert!(s
        .parts
        .iter()
        .all(|p| p.whole && p.path.starts_with(base.join("backup"))));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn stop_does_not_wait_for_a_drive_that_is_still_trying() {
    let (mut rec, base) = recorder("trying");
    rec.backup_dir = None;
    let _off = failing(&[("/main/", 48_000, BAD, 7_000)]);
    roll(&mut rec, 30);
    let status = rec.active_status().expect("rolling");
    wait_for("told", || {
        status.primary_error().is_some_and(|e| e.contains("Trying"))
    });
    let began = Instant::now();
    let s = stop(&mut rec);
    assert!(began.elapsed() < STOP_PATIENCE + Duration::from_secs(1));
    assert!(!s.verified && s.parts.is_empty());
    assert_eq!((s.duration_secs, s.frames_written), (1.0, 144_000));
    assert!(s.note.is_some_and(|n| n.contains("NOT ON THE DRIVE YET")));
    let (severity, text) = rec.behind().expect("told");
    assert!(
        severity == "CRITICAL" && text.contains("ARE NOT ON IT YET"),
        "{text}"
    );
    assert!(rec.must_stay_open());
    let drive = rec.still_writing(&[&s.file_path]).pop().expect("known");
    assert!(drive.wait_closed(Duration::from_secs(20)));
    assert_eq!(
        (drive.parts().len(), drive.written(), drive.error()),
        (2, 144_000, None)
    );
    assert!(!rec.must_stay_open() && rec.behind().is_none());
    // The screen asks before the take list does.
    assert_eq!(rec.still_writing(&[&s.file_path]).len(), 1);
    let _ = std::fs::remove_dir_all(&base);
}

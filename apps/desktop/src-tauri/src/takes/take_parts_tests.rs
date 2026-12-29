use super::*;
use crate::cart::engine_bridge::BANNER_REC_FAIL;
use crate::takes::drive_writer::{Step, FAULT};
use crate::takes::take_journal::{BANNER_TAKE_RECOVERED, CUT_OFF, JOURNAL_FILE};
use crate::takes::take_verify::spawn_take_verification;

use std::fs;
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rr-take-parts-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).expect("mkdir");
    d
}

/// The drive with `drive` in its path fails at 1 s, and is away for `ms` after that.
fn fails(drive: &str, ms: u64) {
    let since = Mutex::new(None::<Instant>);
    let drive = drive.to_owned();
    FAULT.set(Some(Arc::new(move |step| {
        let (path, now) = match step {
            Step::Write { file, at, .. } => (file, at),
            Step::Open(file) | Step::Close(file) => (file, 0),
        };
        if !path.to_string_lossy().contains(&drive) {
            return Ok(());
        }
        let mut since = since.lock().expect("since");
        let away = since.is_some_and(|s| s.elapsed() < Duration::from_millis(ms));
        if since.is_none() && now >= 48_000 {
            *since = Some(Instant::now());
        } else if !away {
            return Ok(());
        }
        Err(std::io::Error::other("bad block"))
    })));
}

fn wait(what: &str, mut is: impl FnMut() -> bool) {
    let began = Instant::now();
    while !is() {
        assert!(began.elapsed() < Duration::from_secs(25), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A take of 3 s that is still rolling, all of it handed to the drives.
fn rolling(dir: &Path, backup: Option<&Path>) -> DesktopEngine {
    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    let text = |p: &Path| p.display().to_string();
    e.set_storage_paths(text(dir), backup.map(text))
        .expect("folders");
    (e.state.scene, e.state.take, e.state.notes) = ("12A".into(), 3, "plane".into());
    e.start_record().expect("rolls");
    FAULT.set(None);
    let armed = e.state.tracks.iter().filter(|t| t.armed && !t.ltc_channel);
    let tracks = armed.count();
    for _ in 0..30 {
        e.recorder.try_push_frames(vec![0.25; 4_800 * tracks]);
    }
    e
}

fn error(e: &DesktopEngine) -> String {
    let status = e.recorder.active_status().expect("rolling");
    status.primary_error().unwrap_or_default()
}

fn banner(e: &DesktopEngine, code: &str) -> String {
    let b = e.state.banners.iter().find(|b| b.code == code);
    b.map_or(String::new(), |b| format!("{} {}", b.severity, b.message))
}

fn frames(t: &TakeDto) -> u64 {
    let file = t.file_path.as_deref().expect("file");
    read_metadata(file).expect("meta").frame_count
}

#[test]
fn names_of_parts_are_told_from_other_names() {
    assert_eq!(further_name("1_T01", 2, 0), "1_T01_PART2.WAV");
    assert_eq!(further_name("1_T01", 3, 1), "1_T01_PART3_01.WAV");
    for (file, first) in [
        ("1_T01_PART2.WAV", Some("1_T01")),
        ("1_T01_01_PART12_03.wav", Some("1_T01_01")),
        ("1_T01.WAV", None),
        ("1_PART2_T01.WAV", None),
        ("1_T01_PART.WAV", None),
        ("1_T01_PART2_x.WAV", None),
    ] {
        assert_eq!(first_stem(file), first, "{file}");
    }
    assert_eq!(read_uid(&further_uid("a-b", 2, 77), "a-b"), Some((2, 77)));
    assert_eq!(read_uid("a-b", "a-b"), None);
    assert_eq!(
        relabel("PART 1 of 2 (x); plane; car", "PART 1 of 3"),
        "PART 1 of 3; plane; car"
    );
    assert_eq!(
        relabel("PART two; plane", "PART 1 of 2"),
        "PART 1 of 2; PART two; plane"
    );
    assert_eq!(relabel("", "PART 1 of 2"), "PART 1 of 2");
}

#[test]
fn every_part_is_in_the_take_list_and_the_take_number_moves_on_by_one() {
    let dir = temp("list");
    fails("", 0);
    let mut e = rolling(&dir, None);
    wait("goes on", || {
        error(&e).contains("goes on in a further file")
    });
    e.tick_meters();
    let told = banner(&e, BANNER_REC_FAIL);
    assert!(
        told.starts_with("CRITICAL") && told.contains("12A_T03_PART2.WAV"),
        "{told}"
    );
    e.stop_record().expect("stops");
    assert!(
        !banner(&e, BANNER_REC_FAIL).is_empty(),
        "still there after the take"
    );
    assert_eq!((e.state.takes.len(), e.state.take), (2, 4));
    let [two, one] = [0, 1].map(|i| e.state.takes[i].clone());
    for (t, n) in [(&one, 1), (&two, 2)] {
        assert_eq!((t.scene.as_str(), t.take, t.verified), ("12A", 3, true));
        assert!(
            t.notes.starts_with(&format!("PART {n} of 2")),
            "{}",
            t.notes
        );
        assert!(
            t.notes.contains("; plane; MAIN DRIVE FAILED"),
            "{}",
            t.notes
        );
        assert_eq!((t.duration_secs * 48_000.0).round() as u64, frames(t));
        assert!(t.backup_path.is_none() && t.mirror_verified.is_none());
    }
    assert_ne!(one.id, two.id);
    let time = |t: &TakeDto| {
        let meta = read_metadata(t.file_path.as_deref().expect("file")).expect("meta");
        let time = meta.bext.expect("bext").time_reference;
        samples_to_tc_str(time, parse_frame_rate(&e.state.fps), 48_000)
    };
    assert_eq!(
        (time(&one), time(&two)),
        (one.tc_start.clone(), two.tc_start.clone())
    );

    // Read back after STOP: both, although only the newest one is asked for.
    let shared = Arc::new(Mutex::new(e));
    let id = shared.lock().expect("lock").state.takes[0].id.clone();
    spawn_take_verification(Arc::clone(&shared), id);
    let all = |f: fn(&TakeDto) -> bool| shared.lock().expect("lock").state.takes.iter().all(f);
    wait("checked", || all(|t| t.sha256.is_some()));
    // The marker gets into both files.
    let id = {
        let mut g = shared.lock().expect("lock");
        g.mark_false_take().expect("marks");
        assert_eq!(g.state.take, 3, "the number is free again");
        g.state.takes[0].id.clone()
    };
    spawn_take_verification(Arc::clone(&shared), id);
    let marked = |t: &TakeDto| {
        let file = t.file_path.as_deref().expect("file");
        let meta = read_metadata(file).ok().and_then(|m| m.ixml);
        t.false_take && !t.edit_owed && meta.is_some_and(|x| x.false_take && x.note == t.notes)
    };
    wait("marked", || all(marked));

    // The same after a restart.
    drop(shared);
    let again = DesktopEngine::with_folders(Some(&dir.display().to_string()), None);
    let notes: Vec<&str> = again.state.takes.iter().map(|t| &t.notes[..11]).collect();
    assert_eq!(notes, ["PART 2 of 2", "PART 1 of 2"]);
    let _ = fs::remove_dir_all(&dir);
}

/// The drive comes back after STOP: what waited for it is saved, and listed.
#[test]
fn a_part_that_comes_after_stop_is_listed_as_well() {
    let dir = temp("late");
    fails("", 6_500);
    let mut e = rolling(&dir, None);
    wait("trying", || error(&e).contains("Trying"));
    e.stop_record().expect("stops");
    assert_eq!(e.state.takes.len(), 1);
    assert_eq!(e.state.takes[0].duration_secs, 1.0);
    let id = e.state.takes[0].id.clone();
    let shared = Arc::new(Mutex::new(e));
    spawn_take_verification(Arc::clone(&shared), id.clone());
    // The screen asks all the time meanwhile.
    let done = |g: &DesktopEngine| {
        g.state.takes.len() == 2 && g.state.takes.iter().all(|t| t.sha256.is_some())
    };
    wait("listed", || {
        let mut g = shared.lock().expect("lock");
        g.tick_meters();
        done(&g)
    });
    let g = shared.lock().expect("lock");
    let [two, one] = [&g.state.takes[0], &g.state.takes[1]];
    assert_eq!((one.id.as_str(), g.state.take), (id.as_str(), 4));
    assert!(one.notes.starts_with("PART 1 of 2") && two.notes.starts_with("PART 2 of 2"));
    let meta = read_metadata(two.file_path.as_deref().expect("file")).expect("meta");
    let uid = meta.ixml.expect("ixml").file_uid;
    let first: u64 = uid
        .rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .expect("first");
    assert_eq!(first + frames(two), 3 * 48_000, "to the end");
    assert!(first <= frames(one), "no hole");
    let _ = fs::remove_dir_all(&dir);
}

/// The process is gone while a further file is open.
fn crash(dir: &Path, backup: Option<&Path>, drive: &str) -> DesktopEngine {
    fails(drive, 0);
    let mut e = rolling(dir, backup);
    wait("written", || {
        let (main, copy, ..) = e.recorder.active_files().expect("rolling");
        let long = |f: &Path| fs::metadata(f).map_or(0, |m| m.len()) > 6_000;
        let all = [Some(main), copy].into_iter().flatten().all(|f| {
            let f = PathBuf::from(f);
            !f.to_string_lossy().contains(drive) || long(&f.with_file_name("12A_T03_PART2.WAV"))
        });
        all && e
            .recorder
            .active_status()
            .is_some_and(|s| s.frames_written() == 144_000)
    });
    // Both threads have nothing left to do.
    std::thread::sleep(Duration::from_millis(200));
    let mut files = Vec::new();
    for root in std::iter::once(dir).chain(backup) {
        for folder in [root.to_path_buf(), root.join("S001")] {
            let there = fs::read_dir(folder)
                .expect("folder")
                .flatten()
                .map(|f| f.path());
            let kept = |f: &PathBuf| f.extension().is_some_and(|x| x == "WAV" || x == "json");
            files.extend(
                there
                    .filter(kept)
                    .map(|f| (f.clone(), fs::read(f).expect("read"))),
            );
        }
    }
    assert!(files.iter().any(|(f, _)| f.ends_with(JOURNAL_FILE)));
    e.recorder.stop().expect("ends");
    drop(e);
    for (f, bytes) in files {
        fs::write(f, bytes).expect("restore");
    }
    let text = |p: &Path| p.display().to_string();
    DesktopEngine::with_folders(Some(&text(dir)), backup.map(text).as_deref())
}

#[test]
fn a_crash_with_a_further_file_open_loses_neither() {
    let dir = temp("crash");
    // Somebody else's file that is only called the same.
    fs::create_dir_all(dir.join("S001")).expect("mkdir");
    fs::write(dir.join("S001/12A_T03_PART3.WAV"), b"theirs").expect("write");
    let e = crash(&dir, None, "");
    let takes = &e.state.takes;
    assert_eq!((takes.len(), e.state.take), (2, 4), "{:?}", e.state.banners);
    assert!(banner(&e, BANNER_TAKE_RECOVERED).contains("3.0 s saved"));
    for (t, label) in takes.iter().zip(["PART 2 of 2", "PART 1 of 2"]) {
        assert!(
            t.notes.starts_with(label) && t.notes.contains(CUT_OFF),
            "{}",
            t.notes
        );
        assert!(!rr_bwf::needs_recovery(t.file_path.as_deref().expect("file")).expect("ok"));
        assert_eq!((t.duration_secs * 48_000.0).round() as u64, frames(t));
        assert!(t.verified);
    }
    let ids: Vec<&String> = takes.iter().rev().map(|t| &t.id).collect();
    assert_eq!(e.recovered_takes.iter().collect::<Vec<_>>(), ids);
    let theirs = fs::read(dir.join("S001/12A_T03_PART3.WAV")).expect("read");
    assert_eq!(theirs, b"theirs");
    // Only once.
    let again = DesktopEngine::with_folders(Some(&dir.display().to_string()), None);
    assert_eq!(again.state.takes.len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn after_a_crash_a_backup_in_one_piece_is_the_take() {
    let (dir, copy) = (temp("crash-main"), temp("crash-copy"));
    let e = crash(&dir, Some(&copy), "crash-main");
    assert_eq!(e.state.takes.len(), 1, "{:?}", e.state.banners);
    let t = &e.state.takes[0];
    assert!(t
        .file_path
        .as_deref()
        .is_some_and(|f| Path::new(f).starts_with(&copy)));
    assert_eq!((t.duration_secs, t.mirror_verified), (3.0, Some(false)));
    assert!(
        t.notes.contains("12A_T03.WAV, 12A_T03_PART2.WAV"),
        "{}",
        t.notes
    );
    let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&copy));

    // The other way round the main file is.
    let (dir, copy) = (temp("crash-main"), temp("crash-copy"));
    let e = crash(&dir, Some(&copy), "crash-copy");
    assert_eq!(e.state.takes.len(), 1, "{:?}", e.state.banners);
    let t = &e.state.takes[0];
    assert!(t
        .file_path
        .as_deref()
        .is_some_and(|f| Path::new(f).starts_with(&dir)));
    assert_eq!((t.duration_secs, t.mirror_verified), (3.0, Some(false)));
    let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&copy));
}

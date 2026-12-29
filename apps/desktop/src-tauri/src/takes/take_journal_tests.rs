use super::*;

/// An engine recording a virtual take of `secs` seconds into `dir` (and `backup`).
fn rolling(dir: &Path, backup: Option<&Path>, secs: usize) -> DesktopEngine {
    roll_on(DesktopEngine::new(), dir, backup, secs)
}

fn roll_on(mut e: DesktopEngine, dir: &Path, backup: Option<&Path>, secs: usize) -> DesktopEngine {
    e.allow_offline_record = true;
    e.set_storage_paths(
        dir.display().to_string(),
        backup.map(|b| b.display().to_string()),
    )
    .expect("folders");
    e.state.scene = "12A".into();
    e.state.take = 3;
    e.state.notes = "plane overhead".into();
    e.start_record().expect("roll");
    let tracks = e
        .state
        .tracks
        .iter()
        .filter(|t| t.armed && !t.ltc_channel)
        .count();
    for _ in 0..secs * 10 {
        e.recorder.try_push_frames(vec![0.25; 4_800 * tracks]);
    }
    // The backup is written right after the main file, so wait until both hold everything.
    let (main, copy, ..) = e.recorder.active_files().expect("active");
    let want = (secs * 48_000 * tracks * 3) as u64;
    let full = |p: &String| fs::metadata(p).is_ok_and(|m| m.len() > want);
    for _ in 0..500 {
        if full(&main) && copy.as_ref().is_none_or(full) {
            return e;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("writer did not keep up");
}

/// The process is gone: nothing is finalized, nothing is logged, the lock is released.
fn pull_the_plug(dir: &Path, mut e: DesktopEngine) {
    let j = dir.join(JOURNAL_FILE);
    let description = fs::read(&j).expect("description of the rolling take");
    let files: Vec<_> = e
        .recorder
        .active_files()
        .map(|(p, b, ..)| [Some(p), b])
        .into_iter()
        .flatten()
        .flatten()
        .map(|p| (p.clone(), fs::read(&p).expect("wav")))
        .collect();
    // Ending the writer finalizes the WAVs, so put back what was on the drive before.
    e.recorder.stop().expect("writer ends");
    drop(e);
    for (p, bytes) in files {
        fs::write(p, bytes).expect("restore");
    }
    fs::write(j, description).expect("restore");
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rr-journal-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).expect("mkdir");
    d
}

fn reopen(dir: &Path, backup: Option<&Path>) -> DesktopEngine {
    let s = |p: &Path| p.display().to_string();
    DesktopEngine::with_folders(Some(&s(dir)), backup.map(s).as_deref())
}

/// Record Run was saved for the last time while the take still rolled.
#[test]
fn record_run_goes_on_behind_a_take_that_was_cut_off() {
    use crate::timecode::tc_settings::{SavedTc, TcMode, TcSettings};
    let dir = temp("recrun");
    let saved = |secs: u64| TcSettings {
        mode: TcMode::RecRun,
        saved: Some(SavedTc {
            tc_us: secs * 1_000_000,
            unix_us: 0,
            fps: "25".into(),
            from_ltc: false,
        }),
        ..TcSettings::default()
    };
    let mut e = DesktopEngine::new();
    e.state.fps = "25".into();
    e.restore_tc(saved(7_200));
    let e = roll_on(e, &dir, None, 3);
    pull_the_plug(&dir, e);

    let mut e = reopen(&dir, None);
    e.state.fps = "25".into();
    e.restore_tc(saved(7_201));
    assert_eq!(e.state.timecode, "02:00:03:00", "no timecode twice");
    e.restore_tc(saved(7_300));
    assert_eq!(e.state.timecode, "02:01:40:00", "never backwards");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_take_cut_off_by_a_crash_is_repaired_logged_and_marked() {
    let (dir, mirror) = (temp("cut"), temp("cut-mirror"));
    let e = rolling(&dir, Some(&mirror), 3);
    // While it rolls, a second copy of the app must leave the take alone.
    let second = reopen(&dir, None);
    assert!(second.state.takes.is_empty() && second.state.banners.is_empty());
    assert!(dir.join(JOURNAL_FILE).is_file());
    pull_the_plug(&dir, e);

    let e = reopen(&dir, Some(&mirror));
    let t = e
        .state
        .takes
        .first()
        .cloned()
        .expect("the take is in the list");
    assert_eq!(
        (t.scene.as_str(), t.take, t.id.as_str()),
        ("12A", 3, "tk-0001")
    );
    assert!((t.duration_secs - 3.0).abs() < 1e-6, "{}", t.duration_secs);
    assert!(
        t.notes.starts_with("plane overhead; TAKE CUT OFF"),
        "{}",
        t.notes
    );
    let wav = PathBuf::from(t.file_path.clone().expect("path"));
    assert!(!needs_recovery(&wav).expect("readable"));
    assert_eq!(read_metadata(&wav).expect("meta").frame_count, 3 * 48_000);
    let copy = t
        .backup_path
        .clone()
        .expect("backup is as long as the main file");
    assert_eq!(
        fs::read(&wav).expect("a"),
        fs::read(copy).expect("b"),
        "backup matches"
    );
    assert_eq!(e.recovered_takes, ["tk-0001"]);
    assert_eq!(
        (e.state.scene.as_str(), e.state.take),
        ("12A", 4),
        "slate carries on"
    );
    assert!(e
        .state
        .banners
        .iter()
        .any(|b| b.code == BANNER_TAKE_RECOVERED));
    assert!(!dir.join(JOURNAL_FILE).exists());

    // Only once: the next start finds it in the log like any other take.
    let e = reopen(&dir, Some(&mirror));
    assert_eq!(e.state.takes.len(), 1);
    assert!(e.state.banners.is_empty());
    let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&mirror));
}

#[test]
fn the_backup_is_used_when_the_main_file_is_gone() {
    let (dir, mirror) = (temp("lost"), temp("lost-mirror"));
    let e = rolling(&dir, Some(&mirror), 1);
    let main = e.recorder.active_files().expect("active").0;
    pull_the_plug(&dir, e);
    fs::remove_file(main).expect("lose the main file");
    let e = reopen(&dir, Some(&mirror));
    let t = e.state.takes.first().expect("take");
    assert!(t
        .file_path
        .as_deref()
        .is_some_and(|p| p.starts_with(&*mirror.to_string_lossy())));
    assert_eq!(t.mirror_verified, Some(false));
    assert!(t.notes.contains("using the backup"), "{}", t.notes);
    let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&mirror));
}

/// REC again while the drive is still busy with the log: both takes are described.
#[test]
fn a_take_started_right_after_stop_is_described_as_well() {
    let dir = temp("quick");
    let mut first = crate::cart::seed::test_take();
    let file = |n: &str| Some(dir.join(n).display().to_string());
    (first.scene, first.file_path) = ("1".into(), file("a.wav"));
    let mut second = first.clone();
    (second.scene, second.file_path) = ("2".into(), file("b.wav"));
    let one = TakeJournal::begin(&dir, &first, "").expect("first");
    std::thread::sleep(std::time::Duration::from_millis(20));
    let two = TakeJournal::begin(&dir, &second, "").expect("the first is not in the log yet");
    assert!(TakeJournal::left_behind(&dir).is_empty(), "both are in use");
    // The first take reaches the log: only its own description goes.
    let keep = fs::read(dir.join(JOURNAL_FILE)).expect("first");
    one.finish();
    assert!(!dir.join(JOURNAL_FILE).exists());
    // The computer stops: whatever is left is found, oldest first.
    drop(two);
    let left = |dir: &Path| -> Vec<String> {
        let all = TakeJournal::left_behind(dir).into_iter();
        all.map(|(_, t)| t.expect("readable").take.scene).collect()
    };
    assert_eq!(left(&dir), ["2"]);
    // A drive in memory is so fast that both would have the same age.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(dir.join(JOURNAL_FILE), keep).expect("restore");
    assert_eq!(left(&dir), ["2", "1"], "by age, not by name");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_normal_stop_leaves_nothing_behind() {
    let dir = temp("normal");
    let mut e = rolling(&dir, None, 1);
    e.stop_record().expect("stop");
    assert!(!dir.join(JOURNAL_FILE).exists());
    assert_eq!(e.state.takes[0].notes, "plane overhead");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn take_ids_are_never_reused() {
    let mut e = DesktopEngine::new();
    let mut t = crate::cart::seed::test_take();
    for id in ["tk-0007", "rescue-123", "tk-0003"] {
        t.id = id.into();
        e.state.takes.push(t.clone());
    }
    assert_eq!(e.next_take_id(), "tk-0008");
    e.state.takes.clear();
    assert_eq!(e.next_take_id(), "tk-0009");
}

#[test]
fn a_missing_drive_is_reported_and_not_created() {
    let (dir, gone) = (
        temp("here"),
        std::env::temp_dir().join("rr-journal-not-connected"),
    );
    let (d, g) = (dir.display().to_string(), gone.display().to_string());
    let e = DesktopEngine::with_folders(Some(&d), Some(&g));
    assert_eq!(e.recorder_primary_dir(), d);
    assert!(e
        .state
        .banners
        .iter()
        .any(|b| b.code == BANNER_FOLDER && b.message.contains("ONE DRIVE")));
    let e = DesktopEngine::with_folders(Some(&g), None);
    assert_ne!(e.recorder_primary_dir(), g);
    assert!(e
        .state
        .banners
        .iter()
        .any(|b| b.code == BANNER_FOLDER && b.message.contains("NO BACKUP")));
    assert!(!gone.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_copy_that_looks_whole_after_a_crash_still_matches_the_other_one() {
    let (dir, mirror) = (temp("whole"), temp("whole-mirror"));
    let e = rolling(&dir, Some(&mirror), 3);
    let main = e
        .recorder
        .active_files()
        .and_then(|(p, ..)| fs::canonicalize(p).ok())
        .expect("rolling");
    pull_the_plug(&dir, e);
    // The sizes in the main copy had just been brought up to date.
    let mut b = fs::read(&main).expect("main");
    let len = b.len() as u32;
    let data = b.windows(4).position(|w| w == b"data").expect("data chunk");
    b[4..8].copy_from_slice(&(len - 8).to_le_bytes());
    b[data + 4..data + 8].copy_from_slice(&(len - data as u32 - 8).to_le_bytes());
    fs::write(&main, b).expect("write");
    assert!(!needs_recovery(&main).expect("readable"));

    let e = reopen(&dir, Some(&mirror));
    let t = e.state.takes.first().expect("the take is in the list");
    let copy = t.backup_path.clone().expect("as long as the main file");
    assert_eq!(
        fs::read(&main).expect("a"),
        fs::read(copy).expect("b"),
        "backup matches"
    );
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&mirror);
}

/// It says what the recording does, so it is not true after STOP.
#[test]
fn the_warning_about_unpatched_tracks_ends_with_the_take() {
    let dir = std::env::temp_dir().join(format!("rr-unpatched-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut e = rolling(&dir, None, 1);
    let code = crate::cart::engine_bridge::BANNER_UNPATCHED;
    e.push_banner(
        "WARNING",
        code,
        "Recording silence on unpatched track(s): 2",
    );
    e.stop_record().expect("stop");
    assert!(e.state.banners.iter().all(|b| b.code != code));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The backup drive is not connected at the next start, and takes are recorded meanwhile.
#[test]
fn a_take_that_waits_for_its_drive_is_not_forgotten() {
    let (dir, mirror) = (temp("waits"), temp("waits-mirror"));
    let away = mirror.with_extension("away");
    let _ = fs::remove_dir_all(&away);
    let e = rolling(&dir, Some(&mirror), 1);
    let main = e.recorder.active_files().expect("active").0;
    pull_the_plug(&dir, e);
    fs::remove_file(main).expect("lose the main file");
    fs::rename(&mirror, &away).expect("unplug");

    let e = reopen(&dir, None);
    assert!(e.state.takes.is_empty());
    let mut e = roll_on(e, &dir, None, 1);
    e.stop_record().expect("stop");
    drop(e);

    fs::rename(&away, &mirror).expect("plug in");
    let e = reopen(&dir, Some(&mirror));
    // Both have the same scene and take, and so the same file name.
    let takes = &e.state.takes;
    assert_eq!(takes.len(), 2, "{:?}", e.state.banners);
    let found = |t: &&TakeDto| t.notes.contains("using the backup");
    let old = takes.iter().find(found).expect("the first take");
    let file = old.file_path.as_deref().expect("file");
    assert!(file.starts_with(&*mirror.to_string_lossy()), "{file}");
    let _ = (fs::remove_dir_all(&dir), fs::remove_dir_all(&mirror));
}

#[test]
fn a_take_that_is_really_gone_is_not_reported_for_ever() {
    let dir = temp("gone");
    let e = rolling(&dir, None, 1);
    let main = e.recorder.active_files().expect("active").0;
    pull_the_plug(&dir, e);
    fs::remove_file(main).expect("lose the file");
    let j = dir.join(JOURNAL_FILE);
    drop(reopen(&dir, None));
    assert!(j.exists(), "tried again at the next start");
    let old = std::time::SystemTime::now() - TRY_AGAIN * 2;
    let f = OpenOptions::new().write(true).open(&j).expect("open");
    f.set_modified(old).expect("age");
    drop(f);
    drop(reopen(&dir, None));
    for _ in 0..100 {
        if !j.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!j.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_backup_saved_as_the_same_folder_is_left_out_and_said() {
    let dir = temp("twice");
    let d = dir.display().to_string();
    let e = DesktopEngine::with_folders(Some(&d), Some(&format!("{d}/")));
    assert_eq!(e.recorder_primary_dir(), d);
    assert_eq!(e.recorder.storage_paths().backup_dir, None);
    let said = |b: &crate::cart::types::BannerDto| b.message.contains("ONE DRIVE");
    assert!(e.state.banners.iter().any(said));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_take_list_is_kept_and_told_and_a_new_one_works() {
    let dir = temp("list");
    let list = dir.join("take_log.sqlite");
    fs::write(&list, vec![0x5a; 8192]).expect("garbage");
    let mut e = DesktopEngine::with_folders(Some(&dir.display().to_string()), None);
    let told = |e: &DesktopEngine| {
        let of = |b: &&crate::cart::types::BannerDto| b.code == BANNER_TAKE_LIST;
        e.state.banners.iter().find(of).map(|b| b.message.clone())
    };
    assert!(told(&e).is_some_and(|m| m.contains("damaged")));
    let kept = |n: &str| n.starts_with("take_log-damaged-");
    let names = fs::read_dir(&dir).expect("folder").flatten();
    let kept = names.filter(|f| f.file_name().to_str().is_some_and(kept));
    assert_eq!(kept.count(), 1);

    e.allow_offline_record = true;
    e.start_record().expect("rec");
    e.stop_record().expect("stop");
    let again = DesktopEngine::with_folders(Some(&dir.display().to_string()), None);
    assert_eq!((again.state.takes.len(), told(&again)), (1, None));
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_take_list_that_cannot_be_read_is_not_written_over() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("unreadable");
    let folder = dir.display().to_string();
    let mut e = DesktopEngine::with_folders(Some(&folder), None);
    e.allow_offline_record = true;
    e.start_record().expect("rec");
    e.stop_record().expect("stop");
    assert!(crate::takes::persistence_bridge::finish_saving(
        std::time::Duration::from_secs(5)
    ));
    let list = dir.join("take_log.sqlite");
    let let_in = |mode| fs::set_permissions(&list, fs::Permissions::from_mode(mode));
    let_in(0o000).expect("closed");
    let mut later = DesktopEngine::with_folders(Some(&folder), None);
    let_in(0o644).expect("open");
    let of = |b: &&crate::cart::types::BannerDto| b.code == BANNER_TAKE_LIST;
    let told = later
        .state
        .banners
        .iter()
        .find(of)
        .map(|b| b.message.clone());
    assert!(told.is_some_and(|m| m.contains("cannot be read")));
    assert_ne!(later.next_take_id(), e.state.takes[0].id, "written over");
    let _ = fs::remove_dir_all(&dir);
}

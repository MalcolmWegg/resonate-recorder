use super::*;
use std::fs;
use std::path::Path;

type Shared = Arc<Mutex<DesktopEngine>>;

/// A cart with a main and a backup folder and one stopped take that was read back.
fn cart(tag: &str) -> (Shared, PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("rr-deliv-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let (main, backup) = (base.join("main"), base.join("backup"));
    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    let path = |p: &Path| p.display().to_string();
    e.set_storage_paths(path(&main), Some(path(&backup)))
        .expect("folders");
    let shared = Arc::new(Mutex::new(e));
    take(&shared);
    (shared, main, backup, base)
}

fn begin(e: &mut DesktopEngine) {
    e.start_record().expect("roll");
    let armed = |t: &&crate::cart::types::TrackDto| t.armed && !t.ltc_channel;
    let n = e.state.tracks.iter().filter(armed).count();
    e.recorder.try_push_frames(vec![0.25; 4_800 * n]);
}

fn take(shared: &Shared) {
    let id = {
        let mut e = shared.lock().expect("lock");
        begin(&mut e);
        e.stop_record().expect("stop");
        e.state.takes[0].id.clone()
    };
    crate::takes::take_verify::spawn_take_verification(Arc::clone(shared), id);
    until(shared, |e| e.state.takes[0].sha256.is_some());
}

/// Half a minute: a busy hard disk needs up to a second for each file.
fn until(shared: &Shared, done: impl Fn(&DesktopEngine) -> bool) {
    for _ in 0..3000 {
        if done(&shared.lock().expect("lock")) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("it never came");
}

fn next_roll_is(shared: &Shared, roll: &str) {
    let mut e = shared.lock().expect("lock");
    e.set_slate(None, None, Some(roll.into()), None, None)
        .expect("slate");
}

fn banner(shared: &Shared, code: &str) -> Option<(String, String)> {
    let e = shared.lock().expect("lock");
    let b = e.state.banners.iter().find(|b| b.code == code)?;
    Some((b.severity.clone(), b.message.clone()))
}

fn newest(shared: &Shared) -> TakeDto {
    shared.lock().expect("lock").state.takes[0].clone()
}

/// The backup drive missed the newest take.
fn missed(shared: &Shared, main_too: bool) -> PathBuf {
    let mut e = shared.lock().expect("lock");
    let t = &mut e.state.takes[0];
    let copy = PathBuf::from(t.backup_path.take().expect("copy"));
    t.mirror_verified = Some(false);
    if main_too {
        // The other way round: the main drive failed and the take list has the backup copy.
        let main = t.file_path.replace(copy.display().to_string());
        return PathBuf::from(main.expect("main"));
    }
    copy
}

#[test]
fn a_closed_roll_has_reports_and_checksums_on_both_drives() {
    let (shared, main, backup, base) = cart("closed");
    let mut known = Known::default();
    work(&shared, &mut known);
    assert!(
        !main.join("S001/S001.mhl").exists(),
        "the roll is still open"
    );

    next_roll_is(&shared, "S002");
    let look = |waiting: bool| {
        let drives = [("MAIN", main.clone()), ("BACKUP", backup.clone())];
        view::view(&[newest(&shared)], &drives, |_| waiting, None)
    };
    assert!(look(true).rolls[0].waiting && look(true).rolls[0].drives[1].listed_at_ms.is_none());
    work(&shared, &mut known);
    let shown = look(false).rolls.remove(0);
    assert!(shown.roll == "S001" && shown.takes == 1 && shown.without_backup == 0);
    assert!(shown.drives.iter().all(|d| d.listed_at_ms.is_some()));
    assert!(shared.lock().expect("lock").copies.owed.now.is_none());
    let name = newest(&shared).filename;
    for drive in [&main, &backup] {
        let list = fs::read_to_string(drive.join("S001/S001.mhl")).expect("list");
        assert!(list.contains(&format!("<file>{name}</file>")), "{list}");
        for end in ["SoundReport.pdf", "SoundReport.csv", ".ale", ".RPP"] {
            assert!(list.contains(end), "{end}: {list}");
        }
        let sums = fs::read_to_string(drive.join("S001/S001.sha256")).expect("sums");
        assert!(sums.contains(&newest(&shared).sha256.expect("sha")));
    }
    let (severity, text) = banner(&shared, BANNER_ROLL).expect("said");
    assert!(severity == "INFO" && text.contains("S001 IS CLOSED") && text.contains("both"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn an_edit_or_another_take_brings_the_lists_of_a_closed_roll_up_to_date() {
    let (shared, main, _, base) = cart("edited");
    let mut known = Known::default();
    next_roll_is(&shared, "S002");
    work(&shared, &mut known);
    let list = main.join("S001/S001.sha256");
    let before = fs::read_to_string(&list).expect("list");

    // Back to the roll for one more take.
    next_roll_is(&shared, "S001");
    take(&shared);
    until(&shared, |e| e.copies.owed.rolls.contains_key("S001"));
    work(&shared, &mut known);
    let after = fs::read_to_string(&list).expect("list");
    assert!(after.contains(&newest(&shared).filename), "{after}");

    // An edit changes the file.
    let id = {
        let mut e = shared.lock().expect("lock");
        e.state.takes[0].notes = "plane".into();
        e.state.takes[0].id.clone()
    };
    let old = newest(&shared).sha256.expect("sha");
    assert!(after.contains(&old) && !before.contains(&old));
    crate::takes::take_verify::spawn_retag(Arc::clone(&shared), id);
    until(&shared, |e| e.state.takes[0].sha256.as_ref() != Some(&old));
    work(&shared, &mut known);
    let edited = fs::read_to_string(&list).expect("list");
    assert!(!edited.contains(&old));
    assert!(edited.contains(&newest(&shared).sha256.expect("sha")));
    let _ = fs::remove_dir_all(&base);
}

/// The only take of a closed roll is given to another closed roll. No list may tell of a file
/// that is not there, and the other roll's list has it.
#[test]
fn a_take_that_goes_to_another_roll_leaves_no_wrong_list_behind() {
    let (shared, main, backup, base) = cart("moved");
    let mut known = Known::default();
    next_roll_is(&shared, "S002");
    take(&shared);
    until(&shared, |e| e.state.takes[0].mirror_verified == Some(true));
    next_roll_is(&shared, "S003");
    work(&shared, &mut known);
    let id = {
        let mut e = shared.lock().expect("lock");
        let first = e.state.takes.last_mut().expect("first take");
        first.roll = "S002".into();
        first.edit_owed = true;
        first.id.clone()
    };
    crate::takes::take_verify::spawn_retag(Arc::clone(&shared), id);
    until(&shared, |e| e.state.takes.iter().all(|t| !t.edit_owed));
    work(&shared, &mut known);
    let e = shared.lock().expect("lock");
    for drive in [&main, &backup] {
        assert_eq!(lists::files_of(&drive.join("S001")).expect("dir").len(), 0);
        assert!(!drive.join("S001/S001.mhl").exists());
        let old = drive.join(rr_storage::REPLACED);
        assert!(old.join("S001.mhl").is_file() && old.join("S001.sha256").is_file());
        let list = fs::read_to_string(drive.join("S002/S002.sha256")).expect("list");
        for t in &e.state.takes {
            assert!(list.contains(&t.filename), "{list}");
            assert!(list.contains(t.sha256.as_deref().expect("sha")), "{list}");
        }
    }
    drop(e);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_take_that_went_bad_never_gets_a_checksum_that_calls_it_good() {
    let (shared, main, backup, base) = cart("bad");
    let file = PathBuf::from(newest(&shared).file_path.expect("path"));
    let mut bytes = fs::read(&file).expect("read");
    let last = bytes.len() - 100;
    bytes[last] ^= 0x10;
    fs::write(&file, bytes).expect("write");
    next_roll_is(&shared, "S002");
    work(&shared, &mut Known::default());
    assert!(!main.join("S001/S001.mhl").exists());
    assert!(backup.join("S001/S001.mhl").exists());
    let (severity, text) = banner(&shared, BANNER_ROLL).expect("said");
    assert_eq!(severity, "WARNING");
    assert!(text.contains("is not what was recorded"), "{text}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_drive_that_comes_back_gets_the_takes_it_missed() {
    for main_too in [false, true] {
        let (shared, _, backup, base) = cart(if main_too { "main-back" } else { "back" });
        let lost = missed(&shared, main_too);
        // The drive went in the middle of the take.
        fs::write(&lost, b"RIFF torn").expect("torn");
        let away = |away: bool| {
            let mut e = shared.lock().expect("lock");
            let rooms = e.recorder.folders().into_iter();
            let room = |f: &PathBuf| (!(away && lost.starts_with(f))).then_some(1 << 40);
            let rooms = rooms.map(|f| (f.clone(), room(&f))).collect();
            e.recorder.set_rooms(rooms);
        };
        away(true);
        work(&shared, &mut Known::default());
        assert_eq!(newest(&shared).mirror_verified, Some(false));

        away(false);
        work(&shared, &mut Known::default());
        let t = newest(&shared);
        assert_eq!(t.mirror_verified, Some(true));
        let (a, b) = (t.file_path.expect("main"), t.backup_path.expect("copy"));
        assert!(!Path::new(&a).starts_with(&backup) && Path::new(&b).starts_with(&backup));
        assert_eq!(fs::read(a).expect("a"), fs::read(b).expect("b"));
        let root = lost.ancestors().nth(2).expect("root");
        assert!(root.join("_Replaced").is_dir(), "the torn file is kept");
        let said = banner(&shared, BANNER_CATCH_UP).expect("said");
        assert!(
            said.0 == "INFO" && said.1.contains("1 take copied"),
            "{said:?}"
        );
        let _ = fs::remove_dir_all(&base);
    }
}

#[test]
fn another_recording_on_a_swapped_drive_is_left_alone() {
    let (shared, _, _, base) = cart("swapped");
    let lost = missed(&shared, false);
    // A take of the same name from another cart.
    let (other, _, _, base2) = cart("swapped-other");
    fs::copy(newest(&other).file_path.expect("path"), &lost).expect("copy");
    let theirs = fs::read(&lost).expect("read");
    for _ in 0..2 {
        work(&shared, &mut Known::default());
    }
    assert_eq!(fs::read(&lost).expect("read"), theirs);
    let (severity, text) = banner(&shared, BANNER_CATCH_UP).expect("said");
    assert!(
        severity == "WARNING" && text.contains("another recording"),
        "{text}"
    );
    assert_eq!(newest(&shared).mirror_verified, Some(false));
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&base2);
}

#[test]
fn nothing_is_read_or_copied_while_a_take_rolls() {
    let (shared, main, _, base) = cart("rolls");
    let lost = missed(&shared, false);
    fs::remove_file(&lost).expect("gone");
    next_roll_is(&shared, "S002");
    begin(&mut shared.lock().expect("lock"));
    let mut known = Known::default();
    work(&shared, &mut known);
    assert!(!lost.exists() && !main.join("S001/S001.mhl").exists());
    let there = shared.lock().expect("lock").folders_there();
    // Caught by the take in the middle of the job: put back, not forgotten.
    assert!(close_roll(&shared, &mut known, "S001", true).is_none());

    shared.lock().expect("lock").stop_record().expect("stop");
    until(&shared, |e| !e.is_busy());
    work(&shared, &mut known);
    assert!(lost.exists() && lists::has_lists(&there, "S001"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn an_ejected_drive_is_no_alarm_until_it_has_come_back() {
    let (shared, _, backup, base) = cart("ejected");
    let mut e = shared.lock().expect("lock");
    let alarm = |e: &DesktopEngine| e.state.banners.iter().any(|b| b.code == "DRIVE_GONE");
    let state = |e: &DesktopEngine| e.state.drives[1].status.clone();
    let answer = |e: &mut DesktopEngine, there: bool| {
        let folders = e.recorder.folders().into_iter();
        let room = |f: &PathBuf| (there || *f != backup).then_some(1 << 40);
        e.drives_answered(folders.map(|f| (f.clone(), room(&f))).collect());
    };
    e.copies.owed.ejected.push((backup.clone(), false));
    // An answer from before the eject.
    answer(&mut e, true);
    assert_eq!(state(&e), "EJECTED");
    answer(&mut e, false);
    assert!(state(&e) == "EJECTED" && !alarm(&e));
    answer(&mut e, true);
    assert_eq!(state(&e), "OK");
    answer(&mut e, false);
    assert!(alarm(&e), "pulled out this time");
    drop(e);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_built_in_drive_is_not_ejected_and_nothing_is_lost_by_asking() {
    let (_, main, _, base) = cart("built-in");
    let why = platform::can_eject(&main).expect_err("the computer's own drive");
    assert_eq!(why, platform::BUILT_IN);
    assert!(platform::mount_of(&main).is_some_and(|m| main.starts_with(m)));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_wrap_pack_is_whole_and_never_overwrites_an_older_one() {
    let (shared, _, _, base) = cart("pack");
    let out = base.join("out");
    fs::create_dir_all(&out).expect("out");
    for (name, mono) in [("DELIVERY_S001", false), ("DELIVERY_S001_2", true)] {
        let text = pack::wrap_pack(&shared, "S001", &out, mono).expect("pack");
        assert!(text.contains(name) && text.contains("read back"), "{text}");
        let dir = out.join(name);
        let list = fs::read_to_string(dir.join("S001.sha256")).expect("list");
        let t = newest(&shared);
        assert!(list.contains(&t.sha256.expect("sha")) && list.contains(".pdf"));
        // As any other program checks it.
        for line in list.lines() {
            let (sum, file) = line.split_once("  ").expect("line");
            let there = rr_storage::hash_file_readback(&dir.join(file)).expect("file");
            assert_eq!(there.sha256_hex, sum, "{file}");
        }
        assert_eq!(list.contains("MonoISOs/"), mono, "{list}");
    }
    assert_eq!(fs::read_dir(&out).expect("out").count(), 2);
    let gone = pack::wrap_pack(&shared, "S001", &base.join("gone"), false);
    assert!(gone.is_err() && !base.join("gone").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_fault_during_the_work_on_a_roll_does_not_end_it_for_good() {
    let known = Mutex::new(Known::default());
    let failed = std::thread::scope(|s| {
        let job = s.spawn(|| {
            let _held = known.lock();
            std::panic::resume_unwind(Box::new("a fault"));
        });
        job.join().is_err()
    });
    assert!(failed && known.is_poisoned());
    drop(whole(&known));
    assert!(!known.is_poisoned());
}

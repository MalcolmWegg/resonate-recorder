//! What the operator types, circles or marks as false must be inside both files, whenever it
//! was done: during the take, while the next one rolls, or after a restart.

use super::*;
use crate::engine_bridge::DesktopEngine;
use crate::take_verify::spawn_take_verification;
use rr_bwf::IxmlMetadata;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn folders(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("rr-edit-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    (base.join("main"), base.join("backup"), base)
}

fn roll(main: &Path, backup: &Path) -> DesktopEngine {
    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    e.set_storage_paths(
        main.display().to_string(),
        Some(backup.display().to_string()),
    )
    .expect("folders");
    begin(&mut e);
    e
}

fn begin(e: &mut DesktopEngine) {
    e.start_record().expect("roll");
    let armed = |t: &&crate::types::TrackDto| t.armed && !t.ltc_channel;
    let n = e.state.tracks.iter().filter(armed).count();
    e.recorder.try_push_frames(vec![0.25; 4_800 * n]);
}

/// Run the job that follows every STOP and give both files' iXML.
fn both_files(e: DesktopEngine) -> [IxmlMetadata; 2] {
    let take = e.state.takes[0].clone();
    let shared = Arc::new(Mutex::new(e));
    spawn_take_verification(Arc::clone(&shared), take.id);
    for _ in 0..500 {
        std::thread::sleep(Duration::from_millis(10));
        let g = shared.lock().expect("lock");
        if g.state.takes[0].sha256.is_some() {
            assert_eq!(g.state.takes[0].mirror_verified, Some(true));
            break;
        }
    }
    [take.file_path, take.backup_path].map(|p| {
        let m = read_metadata(p.expect("path")).expect("wav");
        m.ixml.expect("ixml")
    })
}

#[test]
fn notes_and_track_names_from_during_the_take_are_in_both_files() {
    let (main, backup, base) = folders("notes");
    let mut e = roll(&main, &backup);
    e.set_slate(None, None, None, Some("plane at 0:40".into()), None)
        .expect("notes may change while rolling");
    set_track_name_state(&mut e.state, 0, "BOOM NEW".into()).expect("name");
    e.stop_record().expect("stop");
    for ixml in both_files(e) {
        assert_eq!(ixml.note, "plane at 0:40");
        assert_eq!(ixml.tracks[0].name, "BOOM NEW");
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_false_take_is_marked_inside_both_files() {
    let (main, backup, base) = folders("false");
    let mut e = roll(&main, &backup);
    e.stop_record().expect("stop");
    e.mark_false_take().expect("false");
    for ixml in both_files(e) {
        assert!(ixml.false_take);
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn an_earlier_take_can_be_circled_while_the_next_one_rolls() {
    let (main, backup, base) = folders("circle");
    let mut e = roll(&main, &backup);
    e.stop_record().expect("stop");
    let id = e.state.takes[0].id.clone();
    begin(&mut e);
    let req = RetagTakeReq {
        take_id: id.clone(),
        scene: None,
        take: None,
        circled: Some(true),
        wild_track: None,
        false_take: None,
        notes: None,
    };
    edit_take(&mut e.state, req).expect("circle while rolling");
    e.stop_record().expect("stop");
    let first = e.state.takes.iter().find(|t| t.id == id).expect("take 1");
    assert!(first.circled, "still circled after STOP");
    assert!(write_take_files(first).expect("tags"));
    assert!(
        !write_take_files(first).expect("tags"),
        "nothing left to do"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn after_a_restart_an_edit_still_reaches_the_backup_copy() {
    let (main, backup, base) = folders("restart");
    let mut e = roll(&main, &backup);
    e.stop_record().expect("stop");
    let copy = e.state.takes[0].backup_path.clone();
    assert!(copy.is_some());
    drop(e);
    let e = DesktopEngine::with_folders(main.to_str(), backup.to_str());
    assert_eq!(e.state.takes[0].backup_path, copy);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn another_recording_of_the_same_name_on_the_backup_is_left_alone() {
    let (main, backup, base) = folders("foreign");
    let mut e = roll(&main, &backup);
    e.stop_record().expect("stop");
    let mut take = e.state.takes[0].clone();
    let copy = take.backup_path.clone().expect("backup");
    let mut foreign = read_metadata(&copy).expect("wav");
    let mut ixml = foreign.ixml.take().expect("ixml");
    ixml.file_uid = "SOMEBODY-ELSE".into();
    let update = RetagUpdate {
        bext: foreign.bext.take().expect("bext"),
        ixml,
        cues: None,
        sync_sound_devices_description: false,
    };
    retag_file(&copy, update).expect("foreign file");
    let before = fs::read(&copy).expect("read");
    take.circled = true;
    assert!(write_take_files(&take).is_err());
    assert!(fs::read(&copy).expect("read") == before);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn no_file_is_rewritten_while_the_next_take_rolls() {
    let (main, backup, base) = folders("quiet");
    let mut e = roll(&main, &backup);
    e.stop_record().expect("stop");
    let id = e.state.takes[0].id.clone();
    let file = e.state.takes[0].file_path.clone().expect("path");
    begin(&mut e);
    let false_take = |f: &str| {
        let ixml = read_metadata(f).expect("wav").ixml.expect("ixml");
        ixml.false_take
    };
    let first = |e: &mut DesktopEngine| {
        let at = e
            .state
            .takes
            .iter()
            .position(|t| t.id == id)
            .expect("take 1");
        at
    };
    let at = first(&mut e);
    e.state.takes[at].false_take = true;
    let shared = Arc::new(Mutex::new(e));
    spawn_take_verification(Arc::clone(&shared), id.clone());
    let wait = |what: &dyn Fn() -> bool| {
        for _ in 0..500 {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let hashed = || {
        let g = shared.lock().expect("lock");
        g.state
            .takes
            .iter()
            .any(|t| t.id == id && t.sha256.is_some())
    };
    assert!(wait(&hashed), "the check does not wait for STOP");
    std::thread::sleep(Duration::from_millis(600));
    assert!(!false_take(&file), "a file was changed while recording");
    shared.lock().expect("lock").stop_record().expect("stop");
    assert!(wait(&|| false_take(&file)), "it follows after STOP");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn deleting_a_take_archives_both_copies_but_no_other_recording() {
    let (main, backup, base) = folders("trash");
    let mut e = roll(&main, &backup);
    e.stop_record().expect("stop");
    let take = e.state.takes[0].clone();
    let copy = take.backup_path.clone().expect("backup");
    let msg = trash_take_on_disk(&mut e.state, &take.id).expect("trash");
    assert!(
        !Path::new(&copy).exists() && !msg.contains("still there"),
        "{msg}"
    );
    let kept = Path::new(&copy)
        .parent()
        .expect("roll")
        .join("_DeletedTakes")
        .join(&take.filename);
    assert!(kept.is_file(), "archived, not deleted");

    // Another recording under the same name on a swapped drive stays where it is.
    begin(&mut e);
    e.stop_record().expect("stop");
    let take = e.state.takes[0].clone();
    let copy = take.backup_path.clone().expect("backup");
    fs::copy(&kept, &copy).expect("foreign");
    let msg = trash_take_on_disk(&mut e.state, &take.id).expect("trash");
    assert!(
        Path::new(&copy).is_file() && msg.contains("still there"),
        "{msg}"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn the_name_of_the_show_is_in_the_file_and_survives_a_restart() {
    let (main, backup, base) = folders("project");
    fs::create_dir_all(&main).expect("folder");
    let folder = main.display().to_string();
    let mut e = DesktopEngine::with_folders(Some(&folder), None);
    e.set_project("  ").expect_err("empty");
    e.set_project("NIGHT FERRY").expect("name");
    drop(e);
    let mut e = roll(&main, &backup);
    assert_eq!(e.state.project, "NIGHT FERRY");
    e.set_project("OTHER").expect_err("not while rolling");
    e.stop_record().expect("stop");
    for ixml in both_files(e) {
        assert_eq!(ixml.project, "NIGHT FERRY");
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn the_close_alert_goes_when_the_drive_is_done() {
    let mut e = DesktopEngine::new();
    e.push_banner("CRITICAL", "CLOSE_GUARD", "STILL WRITING THE LAST TAKE");
    e.tick_meters();
    assert!(e.state.banners.iter().all(|b| b.code != "CLOSE_GUARD"));
}

#[test]
fn each_drive_counts_its_own_verified_takes() {
    let (main, backup, base) = folders("counts");
    let mut e = roll(&main, &backup);
    let mut other = crate::seed::test_take();
    other.id = "bad-backup".into();
    other.sha256 = Some("ab".into());
    other.mirror_verified = Some(false);
    let mut unread = other.clone();
    unread.id = "not-read-yet".into();
    unread.sha256 = None;
    unread.mirror_verified = None;
    e.state.takes = vec![other, unread];
    e.refresh_drives();
    let counts: Vec<_> = e.state.drives.iter().map(|d| d.verified_count).collect();
    assert_eq!(counts, [1, 0], "the backup has no good copy of either");
    let _ = e.stop_record();
    let _ = std::fs::remove_dir_all(&base);
}

use super::*;
use crate::cart::engine_bridge::DesktopEngine;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

fn state() -> FullStateDto {
    let mut e = DesktopEngine::new();
    let take = |id: &str, scene: &str, notes: &str| {
        let mut t = crate::cart::seed::test_take();
        (t.id, t.scene, t.notes) = (id.into(), scene.into(), notes.into());
        (t.roll, t.circled, t.false_take) = ("S001".into(), false, id == "c");
        t.track_names = vec!["BOOM".into(), format!("LAV {id}")];
        t
    };
    e.state.takes = vec![
        take("a", "1", ""),
        take("b", "1", "plane"),
        take("c", "2", ""),
    ];
    e.state.clone()
}

fn ids(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn only_the_chosen_takes_and_only_what_was_asked_for() {
    let mut s = state();
    let names = names_of(&s.takes);
    let req = BatchEditReq {
        take_ids: ids(&["b", "c"]),
        scene: Some(" 14A ".into()),
        roll: Some("S002".into()),
        notes: Some("wrong slate".into()),
        notes_how: NotesHow::Add,
        circled: Some(true),
        track_names: vec![
            Rename {
                from: "BOOM".into(),
                to: "LAV b".into(),
            },
            Rename {
                from: "LAV b".into(),
                to: "BOOM".into(),
            },
        ],
        ..BatchEditReq::default()
    };
    let before = s.takes[0].clone();
    let (done, rolls) = apply(&mut s, req, &names).expect("edit");
    assert_eq!(done.len(), 2);
    assert_eq!(rolls, HashSet::from(["S001".to_owned(), "S002".to_owned()]));
    assert_eq!(s.takes[0], before);
    let (b, c) = (&s.takes[1], &s.takes[2]);
    assert_eq!((b.scene.as_str(), b.roll.as_str()), ("14A", "S002"));
    assert_eq!(b.notes, "plane; wrong slate");
    assert_eq!(c.notes, "wrong slate");
    assert!(
        c.circled && !c.false_take,
        "circled takes the false mark off"
    );
    assert_eq!(b.track_names, ["LAV b", "BOOM"], "two names swapped");
    assert_eq!(c.track_names, ["LAV b", "LAV c"]);
    assert_eq!(b.take, before.take);
}

#[test]
fn a_mistake_in_one_field_changes_nothing() {
    let bad = [
        BatchEditReq::default(),
        BatchEditReq {
            take_ids: ids(&["a", "gone"]),
            scene: Some("9".into()),
            ..BatchEditReq::default()
        },
        BatchEditReq {
            take_ids: ids(&["a"]),
            circled: Some(true),
            roll: Some("  ".into()),
            ..BatchEditReq::default()
        },
        BatchEditReq {
            take_ids: ids(&["a"]),
            circled: Some(true),
            false_take: Some(true),
            ..BatchEditReq::default()
        },
        BatchEditReq {
            take_ids: ids(&["a"]),
            scene: Some("9".into()),
            track_names: vec![Rename {
                from: "BOOM".into(),
                to: " ".into(),
            }],
            ..BatchEditReq::default()
        },
    ];
    for req in bad {
        let mut s = state();
        let before = s.takes.clone();
        let names = names_of(&before);
        assert!(apply(&mut s, req.clone(), &names).is_err(), "{req:?}");
        assert_eq!(s.takes, before, "{req:?}");
    }
}

fn until(
    shared: &Arc<Mutex<DesktopEngine>>,
    what: &str,
    f: impl Fn(&TakeDto) -> bool,
) -> Vec<TakeDto> {
    for _ in 0..800 {
        std::thread::sleep(Duration::from_millis(10));
        let g = shared.lock().expect("lock");
        if g.state.takes.iter().all(&f) {
            return g.state.takes.clone();
        }
    }
    panic!("never: {what}");
}

/// Two takes on two drives get another scene, roll and track name. The app is closed before the
/// files were touched: the next start does it.
#[test]
fn files_get_it_also_when_the_app_was_closed_too_early() {
    let base = std::env::temp_dir().join(format!("rr-batch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (main, backup) = (base.join("main"), base.join("backup"));
    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    e.set_storage_paths(
        main.display().to_string(),
        Some(backup.display().to_string()),
    )
    .expect("folders");
    for _ in 0..2 {
        e.start_record().expect("roll");
        let armed = e.state.tracks.iter().filter(|t| t.armed && !t.ltc_channel);
        let n = armed.count();
        e.recorder.try_push_frames(vec![0.25; 4_800 * n]);
        e.stop_record().expect("stop");
    }
    let all: Vec<String> = e.state.takes.iter().map(|t| t.id.clone()).collect();
    let shared = Arc::new(Mutex::new(e));
    for id in &all {
        crate::takes::take_verify::spawn_take_verification(Arc::clone(&shared), id.clone());
    }
    let old = until(&shared, "verified", |t| t.mirror_verified == Some(true));
    let first = old[0].track_names[0].clone();
    let req = BatchEditReq {
        take_ids: all,
        scene: Some("77".into()),
        roll: Some("X9".into()),
        track_names: vec![Rename {
            from: first,
            to: "PLANT".into(),
        }],
        ..BatchEditReq::default()
    };
    {
        let mut g = shared.lock().expect("lock");
        let names = names_of(&g.state.takes);
        let (takes, _) = apply(&mut g.state, req, &names).expect("edit");
        crate::takes::persistence_bridge::persist_takes(&takes, &g.state, &main);
    }
    drop(shared);
    let e = DesktopEngine::with_folders(main.to_str(), backup.to_str());
    assert!(e.state.takes.iter().all(|t| t.edit_owed), "it is known");
    let shared = Arc::new(Mutex::new(e));
    crate::takes::take_verify::finish_edits(Arc::clone(&shared));
    for t in until(&shared, "written", |t| !t.edit_owed) {
        assert_eq!(t.mirror_verified, Some(true));
        assert_eq!(t.track_names[0], "PLANT");
        for (path, root) in [(t.file_path, &main), (t.backup_path, &backup)] {
            let path = path.expect("path");
            let name = format!("77_T{:02}.WAV", t.take);
            assert_eq!(Path::new(&path), root.join("X9").join(&name));
            let meta = read_metadata(&path).expect("wav");
            let inside = meta.bext.expect("bext").description;
            assert!(inside.contains(&format!("sFILENAME={name}")), "{inside}");
            let x = meta.ixml.expect("ixml");
            assert_eq!((x.scene.as_str(), x.tape.as_str()), ("77", "X9"));
            assert_eq!(x.tracks[0].name, "PLANT");
        }
    }
    for o in old {
        assert!(!Path::new(&o.file_path.expect("path")).exists());
    }
    crate::takes::persistence_bridge::finish_saving(Duration::from_secs(5));
    let again = DesktopEngine::with_folders(main.to_str(), backup.to_str());
    assert!(again.state.takes.iter().all(|t| !t.edit_owed && t.verified));
    assert_eq!(again.state.takes[0].track_names[0], "PLANT");
    let _ = std::fs::remove_dir_all(&base);
}

/// The second take is fine, and that is no answer to what went wrong with the first.
#[test]
fn an_error_with_one_take_still_shows_after_the_others() {
    let base = std::env::temp_dir().join(format!("rr-batch-err-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    e.set_storage_paths(base.display().to_string(), None)
        .expect("folder");
    for _ in 0..2 {
        e.start_record().expect("roll");
        let armed = e.state.tracks.iter().filter(|t| t.armed && !t.ltc_channel);
        let n = armed.count();
        e.recorder.try_push_frames(vec![0.25; 4_800 * n]);
        e.stop_record().expect("stop");
    }
    let (good, bad) = (e.state.takes[0].id.clone(), e.state.takes[1].clone());
    std::fs::write(bad.file_path.expect("path"), "torn").expect("damage");
    for t in &mut e.state.takes {
        t.notes = "new".into();
        t.edit_owed = true;
    }
    let shared = Arc::new(Mutex::new(e));
    crate::takes::take_verify::spawn_retags(
        Arc::clone(&shared),
        vec![bad.id.clone(), good.clone()],
    );
    until(&shared, "the good one", |t| !t.edit_owed || t.id == bad.id);
    std::thread::sleep(Duration::from_millis(300));
    let g = shared.lock().expect("lock");
    let told = |b: &crate::cart::types::BannerDto| b.message.starts_with("VERIFY FAILED");
    assert!(g.state.banners.iter().any(told), "{:?}", g.state.banners);
    let owed = g.state.takes.iter().find(|t| t.edit_owed);
    assert_eq!(owed.map(|t| t.id.as_str()), Some(bad.id.as_str()));
    drop(g);
    let _ = std::fs::remove_dir_all(&base);
}

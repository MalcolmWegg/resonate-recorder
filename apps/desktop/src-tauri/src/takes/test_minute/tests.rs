use super::judge::judge;
use super::work::{run, DriveSeen, InputSeen, Seen, FOLDER};
use super::*;
use crate::system::hold_memory::Held;
use rr_diagnostics::CheckStatus;
use std::time::Instant;

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-minute-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp folder");
    dir
}

fn plan(folders: &[&PathBuf], ms: u64) -> Plan {
    let mut e = DesktopEngine::new();
    e.state.sample_rate = 48_000;
    for t in &mut e.state.tracks {
        t.armed = t.number <= 4;
    }
    Plan {
        params: build_start_params(&e.state, None, 0),
        folders: folders.iter().map(|f| (*f).clone()).collect(),
        input: None,
        length: Duration::from_millis(ms),
    }
}

fn good() -> Seen {
    Seen {
        secs: 60.0,
        tracks: 8,
        longest_pause: Duration::from_millis(20),
        pauses: 0,
        drives: vec![DriveSeen::default(), DriveSeen::default()],
        input: Some(InputSeen {
            secs: 60.0,
            ..InputSeen::default()
        }),
        least_free_mb: Some(4_000),
    }
}

/// What is not a pass, by its name.
fn found(change: impl FnOnce(&mut Seen), held: Held) -> Vec<(String, CheckStatus)> {
    let mut seen = good();
    change(&mut seen);
    let all = judge(&seen, &held).items.into_iter();
    all.filter(|i| i.status != CheckStatus::Pass)
        .map(|i| (i.id, i.status))
        .collect()
}

#[test]
fn a_good_minute_is_ready_and_every_trouble_has_its_name() {
    use CheckStatus::{Fail, Unknown, Warn};
    let yes = || Held::Yes("x");
    assert_eq!(judge(&good(), &yes()).overall, CheckStatus::Pass);
    let one = |id: &str, s| vec![(id.to_owned(), s)];
    let input = |s| one("test_input", s);
    let with = |i: InputSeen| found(move |s| s.input = Some(i), yes());
    let secs = 60.0;
    let lost = InputSeen {
        secs,
        lost_ms: 1,
        ..InputSeen::default()
    };
    let again = InputSeen {
        secs,
        restarts: 1,
        ..InputSeen::default()
    };
    let short = InputSeen {
        secs: 50.0,
        ..InputSeen::default()
    };
    assert_eq!(with(lost), input(Fail));
    assert_eq!(with(again), input(Fail));
    assert_eq!(with(short), input(Fail));
    assert_eq!(found(|s| s.input = None, yes()), input(Unknown));
    let pause = |ms| found(move |s| s.longest_pause = Duration::from_millis(ms), yes());
    assert_eq!(pause(300), one("test_stalls", Warn));
    assert_eq!(pause(900), one("test_stalls", Fail));
    let slow = |secs| found(move |s| s.drives[1].waited_secs = secs, yes());
    assert_eq!(slow(4.0), one("test_drive_", Warn));
    assert_eq!(slow(20.0), one("test_drive_", Fail));
    let broken = |s: &mut Seen| s.drives[0].error = Some("gone".into());
    assert_eq!(found(broken, yes()), one("test_drive_", Fail));
    let single = |s: &mut Seen| drop(s.drives.pop());
    assert_eq!(found(single, yes()), one("test_backup", Warn));
    let free = |mb| found(move |s| s.least_free_mb = Some(mb), yes());
    assert_eq!(free(500), one("test_memory", Warn));
    assert_eq!(free(100), one("test_memory", Fail));
    assert_eq!(found(|_| {}, Held::No), one("test_swap", Warn));
}

#[test]
fn it_writes_as_much_as_a_take_and_leaves_nothing_behind() {
    let (a, b) = (folder("a"), folder("b"));
    // Left over from a crash, and a file that is not ours.
    std::fs::create_dir_all(b.join(FOLDER)).expect("folder");
    std::fs::write(b.join(FOLDER).join("ONE_MINUTE_TEST_PART2.WAV"), "x").expect("file");
    std::fs::write(b.join(FOLDER).join("mine.txt"), "x").expect("file");
    let mut told = 0;
    let seen = run(&plan(&[&a, &b], 1_200), &AtomicBool::new(false), |s| {
        told = s
    })
    .expect("ran");
    assert_eq!((seen.tracks, seen.drives.len(), told), (4, 2, 1));
    for d in &seen.drives {
        assert_eq!(d.error, None, "{d:?}");
    }
    assert!(!a.join(FOLDER).exists(), "gone again");
    let left: Vec<_> = std::fs::read_dir(b.join(FOLDER))
        .expect("still there")
        .flatten()
        .map(|f| f.file_name())
        .collect();
    assert_eq!(left, ["mine.txt"]);
    for d in [a, b] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_drive_that_is_not_there_is_named_and_rec_ends_the_test() {
    let good = folder("c");
    let not_a_folder = good.join("file");
    std::fs::write(&not_a_folder, "x").expect("file");
    let seen = run(
        &plan(&[&good, &not_a_folder], 300),
        &AtomicBool::new(false),
        |_| {},
    );
    let seen = seen.expect("ran");
    assert_eq!(seen.drives[0].error, None);
    assert!(seen.drives[1].error.is_some());
    let none = run(
        &plan(&[&not_a_folder], 60_000),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        none.is_err_and(|e| e.contains("file: ")),
        "no minute for nothing"
    );

    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    let main = good.to_string_lossy().into_owned();
    e.set_storage_paths(main, None).expect("folder");
    e.state
        .tracks
        .iter_mut()
        .for_each(|t| t.armed = t.number <= 2);
    assert!(e.start_test_minute().expect("starts").running);
    assert!(e.start_test_minute().is_err(), "only one at a time");
    std::thread::sleep(Duration::from_millis(200));
    e.start_record().expect("a take comes first");
    let until = Instant::now() + Duration::from_secs(20);
    while e.test_minute.shown().running && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let end = e.test_minute.shown();
    assert!(!end.running && end.report.is_none(), "{end:?}");
    assert!(e.start_test_minute().is_err(), "not beside a take");
    e.stop_record().expect("stops");
    assert!(!good.join(FOLDER).exists());
    let _ = std::fs::remove_dir_all(good);
}

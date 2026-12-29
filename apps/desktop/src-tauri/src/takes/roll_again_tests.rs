use super::*;

fn crash(rolled: Rolls, count: u32) -> Crash {
    let at = now_ms() - 5_500;
    Crash { count, rolled, at }
}

fn engine(name: &str) -> (std::path::PathBuf, DesktopEngine) {
    let dir = std::env::temp_dir().join(format!("rr-again-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut e = DesktopEngine::new();
    e.set_storage_paths(dir.display().to_string(), None)
        .expect("folder");
    e.state.scene = "12A".into();
    e.state.take = 4;
    (dir, e)
}

fn said(e: &DesktopEngine) -> String {
    let mut all = e.state.banners.iter();
    all.find(|b| b.code == BANNER_RECORDER_BACK)
        .map(|b| b.message.clone())
        .unwrap_or_default()
}

#[test]
fn a_take_goes_on_in_a_new_one_as_soon_as_the_interface_is_there() {
    let (dir, mut e) = engine("hand");
    e.back_after_crash(crash(Rolls::ByHand, 1));
    let t = Instant::now();
    e.roll_again_if_owed(t);
    assert!(!e.is_recording(), "there is no interface yet");
    assert_eq!(
        e.who_rolls(),
        Rolls::ByHand,
        "a second crash would forget it"
    );
    e.allow_offline_record = true;
    // The LTC input is patched, and not read yet.
    e.roll_again_if_owed(t);
    assert!(!e.is_recording(), "did not wait for the timecode");
    e.roll_again_if_owed(t + TIMECODE);
    assert!(e.is_recording());
    assert!(said(&e).contains("scene 12A take 4"), "{}", said(&e));
    assert_eq!(
        e.state.notes,
        "GOES ON AFTER A RECORDER CRASH, about 6 s missing"
    );
    assert_eq!(e.who_rolls(), Rolls::ByHand);
    e.roll_again_if_owed(t + PATIENCE);
    assert!(e.is_recording());
    e.stop_record().expect("stop");
    assert!(e.state.takes[0].notes.contains("GOES ON AFTER"));
    e.roll_again_if_owed(t + PATIENCE);
    assert!(!e.is_recording(), "rolled again after a STOP by hand");
    assert_eq!(e.who_rolls(), Rolls::No);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn nothing_rolls_that_nobody_asked_for() {
    let late = Instant::now() + TIMECODE;
    for (what, c) in [
        ("idle", crash(Rolls::No, 1)),
        ("again and again", crash(Rolls::ByHand, ENOUGH + 1)),
        ("camera", crash(Rolls::ByCamera, 1)),
    ] {
        let (dir, mut e) = engine("not");
        e.allow_offline_record = true;
        e.back_after_crash(c);
        e.roll_again_if_owed(late);
        e.roll_again_if_owed(late + TIMECODE);
        assert!(!e.is_recording(), "{what}");
        assert!(!said(&e).is_empty(), "{what}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn stop_or_a_long_wait_ends_it_and_says_so() {
    for by_stop in [true, false] {
        let (dir, mut e) = engine("off");
        e.back_after_crash(crash(Rolls::ByHand, 1));
        let t = Instant::now();
        if by_stop {
            e.stop_record().expect("stop");
        } else {
            e.roll_again_if_owed(t + PATIENCE + TIMECODE);
        }
        assert_ne!(said(&e), "");
        assert!(!said(&e).contains("starts by itself"), "{}", said(&e));
        e.allow_offline_record = true;
        e.roll_again_if_owed(t);
        e.roll_again_if_owed(t + TIMECODE);
        assert!(!e.is_recording() && e.who_rolls() == Rolls::No);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn the_missing_time_is_only_told_when_it_is_known() {
    assert_eq!(missing_secs(10_000, 17_000, 1_500), Some(6));
    assert_eq!(missing_secs(0, 17_000, 0), None);
    assert_eq!(missing_secs(17_000, 10_000, 0), None, "clock set back");
    assert_eq!(
        missing_secs(10_000, 9_000_000, 0),
        None,
        "clock set forward"
    );
}

#[test]
fn a_camera_that_was_cut_meanwhile_begins_an_ordinary_take_next_time() {
    let (dir, mut e) = engine("cut");
    e.allow_offline_record = true;
    e.back_after_crash(crash(Rolls::ByCamera, 1));
    let t = Instant::now();
    e.roll_again_if_owed(t);
    assert_eq!(e.who_rolls(), Rolls::ByCamera);
    e.roll_again_if_owed(t + CAMERA);
    assert_eq!(e.who_rolls(), Rolls::No);
    assert!(said(&e).contains("next start"), "{}", said(&e));
    e.start_after_crash(0).expect("the camera starts again");
    assert_eq!(e.state.notes, "");
    let _ = std::fs::remove_dir_all(dir);
}

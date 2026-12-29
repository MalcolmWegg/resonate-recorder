use super::*;

fn on(source: PowerSource, percent: Option<u8>) -> PowerStatus {
    PowerStatus::classify(source, percent, Some(42))
}

fn banner(e: &DesktopEngine, code: &str) -> Option<(String, String)> {
    let b = e.state.banners.iter().find(|b| b.code == code)?;
    Some((b.severity.clone(), b.message.clone()))
}

#[test]
fn a_lost_supply_is_an_alarm_until_it_is_back() {
    let mut e = DesktopEngine::new();
    let rev = e.state_rev;
    e.power_answered(&on(PowerSource::AcOnline, Some(97)));
    assert!(banner(&e, BANNER_POWER).is_none() && e.state_rev > rev);
    let p = e.state.power.clone().expect("shown");
    assert_eq!(
        (p.on_battery, p.percent, p.minutes_left),
        (false, Some(97), None)
    );

    e.power_answered(&on(PowerSource::Battery, Some(96)));
    let (severity, gone) = banner(&e, BANNER_POWER).expect("alarm");
    assert!(severity == "CRITICAL" && gone.starts_with("POWER SUPPLY GONE"));
    assert_eq!(
        e.state.power.as_ref().and_then(|p| p.minutes_left),
        Some(42)
    );
    // The same words at 95 %, or a dismissed banner would come back with every percent.
    let rev = e.state_rev;
    e.power_answered(&on(PowerSource::Battery, Some(95)));
    assert_eq!(banner(&e, BANNER_POWER).expect("alarm").1, gone);
    assert!(e.state_rev > rev, "the title bar reads the new number");

    e.power_answered(&on(PowerSource::Battery, Some(25)));
    assert!(banner(&e, BANNER_POWER).is_some_and(|b| b.1.starts_with("BATTERY LOW")));
    e.power_answered(&on(PowerSource::Battery, Some(10)));
    assert!(banner(&e, BANNER_POWER).is_some_and(|b| b.1.starts_with("BATTERY ALMOST")));
    e.power_answered(&on(PowerSource::AcOnline, Some(10)));
    assert!(banner(&e, BANNER_POWER).is_none());
}

#[test]
fn a_cart_that_starts_on_its_battery_is_told_only_when_it_runs_low() {
    let mut e = DesktopEngine::new();
    e.power_answered(&on(PowerSource::Battery, Some(80)));
    assert!(banner(&e, BANNER_POWER).is_none());
    assert!(e.state.power.as_ref().is_some_and(|p| p.on_battery));
    e.power_answered(&on(PowerSource::Battery, Some(20)));
    assert!(banner(&e, BANNER_POWER).is_some());
}

#[test]
fn a_computer_without_a_battery_shows_nothing() {
    let mut e = DesktopEngine::new();
    let rev = e.state_rev;
    e.power_answered(&PowerStatus::classify(PowerSource::AcOnline, None, None));
    e.power_answered(&PowerStatus::classify(PowerSource::Unknown, None, None));
    assert!(e.state.power.is_none() && e.state.banners.iter().all(|b| b.code != BANNER_POWER));
    assert_eq!(e.state_rev, rev);
}

#[test]
fn only_an_empty_battery_closes_the_take_before_sleep() {
    let mut e = DesktopEngine::new();
    let base = std::env::temp_dir().join(format!("rr-power-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    e.set_storage_paths(base.display().to_string(), None)
        .expect("folder");
    e.allow_offline_record = true;
    let empty = on(PowerSource::Battery, Some(5));
    assert_eq!(e.going_to_sleep(&empty), None, "nothing is rolling");

    e.start_record().expect("rolls");
    e.recorder.try_push_frames(vec![0.1; 64 * 4_800]);
    // The lid was closed, or somebody chose Sleep.
    assert_eq!(e.going_to_sleep(&on(PowerSource::Battery, Some(60))), None);
    assert_eq!(e.going_to_sleep(&on(PowerSource::AcOnline, Some(5))), None);
    assert!(e.is_recording());

    let id = e.going_to_sleep(&empty).expect("closed");
    assert!(!e.is_recording());
    assert_eq!(e.state.takes[0].id, id);
    let file = e.state.takes[0].file_path.clone().expect("file");
    assert!(rr_bwf::read_metadata(file).is_ok());
    assert!(banner(&e, BANNER_POWER_CLOSED).is_some_and(|b| b.1.contains("BATTERY WAS EMPTY")));
    let _ = std::fs::remove_dir_all(&base);
}

use crate::cart::types::BannerDto;

use super::*;
use crate::script::report_bridge::{export_roll_report, run_cart_preflight};

#[test]
fn a_fault_beside_the_take_is_on_the_screen_while_it_lasts() {
    let mut e = DesktopEngine::new();
    e.audio.live_active = true;
    let told = |e: &mut DesktopEngine| {
        e.update_health_banners(None, 0);
        let of = |b: &&BannerDto| b.code == BANNER_SIDE_FAULT;
        e.state.banners.iter().find(of).map(|b| b.message.clone())
    };
    assert_eq!(told(&mut e), None);
    let what = Some("the headphones".to_owned());
    e.audio.health.tell_side_fault(what);
    assert!(told(&mut e).is_some_and(|m| m.contains("the headphones")));
    e.audio.health.tell_side_fault(None);
    assert_eq!(told(&mut e), None);
}

fn temp_engine(tag: &str) -> (DesktopEngine, std::path::PathBuf) {
    let mut eng = DesktopEngine::new();
    let tmp = std::env::temp_dir().join(format!("rr-desk-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(eng
        .set_storage_paths(tmp.display().to_string(), None)
        .is_ok());
    eng.allow_offline_record = true;
    (eng, tmp)
}

/// The keys of one window start and stop the take, and every other window has to show it.
#[test]
fn every_window_hears_of_rec_and_stop() {
    let mut eng = DesktopEngine::new();
    eng.allow_offline_record = true;
    let mut before = eng.state_rev;
    eng.start_record().expect("roll");
    assert_ne!(eng.state_rev, before, "REC");
    before = eng.state_rev;
    eng.stop_record().expect("stop");
    assert_ne!(eng.state_rev, before, "STOP");
}

#[test]
fn no_take_starts_while_the_installer_takes_over() {
    let (mut eng, tmp) = temp_engine("update");
    eng.installing_update = true;
    assert!(eng.start_record().is_err());
    assert!(eng.check_ui_close().is_ok(), "the app still has to close");
    // Windows was told no: everything goes on.
    eng.installing_update = false;
    assert!(eng.start_record().is_ok());
    assert!(eng.stop_record().is_ok());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_restart_of_the_input_stays_on_the_screen_and_in_the_notes() {
    let (mut eng, tmp) = temp_engine("restart");
    let shown = |eng: &DesktopEngine| {
        let mut banners = eng.state.banners.iter();
        banners.any(|b| b.code == BANNER_AUDIO_RESTART)
    };
    let restart = |eng: &DesktopEngine| {
        let mut now = eng.audio.health.restarts.lock().expect("restarts");
        (now.count, now.why) = (3, "out of step".into());
    };
    eng.start_record().expect("roll");
    eng.tick_meters();
    assert!(!shown(&eng));
    restart(&eng);
    eng.tick_meters();
    assert!(shown(&eng));
    let take = eng.stop_record().expect("stop");
    assert!(format!("{take:?}").contains("RESTARTED 3 x (last time: out of step)"));
    eng.start_record().expect("roll");
    eng.tick_meters();
    assert!(!shown(&eng), "the next take is whole");
    eng.stop_record().expect("stop");
    let take = format!("{:?}", eng.state.takes.first());
    assert!(!take.contains("RESTARTED"), "{take}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_wrong_sample_rate_is_shown_until_it_is_right() {
    let mut eng = DesktopEngine::new();
    eng.audio.live_active = true;
    for (runs_at, shown) in [(44_100, true), (0, false)] {
        let health = &eng.audio.health;
        health
            .runs_at
            .store(runs_at, std::sync::atomic::Ordering::Relaxed);
        eng.tick_meters();
        let mut banners = eng.state.banners.iter();
        let is_shown = banners.any(|b| b.code == BANNER_AUDIO_RATE && b.message.contains("44100"));
        assert_eq!(is_shown, shown);
    }
    eng.audio.live_active = false;
}

#[test]
fn takes_and_tone_follow_the_output_that_is_on() {
    let mut eng = DesktopEngine::new();
    eng.audio.active_output_id = "Laptop".into();
    if let Ok(mut m) = eng.audio_out.mixer.lock() {
        m.state.selected_device_id = Some("out:Dante".into());
    }
    assert_eq!(eng.prepare_playback().map(|p| p.1), Ok("Laptop".into()));
    if let Ok(mut m) = eng.audio_out.mixer.lock() {
        m.state.enabled = true;
    }
    assert_eq!(eng.prepare_playback().map(|p| p.1), Ok("Dante".into()));
}

#[test]
fn refuses_to_roll_without_an_audio_input() {
    let mut eng = DesktopEngine::new();
    let err = eng.start_record().expect_err("must refuse");
    assert!(err.contains("NO AUDIO INPUT"), "{err}");
    assert_eq!(eng.state.transport, UiTransportState::Idle);
    assert!(eng.state.banners.iter().any(|b| b.code == BANNER_NO_INPUT));
}

#[test]
fn another_recording_folder_shows_its_own_takes() {
    let (mut eng, tmp) = temp_engine("folder-a");
    eng.state.takes.insert(0, crate::cart::seed::test_take());
    let (rev, other) = (eng.state_rev, tmp.with_extension("b"));
    assert!(eng
        .set_storage_paths(other.display().to_string(), None)
        .is_ok());
    assert!(eng.state.takes.is_empty(), "takes of the other folder");
    assert_ne!(eng.state_rev, rev, "the screen is not told");
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn fresh_engine_has_no_fake_takes_or_telemetry() {
    let (eng, tmp) = temp_engine("fresh");
    assert!(eng.state.takes.is_empty(), "no seeded demo takes");
    assert_eq!(eng.state.dpc_peak_us, 0);
    assert!(!eng.state.tc_locked, "no LTC lock without an LTC signal");
    assert!(eng.state.tc_source.starts_with("TOD"));
    assert!(eng
        .state
        .drives
        .iter()
        .all(|d| d.remaining_hhmm != "48h 00m"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn record_stop_writes_real_bwf_wav_with_slate_from_ui() {
    let (mut eng, tmp) = temp_engine("rec");
    eng.set_meter_ballistics(150.0, 2.0);
    assert!((eng.meters.decay_db_per_sec() - 120.0).abs() < 0.01);
    assert!(eng
        .set_slate(
            Some("42B".into()),
            Some(7),
            Some("A003".into()),
            Some("n".into()),
            None
        )
        .is_ok());
    let mut armed = vec![false; eng.state.tracks.len()];
    armed[0] = true;
    armed[2] = true;
    let solo = vec![false; eng.state.tracks.len()];
    assert!(eng.sync_tracks(&armed, &solo, &solo).is_ok());

    assert!(eng.start_record().is_ok());
    eng.recorder.try_push_frames(vec![0.0_f32; 2 * 4_800]);
    assert!(eng.set_track_arm(0, false).is_err());
    assert!(
        eng.sync_tracks(&solo, &solo, &solo).is_err(),
        "arm locked while rolling"
    );
    assert!(eng
        .set_slate(Some("99".into()), None, None, None, None)
        .is_err());
    assert!(eng.set_audio_format(96_000, 24, "25").is_err());
    assert!(eng.check_ui_close().is_err());
    for _ in 0..3 {
        let frame = eng.tick_meters();
        assert_eq!(frame.peaks_dbfs.len(), DEFAULT_TRACK_COUNT);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(eng.stop_record().is_ok());
    assert_eq!(eng.state.take, 8);
    let t = &eng.state.takes[0];
    assert_eq!(
        (t.scene.as_str(), t.take, t.roll.as_str()),
        ("42B", 7, "A003")
    );
    assert_eq!(t.track_count, 2);
    assert!(t.filename.starts_with("42B_T07"));
    let fp = t.file_path.clone().unwrap_or_default();
    assert!(fp.contains("A003"), "roll folder from UI slate: {fp}");
    let meta = rr_bwf::read_metadata(&fp).expect("valid BWF");
    assert_eq!(meta.format.channels, 2);
    let tr = meta.bext.map(|b| b.time_reference).unwrap_or(0);
    assert!(tr > 0, "TimeReference must be set from the real clock");
    assert!(eng.mark_false_take().is_ok());
    assert_eq!(eng.state.take, 7);
    assert!(eng.state.takes[0].false_take);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn refuses_record_with_nothing_armed_and_stays_idle() {
    let (mut eng, tmp) = temp_engine("noarm");
    let none = vec![false; eng.state.tracks.len()];
    assert!(eng.sync_tracks(&none, &none, &none).is_ok());
    assert!(eng.start_record().is_err());
    assert_eq!(eng.state.transport, UiTransportState::Idle);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn rejects_invalid_audio_format() {
    let mut eng = DesktopEngine::new();
    assert!(eng.set_audio_format(22_050, 24, "25").is_err());
    assert!(eng.set_audio_format(48_000, 20, "25").is_err());
    assert!(eng.set_audio_format(48_000, 24, "59.94").is_err());
    assert!(eng.set_audio_format(96_000, 32, "29.97 DF").is_ok());
    assert_eq!(eng.state.fps, "29.97 DF");
}

#[test]
fn reports_and_preflight_execute_against_real_crates() {
    let eng = DesktopEngine::new();
    for fmt in ["pdf", "csv", "ale", "rpp"] {
        let res = export_roll_report(&eng.state, fmt);
        assert!(res.is_ok(), "format {fmt} failed: {res:?}");
    }
    let pf = run_cart_preflight(
        &eng.state,
        vec![std::env::temp_dir()],
        crate::script::report_bridge::LiveAudioFacts::default(),
    );
    assert!(!pf.items.is_empty());
    // No interface open: the buffer advisor must not claim a pass.
    assert!(
        pf.items
            .iter()
            .any(|i| i.id == "asio_buffer_advisor"
                && i.status == rr_diagnostics::CheckStatus::Unknown)
    );
}

use super::*;
use crate::timecode::tc_settings::UbitsSource;

fn engine(tag: &str) -> (DesktopEngine, std::path::PathBuf) {
    let mut e = DesktopEngine::new();
    let dir = std::env::temp_dir().join(format!("rr-tc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    e.set_storage_paths(dir.display().to_string(), None)
        .expect("paths");
    e.allow_offline_record = true;
    (e, dir)
}

#[test]
fn custom_tc_and_user_bits_reach_the_file_and_the_report() {
    let (mut e, dir) = engine("file");
    e.tc_action(&TcAction::Set {
        tc: "23:59:00:00".into(),
    })
    .expect("set");
    assert_eq!(e.state.tc_mode, TcMode::FreeRun);
    let ubits = UbitsConfig {
        source: UbitsSource::Custom,
        custom: "de ad be ef".into(),
        ..UbitsConfig::default()
    };
    e.set_tc_config(TcMode::FreeRun, ubits).expect("config");
    assert_eq!(e.state.user_bits, "DE AD BE EF");

    e.start_record().expect("rec");
    let locked = e.tc_action(&TcAction::SetToNow).expect_err("locked");
    assert!(locked.contains("Live-Roll Lock"), "{locked}");
    std::thread::sleep(Duration::from_millis(60));
    e.stop_record().expect("stop");

    let take = e.state.takes[0].clone();
    assert!(take.tc_start.starts_with("23:59:0"), "{}", take.tc_start);
    let meta = rr_bwf::read_metadata(take.file_path.as_deref().expect("path")).expect("meta");
    assert_eq!(meta.ixml.expect("ixml").ubits, "DE AD BE EF");
    // 23:59:00:00 at 23.976 is past 86,400 real seconds; it must not wrap to 00:00:26.
    let tr = meta.bext.expect("bext").time_reference;
    assert!(tr >= 86_340 * 24 * 2002, "{tr}");

    let csv = crate::script::report_bridge::export_roll_report(&e.state, "csv").expect("csv");
    assert!(csv.preview.contains("DE AD BE EF"), "{}", csv.preview);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bad_input_is_refused_with_a_reason() {
    let (mut e, dir) = engine("bad");
    for tc in ["25:00:00:00", "01:00:00:24", "nope", ""] {
        let r = e.tc_action(&TcAction::Set { tc: tc.into() });
        assert!(r.is_err(), "{tc}");
    }
    assert_eq!(e.state.tc_mode, TcMode::FollowLtc);
    let ubits = UbitsConfig {
        custom: "12".into(),
        ..UbitsConfig::default()
    };
    assert!(e.set_tc_config(TcMode::RecRun, ubits).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn actions_decode_from_the_ui_shape() {
    let j = |s: &str| serde_json::from_str::<TcAction>(s).expect("json");
    assert_eq!(
        j(r#"{"kind":"set","tc":"01:00:00:00"}"#),
        TcAction::Set {
            tc: "01:00:00:00".into()
        }
    );
    assert_eq!(j(r#"{"kind":"set_to_now"}"#), TcAction::SetToNow);
    assert_eq!(
        j(r#"{"kind":"nudge","frames":-1}"#),
        TcAction::Nudge { frames: -1 }
    );
    assert_eq!(j(r#"{"kind":"jam"}"#), TcAction::Jam);
}

#[test]
fn ltc_at_another_rate_is_called_out_only_while_it_matters() {
    let (mut e, dir) = engine("rate");
    let warned = |e: &DesktopEngine| e.state.banners.iter().any(|b| b.code == "FPS_MISMATCH");
    e.warn_about_ltc_rate(Some(FrameRate::Fps24));
    assert!(warned(&e));
    let b = e.state.banners.iter().find(|b| b.code == "FPS_MISMATCH");
    assert!(b.is_some_and(|b| b.message.contains("LTC runs at 24, the project at 23.976")));
    e.warn_about_ltc_rate(None);
    assert!(!warned(&e));
    e.set_tc_config(TcMode::TimeOfDay, UbitsConfig::default())
        .expect("mode");
    e.warn_about_ltc_rate(Some(FrameRate::Fps24));
    assert!(!warned(&e), "nothing follows the LTC");
    let _ = std::fs::remove_dir_all(dir);
}

/// A crash soon after the clock changed must still find it: it used to be saved every 30 s only.
#[test]
fn a_clock_with_a_new_source_is_saved_at_once() {
    let mut e = DesktopEngine::new();
    e.set_tc_config(TcMode::FreeRun, UbitsConfig::default())
        .expect("mode");
    let before = e.tc.source();
    e.tc_saved_at = Some((Instant::now(), before));
    assert!(!e.tc_save_due());
    e.tc_saved_at = Some((Instant::now(), None));
    assert!(e.tc_save_due(), "it was saved before there was a clock");
}

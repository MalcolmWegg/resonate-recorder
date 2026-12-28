use rr_reports::{render_reaper_rpp, ProductionInfo, ReportTakeEntry, RollReportData};
use rr_timecode::FrameRate;

fn take(name: &str, at_sec: u64, filename: &str) -> ReportTakeEntry {
    ReportTakeEntry {
        project: "Resonate Feature".into(),
        roll: "S001".into(),
        scene: "12A".into(),
        take: name.into(),
        tc_start: String::new(),
        tc_end: String::new(),
        user_bits: String::new(),
        duration_secs: 1.0,
        duration_tc: "00:00:01:00".into(),
        time_reference_samples: at_sec * 48_000,
        duration_frames: 48_000,
        circled: false,
        wild_track: false,
        false_take: false,
        ltc_free_run: false,
        driver_auto_reset: false,
        notes: String::new(),
        file_uid: String::new(),
        sample_rate: 48_000,
        bit_depth: 24,
        channels: 2,
        filename: filename.into(),
        source_path: filename.into(),
        sha256_hex: String::new(),
        verified_mirror: true,
        tracks: Vec::new(),
        cues: Vec::new(),
    }
}

#[test]
fn a_reaper_session_has_the_takes_at_their_time_and_the_false_one_muted() {
    let mut bad = take("T02", 3660, "FalseTakes/12A_T02_FALSE.WAV");
    bad.false_take = true;
    let roll = RollReportData {
        production: ProductionInfo::default(),
        tracks: Vec::new(),
        takes: vec![take("T01", 3600, "12A_T01.WAV"), bad],
    };
    assert_eq!((roll.good_take_count(), roll.false_take_count()), (1, 1));

    let rpp = render_reaper_rpp(&roll).expect("render RPP");
    assert!(rpp.starts_with("<REAPER_PROJECT"));
    assert!(rpp.contains("SAMPLERATE 48000"));
    assert!(rpp.contains("POSITION 3600.000000"));
    assert!(rpp.contains("POSITION 3660.000000"));
    assert!(rpp.contains("MUTE 1 0"));
    assert!(rpp.contains("FalseTakes/12A_T02_FALSE.WAV"));
}

#[test]
fn drop_frame_durations_skip_the_dropped_numbers() {
    let df = |secs: f64| rr_reports::format_duration_tc(secs, FrameRate::Fps29_97Df);
    assert_eq!(df(600.0), "00:10:00;00");
    assert_eq!(df(3600.0), "01:00:00;00");
    assert_eq!(df(60.06), "00:01:00;02");
    let ndf = rr_reports::format_duration_tc(25.0 * 3600.0 + 1.5, FrameRate::Fps24);
    assert_eq!(ndf, "25:00:01:12");
}

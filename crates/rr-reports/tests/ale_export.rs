use rr_reports::{
    render_avid_ale, ProductionInfo, ReportTakeEntry, ReportTrackInfo, RollReportData,
};
use rr_timecode::FrameRate;

#[test]
fn ale_export_conforms_to_avid_media_composer_structure() {
    let tracks = vec![
        ReportTrackInfo {
            channel_index: 1,
            name: "Mix L".into(),
            is_mix: true,
        },
        ReportTrackInfo {
            channel_index: 2,
            name: "Mix R".into(),
            is_mix: true,
        },
        ReportTrackInfo {
            channel_index: 3,
            name: "Boom 1".into(),
            is_mix: false,
        },
    ];
    let roll = RollReportData {
        production: ProductionInfo {
            production_name: "Broadcast Special".into(),
            roll: "S003".into(),
            fps: FrameRate::Fps29_97Df,
            sample_rate: 48_000,
            bit_depth: 24,
            ..ProductionInfo::default()
        },
        tracks: tracks.clone(),
        takes: vec![ReportTakeEntry {
            project: "Broadcast Special".into(),
            roll: "S003".into(),
            scene: "22A".into(),
            take: "T01".into(),
            tc_start: "10:00:00;00".into(),
            tc_end: "10:01:00;00".into(),
            user_bits: "12 22 26 00".into(),
            duration_secs: 60.0,
            duration_tc: "00:01:00;00".into(),
            time_reference_samples: 1_728_000_000,
            duration_frames: 2_880_000,
            circled: true,
            wild_track: false,
            false_take: false,
            ltc_free_run: true,
            driver_auto_reset: false,
            notes: "Clean\twith tab".into(),
            file_uid: "ale-uid-1".into(),
            sample_rate: 48_000,
            bit_depth: 24,
            channels: 3,
            filename: "22A_T01.WAV".into(),
            source_path: "S003/22A_T01.WAV".into(),
            sha256_hex: "c".repeat(64),
            verified_mirror: true,
            tracks,
            cues: Vec::new(),
        }],
    };

    let ale = render_avid_ale(&roll).expect("render ALE");
    assert!(ale.starts_with("Heading\r\nFIELD_DELIM\tTABS\r\n"));
    assert!(ale.contains("AUDIO_FORMAT\t48kHz\r\n"));
    assert!(ale.contains("FPS\t29.97\r\n"));
    let mut cd = roll.clone();
    cd.production.sample_rate = 44_100;
    let cd = render_avid_ale(&cd).expect("render ALE");
    assert!(cd.contains("AUDIO_FORMAT\t44.1kHz\r\n"));

    let col_marker = ale.find("Column\r\n").expect("Column section");
    let data_marker = ale.find("Data\r\n").expect("Data section");
    let col_line = ale[col_marker + "Column\r\n".len()..]
        .lines()
        .next()
        .expect("column line");
    let data_line = ale[data_marker + "Data\r\n".len()..]
        .lines()
        .next()
        .expect("data line");

    let cols: Vec<&str> = col_line.split('\t').collect();
    let vals: Vec<&str> = data_line.split('\t').collect();
    assert_eq!(
        cols.len(),
        vals.len(),
        "ALE data row must match column count"
    );
    assert!(cols.contains(&"Trk1") && cols.contains(&"Trk3"));
    assert_eq!(vals[0], "22A_T01.WAV");
    assert_eq!(vals[1], "A123");
    assert_eq!(vals[2], "10:00:00;00");
    assert!(vals[12].contains("[LTC FREE-RUN]"));
    assert!(vals[12].contains("Clean with tab"));
}

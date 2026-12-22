use rr_reports::{
    render_sound_report_csv, ProductionInfo, ReportTakeEntry, RollReportData, CSV_HEADER,
};
use rr_timecode::FrameRate;

#[test]
fn csv_exports_all_columns_rfc4180_escaping_and_false_takes() {
    let roll = RollReportData {
        production: ProductionInfo {
            production_name: "Harbor, \"Night\" Shoot".into(),
            roll: "S002".into(),
            fps: FrameRate::Fps23_976,
            ..ProductionInfo::default()
        },
        tracks: Vec::new(),
        takes: vec![
            ReportTakeEntry {
                project: "Harbor, \"Night\" Shoot".into(),
                roll: "S002".into(),
                scene: "14B".into(),
                take: "T01".into(),
                tc_start: "02:10:00:00".into(),
                tc_end: "02:11:15:12".into(),
                user_bits: "12 22 26 00".into(),
                duration_secs: 75.5,
                duration_tc: "00:01:15:12".into(),
                time_reference_samples: 374_400_000,
                duration_frames: 3_624_000,
                circled: true,
                wild_track: false,
                false_take: false,
                ltc_free_run: false,
                driver_auto_reset: false,
                notes: "Plane overhead, \"good\" alt".into(),
                file_uid: "uid-01".into(),
                sample_rate: 48_000,
                bit_depth: 24,
                channels: 8,
                filename: "14B_T01.WAV".into(),
                source_path: "14B_T01.WAV".into(),
                sha256_hex: "a".repeat(64),
                verified_mirror: true,
                tracks: Vec::new(),
                cues: Vec::new(),
            },
            ReportTakeEntry {
                project: "Harbor, \"Night\" Shoot".into(),
                roll: "S002".into(),
                scene: "14B".into(),
                take: "T02".into(),
                tc_start: "02:12:00:00".into(),
                tc_end: "02:12:05:00".into(),
                user_bits: "12 22 26 00".into(),
                duration_secs: 5.0,
                duration_tc: "00:00:05:00".into(),
                time_reference_samples: 380_160_000,
                duration_frames: 240_000,
                circled: false,
                wild_track: false,
                false_take: true,
                ltc_free_run: true,
                driver_auto_reset: true,
                notes: "Boom bumped\ncamera".into(),
                file_uid: "uid-02".into(),
                sample_rate: 48_000,
                bit_depth: 24,
                channels: 8,
                filename: "14B_T02.WAV".into(),
                source_path: "FalseTakes/14B_T02.WAV".into(),
                sha256_hex: "b".repeat(64),
                verified_mirror: true,
                tracks: Vec::new(),
                cues: Vec::new(),
            },
        ],
    };

    let csv = render_sound_report_csv(&roll).expect("render CSV");
    assert!(csv.starts_with(CSV_HEADER));
    assert!(csv.contains("\"Harbor, \"\"Night\"\" Shoot\""));
    assert!(csv.contains("\"Plane overhead, \"\"good\"\" alt\""));
    assert!(csv.contains("\"Boom bumped\ncamera\""));
    // Q21: False Take row present with TRUE flags
    assert!(csv.contains(",FALSE,FALSE,TRUE,TRUE,TRUE,"));
}

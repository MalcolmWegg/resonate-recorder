use std::fs;
use std::path::PathBuf;

use rr_bwf::{
    mark_false_take, BextChunk, BwfWriter, IxmlMetadata, SampleFormat, TrackFunction, TrackInfo,
    WavFormat, WriterConfig,
};
use rr_reports::{
    build_dit_wrap_pack, render_reaper_rpp, spawn_roll_report_job, PdfReportConfig, ProductionInfo,
    RollReportData, WrapPackConfig,
};
use rr_timecode::FrameRate;

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rr_reports_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_test_bwf(
    path: &std::path::Path,
    scene: &str,
    take: &str,
    time_ref_samples: u64,
    circled: bool,
    wild: bool,
    note: &str,
) {
    let ixml = IxmlMetadata {
        project: "Resonate Feature".into(),
        tape: "S001".into(),
        scene: scene.into(),
        take: take.into(),
        circled,
        wild_track: wild,
        note: note.into(),
        tracks: vec![
            TrackInfo {
                channel_index: 1,
                interleave_index: 1,
                name: "Mix L".into(),
                function: TrackFunction::Mix,
            },
            TrackInfo {
                channel_index: 2,
                interleave_index: 2,
                name: "Boom 1".into(),
                function: TrackFunction::Iso,
            },
        ],
        ..IxmlMetadata::default()
    };
    let bext = BextChunk {
        time_reference: time_ref_samples,
        ..BextChunk::default()
    };

    let format = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("valid wav format");
    let cfg = WriterConfig::new(format, bext, ixml);
    let mut writer = BwfWriter::create(path, cfg).expect("create BWF");
    // Write 1.0 second of 48kHz 2ch audio
    let block = vec![0.1f32; 48_000 * 2];
    writer.write_interleaved_f32(&block).expect("write frames");
    writer.finalize().expect("finalize BWF");
}

#[test]
fn end_to_end_bwf_scan_rpp_background_bundle_and_dit_wrap_pack() {
    let root = temp_test_dir("wrap_pack");
    let roll_dir = root.join("S001");
    fs::create_dir_all(&roll_dir).expect("roll dir");

    let t1 = roll_dir.join("12A_T01.WAV");
    let t2 = roll_dir.join("12A_T02.WAV");
    let t3 = roll_dir.join("12A_WILD_T01.WAV");

    write_test_bwf(&t1, "12A", "T01", 48_000 * 3600, true, false, "Hero take");
    write_test_bwf(
        &t2,
        "12A",
        "T02",
        48_000 * 3660,
        false,
        false,
        "False start",
    );
    write_test_bwf(&t3, "12A", "T01", 48_000 * 3720, false, true, "Room tone");

    // Mark T02 as False Take (moves to S001/FalseTakes/12A_T02_FALSE.WAV & tags iXML FALSE_TAKE=TRUE)
    let moved_false =
        mark_false_take(&t2, "RR01", "2026-12-13", "22:00:00", 1, "UTC").expect("mark false take");
    assert!(moved_false.exists());

    // Add a sidecar .srt transcript to prove DIT Wrap Pack includes transcripts
    fs::write(
        roll_dir.join("12A_T01.srt"),
        "1\n00:00:00,000 --> 00:00:01,000\nAction!\n",
    )
    .expect("write srt");

    let prod = ProductionInfo {
        production_name: "Resonate Feature".into(),
        roll: "S001".into(),
        date: "2026-12-13".into(),
        sound_mixer: "Malcolm".into(),
        boom_op: "Alex".into(),
        fps: FrameRate::Fps23_976,
        sample_rate: 48_000,
        bit_depth: 24,
        ..ProductionInfo::default()
    };

    let report = RollReportData::from_bwf_dir(prod, &roll_dir).expect("scan BWF dir");
    assert_eq!(report.takes.len(), 3);
    assert_eq!(report.good_take_count(), 2);
    assert_eq!(report.false_take_count(), 1);
    assert_eq!(report.tracks.len(), 2);
    assert!(report.takes[0].circled);
    assert!(report.takes[1].false_take);
    assert!(report.takes[2].wild_track);

    // Verify REAPER .RPP placement and False Take muting
    let rpp = render_reaper_rpp(&report).expect("render RPP");
    assert!(rpp.starts_with("<REAPER_PROJECT"));
    assert!(rpp.contains("SAMPLERATE 48000"));
    assert!(rpp.contains("POSITION 3600.000000"));
    assert!(rpp.contains("POSITION 3660.000000"));
    assert!(rpp.contains("MUTE 1 0"));
    assert!(rpp.contains("FalseTakes/12A_T02_FALSE.WAV"));

    // Verify background thread report bundle generation
    let bg_out = root.join("bg_reports");
    let job = spawn_roll_report_job(report.clone(), PdfReportConfig::default(), bg_out)
        .expect("spawn job");
    let bundle = job.join().expect("join background report job");
    assert!(bundle.pdf_path.exists());
    assert!(bundle.csv_path.exists());
    assert!(bundle.ale_path.exists());
    assert!(bundle.rpp_path.exists());

    // Verify 1-Click DIT Wrap Pack with Poly -> Mono split + MHL/SHA-256 read-back verification
    let wrap_cfg = WrapPackConfig {
        roll_source_dir: roll_dir.clone(),
        output_parent_dir: root.clone(),
        created_utc: "2026-12-13T22:00:00Z".into(),
        pdf_config: PdfReportConfig::default(),
        include_mono_split: true,
    };
    let receipt = build_dit_wrap_pack(&report, &wrap_cfg).expect("build DIT wrap pack");
    assert!(receipt.dit_verified);
    assert_eq!(receipt.summary_badge, "✓ 100% DIT VERIFIED");
    assert_eq!(receipt.wav_count, 3);
    assert_eq!(receipt.mono_wav_count, 6); // 3 stereo poly WAVs -> 6 mono ISO WAVs
    assert_eq!(receipt.transcript_count, 1);
    assert_eq!(receipt.verified_file_count, 3 + 6 + 1 + 4); // WAV + mono + srt + 4 reports
    assert!(receipt.mhl_path.exists());
    assert!(receipt.sha256_path.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn report_builds_cleanly_from_sqlite_take_records() {
    use rr_reports::{crate_name, render_sound_report_csv, ReportTrackInfo};
    use rr_storage::TakeRecord;

    assert_eq!(crate_name(), "rr-reports");
    let rec = TakeRecord {
        file_uid: "db-uid-1".into(),
        roll: "S004".into(),
        scene: "9A".into(),
        take: "T01".into(),
        tc_start: "04:00:00:00".into(),
        tc_end: "04:00:10:00".into(),
        duration_frames: 480_000,
        sample_rate: 48_000,
        channels: 2,
        circled: true,
        wild_track: false,
        false_take: false,
        notes: "LTC FREE-RUN recovery".into(),
        relative_path: "S004/9A_T01.WAV".into(),
        sha256_hex: "f".repeat(64),
        verified_mirror: true,
        mirror_failed: false,
        track_names: vec!["BOOM".into()],
        edit_owed: true,
        moving: String::new(),
        new_name: String::new(),
    };
    let prod = ProductionInfo {
        production_name: "SQLite Project".into(),
        roll: "S004".into(),
        fps: FrameRate::Fps23_976,
        ..ProductionInfo::default()
    };
    let tracks = vec![ReportTrackInfo {
        channel_index: 1,
        name: "Mix L".into(),
        is_mix: true,
    }];
    let data = RollReportData::from_take_records(prod, tracks, &[rec]);
    assert_eq!(data.takes.len(), 1);
    assert!(data.takes[0].ltc_free_run);
    let csv = render_sound_report_csv(&data).expect("render CSV from TakeRecord");
    assert!(csv.contains("9A_T01.WAV"));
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

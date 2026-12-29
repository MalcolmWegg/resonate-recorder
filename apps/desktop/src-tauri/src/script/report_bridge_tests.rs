use super::*;
use crate::cart::types::TakeDto;
use rr_bwf::{
    BextChunk, BwfWriter, IxmlMetadata, SampleFormat, SpeedInfo, TrackInfo, WavFormat, WriterConfig,
};

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-report-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

/// 10.01 s (300 frames) of a 29.97 DF take that starts at 10:00:00;28.
fn drop_frame_take(dir: &Path) -> TakeDto {
    let path = dir.join("1_T01.WAV");
    let tr = tc_str_to_samples("10:00:00;28", "29.97 DF", 48_000).expect("tr");
    let bext = BextChunk {
        time_reference: tr,
        ..BextChunk::default()
    };
    let ixml = IxmlMetadata {
        speed: SpeedInfo {
            timecode_rate: "30000/1001".into(),
            timecode_flag: Some("DF".into()),
            sample_rate: 48_000,
        },
        tracks: vec![TrackInfo {
            channel_index: 1,
            interleave_index: 1,
            name: "LAV MARY".into(),
            function: TrackFunction::Iso,
        }],
        ..IxmlMetadata::default()
    };
    let fmt = WavFormat::new(1, 48_000, SampleFormat::Pcm24).expect("fmt");
    let mut w = BwfWriter::create(&path, WriterConfig::new(fmt, bext, ixml)).expect("create");
    w.write_interleaved_f32(&vec![0.1; 480_480]).expect("write");
    w.finalize().expect("finalize");
    TakeDto {
        tc_start: "10:00:00;28".into(),
        duration_secs: 10.01,
        track_count: 1,
        file_path: Some(path.to_string_lossy().into_owned()),
        ..crate::cart::seed::test_take()
    }
}

#[test]
fn a_report_is_a_file_next_to_the_takes_on_both_drives() {
    let base = temp("save");
    let (main, backup) = (base.join("main"), base.join("backup"));
    for d in [&main, &backup] {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    let state = crate::cart::engine_bridge::DesktopEngine::new().state;
    for format in ["pdf", "csv", "ale", "rpp"] {
        let r = save_roll_report(&state, "S001", format, &[main.clone(), backup.clone()])
            .expect(format);
        let path = PathBuf::from(&r.filename);
        assert!(path.starts_with(main.join("S001")), "{}", r.filename);
        let bytes = std::fs::read(&path).expect("on the main drive");
        assert_eq!(bytes.len(), r.byte_len);
        let copy = backup.join("S001").join(path.file_name().expect("name"));
        assert!(bytes == std::fs::read(copy).expect("on the backup drive"));
    }
    let gone = base.join("not-connected");
    assert!(save_roll_report(&state, "S001", "csv", std::slice::from_ref(&gone)).is_err());
    assert!(!gone.exists());
    // One of two drives is missing: the file is there, and the operator hears about the other.
    let r = save_roll_report(&state, "S001", "csv", &[main.clone(), gone.clone()]).expect("main");
    assert!(r.not_saved.is_some_and(|m| m.contains("not-connected")));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_take_is_reported_with_its_own_rate_tracks_and_roll() {
    let dir = temp("own");
    let mut state = crate::cart::engine_bridge::DesktopEngine::new().state;
    let old_roll = TakeDto {
        roll: "S000".into(),
        filename: "OLD.WAV".into(),
        ..crate::cart::seed::test_take()
    };
    state.takes = vec![drop_frame_take(&dir), old_roll];
    // Changed after the take: next scene, other camera.
    state.fps = "25".into();
    state.bit_depth = 32;
    state.tracks[0].name = "LAV JOHN".into();

    let ale = export_roll_report(&state, "ale").expect("ale").preview;
    assert!(
        ale.contains("10:00:00;28\t10:00:10;28\t00:00:10;00"),
        "{ale}"
    );
    assert!(
        ale.contains("LAV MARY") && !ale.contains("LAV JOHN"),
        "{ale}"
    );
    assert!(ale.contains("48000\t24\t"), "{ale}");
    assert!(!ale.contains("OLD.WAV"), "takes of another roll: {ale}");

    let rpp = export_roll_report(&state, "rpp").expect("rpp").preview;
    let secs = tc_str_to_samples("10:00:00;28", "29.97 DF", 48_000).expect("tr") as f64 / 48_000.0;
    assert!(rpp.contains(&format!("POSITION {secs:.6}")), "{rpp}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_report_runs_in_recording_order_and_any_roll_can_be_asked_for() {
    let mut state = crate::cart::engine_bridge::DesktopEngine::new().state;
    let take = |roll: &str, n: u32| TakeDto {
        roll: roll.into(),
        take: n,
        id: format!("{roll}-{n}"),
        filename: format!("{roll}_T{n:02}.WAV"),
        track_names: vec!["LAV MARY".into()],
        ..crate::cart::seed::test_take()
    };
    state.roll = "S002".into();
    // Newest first, as the app keeps them.
    state.takes = vec![take("S002", 1), take("S001", 2), take("S001", 1)];
    let base = temp("order");
    let r = save_roll_report(&state, "S001", "csv", std::slice::from_ref(&base)).expect("report");
    let at = |s: &str| r.preview.find(s);
    assert!(at("S001_T01.WAV") < at("S001_T02.WAV") && at("S001_T01.WAV").is_some());
    assert!(at("S002_T01.WAV").is_none());
    let bytes = std::fs::read(&r.filename).expect("file");
    assert!(
        bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
        "Excel needs the mark for accents"
    );
    let ale = export_roll_report(&state, "ale").expect("ale").preview;
    assert!(
        ale.contains("LAV MARY"),
        "names of a take whose file is gone: {ale}"
    );
    let _ = std::fs::remove_dir_all(base);
}

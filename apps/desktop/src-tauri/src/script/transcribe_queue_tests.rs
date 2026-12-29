use super::*;

/// Whisper counts real seconds; at 23.976 the timecode falls behind them by 1.2 s in 20 min.
#[test]
fn a_line_20_minutes_in_has_the_timecode_of_the_file() {
    let mut job = TranscribeJob {
        wav: PathBuf::new(),
        take_id: String::new(),
        roll: String::new(),
        scene: String::new(),
        take: 1,
        tc_start: "10:00:00:00".into(),
        fps: "23.976".into(),
    };
    assert_eq!(job.timecode_at(1_201.2).as_deref(), Some("10:20:00:00"));
    assert_eq!(job.timecode_at(0.5).as_deref(), Some("10:00:00:11"));
    job.fps = "25".into();
    assert_eq!(job.timecode_at(1_200.0).as_deref(), Some("10:20:00:00"));
    job.tc_start = "23:59:59:00".into();
    assert_eq!(job.timecode_at(2.0).as_deref(), Some("00:00:01:00"));
}

#[test]
fn every_new_take_gets_a_transcript_once() {
    let dir = std::env::temp_dir().join(format!("rr-tq-new-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut e = DesktopEngine::new();
    assert!(TranscribeJob::for_newest(&e.state).is_none());
    let mut take = crate::cart::seed::test_take();
    let wav = dir.join("14_T01.WAV");
    take.file_path = Some(wav.display().to_string());
    e.state.takes.insert(0, take);
    let job = TranscribeJob::for_newest(&e.state).expect("queued");
    assert_eq!(
        (job.wav.as_path(), job.fps),
        (wav.as_path(), e.state.fps.clone())
    );
    std::fs::write(sidecar_path(&wav), "{}").expect("transcript");
    assert!(TranscribeJob::for_newest(&e.state).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_take_that_went_to_another_roll_is_found_again() {
    let dir = std::env::temp_dir().join(format!("rr-tq-moved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut e = DesktopEngine::new();
    let mut take = crate::cart::seed::test_take();
    take.file_path = Some(dir.join("old.WAV").display().to_string());
    e.state.takes.insert(0, take);
    let mut job = TranscribeJob::for_newest(&e.state).expect("queued");
    let new = dir.join("new.WAV");
    std::fs::write(&new, "").expect("file");
    e.state.takes[0].file_path = Some(new.display().to_string());
    find_again(&mut job, &Mutex::new(e));
    assert_eq!(job.wav, new);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sidecar_sits_next_to_the_take() {
    let p = sidecar_path(Path::new("/rolls/S001/14_T03.WAV"));
    assert_eq!(p, PathBuf::from("/rolls/S001/14_T03.transcript.json"));
}

#[test]
fn saved_transcripts_round_trip() {
    let dir = std::env::temp_dir().join(format!("rr-tq-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let wav = dir.join("14_T01.WAV");
    let ev = TranscriptReadyEvent {
        take_id: "t1".into(),
        roll: "S001".into(),
        scene: "14".into(),
        take: 1,
        text: "hello".into(),
        model_id: "base.en".into(),
        segments: vec![],
    };
    let _ = std::fs::write(
        sidecar_path(&wav),
        serde_json::to_string(&ev).unwrap_or_default(),
    );
    let take = TakeDto {
        id: "t1".into(),
        scene: "14".into(),
        take: 1,
        roll: "S001".into(),
        tc_start: "01:00:00:00".into(),
        duration_secs: 1.0,
        duration_tc: "00:00:01".into(),
        track_count: 2,
        circled: false,
        wild_track: false,
        false_take: false,
        notes: String::new(),
        filename: "14_T01.WAV".into(),
        file_path: Some(wav.display().to_string()),
        verified: false,
        track_names: Vec::new(),
        sample_rate: None,
        sha256: None,
        mirror_verified: None,
        backup_path: None,
        edit_owed: false,
        moving: None,
        new_name: None,
    };
    let got = load_saved(&[take]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].take_id, "t1");
}

/// Written before words had their own timecode: worked out at the frame rate of the file.
#[test]
fn words_of_an_older_transcript_get_the_timecode_of_the_file() {
    let dir = std::env::temp_dir().join(format!("rr-tq-old-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let wav = dir.join("14_T01.WAV");
    let fmt = rr_bwf::WavFormat::new(1, 48_000, rr_bwf::SampleFormat::Pcm24).expect("format");
    let mut ixml = rr_bwf::IxmlMetadata::default();
    ixml.speed.timecode_rate = "24000/1001".into();
    let cfg = rr_bwf::WriterConfig::new(fmt, rr_bwf::BextChunk::default(), ixml);
    let w = rr_bwf::BwfWriter::create(&wav, cfg).expect("wav");
    w.finalize().expect("closed");
    let old = r#"{"takeId":"t1","roll":"R","scene":"14","take":1,"text":"hi","modelId":"m",
        "segments":[{"startSec":0.0,"endSec":1202.0,"timecode":"10:00:00:00","text":"hi",
        "confidence":1.0,"words":[{"startSec":1201.2,"endSec":1201.5,"text":"hi"}]}]}"#;
    std::fs::write(sidecar_path(&wav), old).expect("transcript");
    let mut take = crate::cart::seed::test_take();
    take.file_path = Some(wav.display().to_string());
    take.tc_start = "10:00:00:00".into();
    let got = load_saved(&[take]);
    let _ = std::fs::remove_dir_all(&dir);
    let tc = got[0].segments[0].words[0].timecode.as_deref();
    assert_eq!(tc, Some("10:20:00:00"));
}

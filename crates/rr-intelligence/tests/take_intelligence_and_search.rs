use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rr_intelligence::{
    load_project_transcripts, parse_whisper_timestamped_lines, resolve_intelligence_dir,
    DeterministicTranscriptBackend, TranscriptOutcome, TranscriptSearchIndex, TranscriptWorker,
    TranscriptionJob, WhisperCliBackend,
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr_m7_{tag}_{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn whisper_worker_dpc_pause_nda_storage_and_q55_search() {
    let root = temp_dir("whisper_worker");
    let roll_s001 = root.join("S001");
    let roll_s002 = root.join("S002");
    fs::create_dir_all(&roll_s001).unwrap();
    fs::create_dir_all(&roll_s002).unwrap();
    let wav1 = roll_s001.join("42A_T01.WAV");
    let wav2 = roll_s002.join("43_T01.WAV");
    fs::write(&wav1, b"stub-wav-1").unwrap();
    fs::write(&wav2, b"stub-wav-2").unwrap();

    let backend = Arc::new(DeterministicTranscriptBackend::new(vec![
        (1.0, 3.5, "Do not open the vault door yet.".into()),
        (4.0, 6.2, "Sarah check the perimeter roof.".into()),
    ]));
    let worker = TranscriptWorker::start(backend).unwrap();

    // Verify DPC > 1.0ms auto-pause holds queued work until DPC recovers.
    worker.update_dpc_latency_us(1_500);
    assert!(worker.is_dpc_paused());
    worker.enqueue(TranscriptionJob {
        take_id: "take-s001-42a-01".into(),
        roll: "S001".into(),
        scene: "42A".into(),
        take: 1,
        wav_path: wav1.clone(),
        start_timecode: "01:18:24:00".into(),
        model_id: "base.en".into(),
        language: "en".into(),
        project_dir: Some(root.clone()),
        export_dir: Some(roll_s001.clone()),
    });
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        worker.pending_count(),
        1,
        "worker must stay paused when DPC > 1ms"
    );

    // Verify recording-active also yields even after DPC recovers.
    worker.set_recording_active(true);
    worker.update_dpc_latency_us(220);
    assert!(!worker.is_dpc_paused());
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        worker.pending_count(),
        1,
        "worker must yield while recording"
    );

    // Stop recording -> background worker processes immediately.
    worker.set_recording_active(false);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut outcomes = Vec::new();
    while Instant::now() < deadline {
        outcomes.extend(worker.drain_outcomes());
        if !outcomes.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(outcomes.len(), 1);

    let (t1, nda_path, srt_path, txt_path) = match outcomes.remove(0) {
        TranscriptOutcome::Completed {
            transcript,
            nda_json_path,
            srt_path,
            txt_path,
        } => (*transcript, nda_json_path, srt_path, txt_path),
        TranscriptOutcome::Degraded { reason, .. } => panic!("unexpected degrade: {reason}"),
    };

    // Q54 Strict Studio NDA: persisted strictly inside <project>/.resonate/intelligence/.
    let nda_path = nda_path.expect("NDA json path must exist");
    assert!(nda_path.starts_with(resolve_intelligence_dir(&root)));
    assert!(nda_path.is_file());

    // .srt and .txt exported cleanly.
    let srt = fs::read_to_string(srt_path.expect("srt path")).unwrap();
    assert!(srt.contains("00:00:01,000 --> 00:00:03,500"));
    assert!(srt.contains("vault door"));
    let txt = fs::read_to_string(txt_path.expect("txt path")).unwrap();
    assert!(txt.contains("01:18:25:00"));

    // Enqueue a second take on Roll S002 to prove Q55 Active Roll vs All Rolls search scope.
    let backend2 = Arc::new(DeterministicTranscriptBackend::new(vec![(
        2.0,
        4.0,
        "The vault door is already unlocked.".into(),
    )]));
    let worker2 = TranscriptWorker::start(backend2).unwrap();
    worker2.enqueue(TranscriptionJob {
        take_id: "take-s002-43-01".into(),
        roll: "S002".into(),
        scene: "43".into(),
        take: 1,
        wav_path: wav2,
        start_timecode: "02:05:10:00".into(),
        model_id: "base.en".into(),
        language: "en".into(),
        project_dir: Some(root.clone()),
        export_dir: Some(roll_s002),
    });
    let deadline2 = Instant::now() + Duration::from_secs(3);
    let mut out2 = Vec::new();
    while Instant::now() < deadline2 {
        out2.extend(worker2.drain_outcomes());
        if !out2.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(out2.len(), 1);
    let t2 = match out2.remove(0) {
        TranscriptOutcome::Completed { transcript, .. } => *transcript,
        TranscriptOutcome::Degraded { reason, .. } => panic!("unexpected degrade: {reason}"),
    };

    // Reload from project NDA storage and build search index.
    let loaded = load_project_transcripts(&root).unwrap();
    assert_eq!(loaded.len(), 2);
    let mut index = TranscriptSearchIndex::new();
    index.upsert(t1);
    index.upsert(t2);

    // Q55: active roll S001 returns only S001 hit; all_rolls returns both S001 & S002.
    let s001_hits = index.search("vault door", Some("S001"), false);
    assert_eq!(s001_hits.len(), 1);
    assert_eq!(s001_hits[0].roll, "S001");
    assert_eq!(s001_hits[0].timecode, "01:18:25:00");

    let all_hits = index.search("vault door", Some("S001"), true);
    assert_eq!(all_hits.len(), 2);

    worker.shutdown();
    worker2.shutdown();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn whisper_cli_degrades_gracefully_and_parses_timestamped_stdout() {
    let root = temp_dir("whisper_cli_degrade");
    let backend = Arc::new(WhisperCliBackend::new(
        root.join("missing-whisper-cli"),
        root.join("models"),
    ));
    let worker = TranscriptWorker::start(backend).unwrap();
    worker.enqueue(TranscriptionJob {
        take_id: "take-degrade".into(),
        roll: "S001".into(),
        scene: "1".into(),
        take: 1,
        wav_path: root.join("none.wav"),
        start_timecode: "01:00:00:00".into(),
        model_id: "base.en".into(),
        language: "en".into(),
        project_dir: None,
        export_dir: None,
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut outcomes = Vec::new();
    while Instant::now() < deadline {
        outcomes.extend(worker.drain_outcomes());
        if !outcomes.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(matches!(
        outcomes.first(),
        Some(TranscriptOutcome::Degraded { .. })
    ));

    let sample_stdout = "\
[00:00:01.250 --> 00:00:03.900]   Sound speeds, camera rolling.
[00:00:05.000 --> 00:00:08.100]   Marker on frame forty two.
";
    let segs = parse_whisper_timestamped_lines(sample_stdout, "01:10:00:00");
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].timecode, "01:10:01:00");
    assert_eq!(segs[1].timecode, "01:10:05:00");
    assert!(segs[0].text.contains("Sound speeds"));

    worker.shutdown();
    let _ = fs::remove_dir_all(&root);
}

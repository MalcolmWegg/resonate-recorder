//! Integration tests for portable `project.json` + SQLite WAL Take Log + `audit.jsonl`,
//! Snapshots + Recall Safe + Note Banks, and Place-by-Timecode Conform + Stitch + Poly->Mono.

use rr_bwf::{
    BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig,
};
use rr_storage::{
    append_audit_event, mirror_project_state, place_by_timecode_merge, recall_snapshot,
    split_poly_to_mono, stitch_auto_split_parts, AuditEvent, NoteBank, ProjectManifest,
    ProjectTakeDb, RecallSafeMask, SessionSnapshot, TakeRecord,
};

#[test]
fn portable_project_db_wal_search_q55_and_mirror_swap() {
    let base = std::env::temp_dir().join(format!("rr-storage-projdb-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let prim_proj = base.join("primary/MyFilm");
    let back_proj = base.join("backup/MyFilm");

    let manifest = ProjectManifest::default_film("MyFilm");
    manifest.save_atomic(&prim_proj).unwrap();
    assert_eq!(ProjectManifest::load(&prim_proj).unwrap(), manifest);

    let db = ProjectTakeDb::open(&prim_proj).unwrap();
    db.upsert_take(&TakeRecord {
        file_uid: "uid-1".into(),
        roll: "S001".into(),
        scene: "12A".into(),
        take: "T01".into(),
        tc_start: "01:00:00:00".into(),
        tc_end: "01:00:30:00".into(),
        duration_frames: 48_000 * 30,
        sample_rate: 48_000,
        channels: 8,
        circled: true,
        wild_track: false,
        false_take: false,
        notes: "Plane overhead".into(),
        relative_path: "S001/12A_T01.WAV".into(),
        sha256_hex: "abc".into(),
        verified_mirror: true,
        mirror_failed: false,
        track_names: vec!["BOOM".into()],
        edit_owed: true,
        moving: String::new(),
        new_name: String::new(),
    })
    .unwrap();
    db.upsert_take(&TakeRecord {
        file_uid: "uid-2".into(),
        roll: "S002".into(),
        scene: "12A".into(),
        take: "T02".into(),
        tc_start: "02:00:00:00".into(),
        tc_end: "02:00:20:00".into(),
        duration_frames: 48_000 * 20,
        sample_rate: 48_000,
        channels: 8,
        circled: false,
        wild_track: false,
        false_take: false,
        notes: "Clean".into(),
        relative_path: "S002/12A_T02.WAV".into(),
        sha256_hex: "def".into(),
        verified_mirror: true,
        mirror_failed: false,
        track_names: vec!["BOOM".into()],
        edit_owed: true,
        moving: String::new(),
        new_name: String::new(),
    })
    .unwrap();

    // Q55: Scoped to active roll S001 vs All Rolls
    assert_eq!(db.search_takes("12A", Some("S001")).unwrap().len(), 1);
    assert_eq!(db.search_takes("12A", None).unwrap().len(), 2);

    append_audit_event(
        &prim_proj,
        &AuditEvent {
            timestamp_utc: "2026-12-13T21:00:00Z".into(),
            kind: "TAKE_STOP".into(),
            detail: "12A_T01 verified".into(),
        },
    )
    .unwrap();

    db.checkpoint_wal().unwrap();
    mirror_project_state(&prim_proj, &back_proj).unwrap();

    // Spare laptop swap: open directly from Backup drive!
    let back_db = ProjectTakeDb::open(&back_proj).unwrap();
    assert_eq!(back_db.search_takes("", None).unwrap().len(), 2);
    assert!(back_proj.join("audit.jsonl").exists());

    // Snapshots + Recall Safe + Note Bank
    let mut live = SessionSnapshot {
        id: "live".into(),
        name: "Live".into(),
        track_names: vec!["Boom 1".into()],
        input_routing: vec![Some(0)],
        scene: "12A".into(),
        roll: "S001".into(),
        meter_layout_preset: "List".into(),
    };
    let snap = SessionSnapshot {
        id: "cast-b".into(),
        name: "Cast B".into(),
        track_names: vec!["Lav Bob".into()],
        input_routing: vec![Some(3)],
        scene: "99".into(),
        roll: "S009".into(),
        meter_layout_preset: "Grid".into(),
    };
    recall_snapshot(
        &mut live,
        &snap,
        RecallSafeMask {
            protect_slate_metadata: true,
            ..RecallSafeMask::default()
        },
    );
    assert_eq!(live.track_names, vec!["Lav Bob"]);
    assert_eq!(live.scene, "12A"); // Protected by Recall Safe!

    let mut bank = NoteBank::default();
    bank.add_note("Boom shadow");
    assert!(bank.entries.contains(&"Boom shadow".to_string()));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn conform_place_by_timecode_stitch_and_poly_to_mono() {
    let base = std::env::temp_dir().join(format!("rr-storage-conform-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    // Create 2ch Cart Poly starting at TimeReference = 1000 (500 frames)
    let cart_path = base.join("cart.wav");
    {
        let fmt = WavFormat::new(2, 48_000, SampleFormat::Float32).unwrap();
        let bext = BextChunk {
            time_reference: 1_000,
            ..BextChunk::default()
        };
        let ixml = IxmlMetadata {
            project: "Film".into(),
            scene: "1".into(),
            take: "T01".into(),
            ..IxmlMetadata::default()
        };
        let mut w = BwfWriter::create(&cart_path, WriterConfig::new(fmt, bext, ixml)).unwrap();
        w.write_interleaved_f32(&vec![0.5_f32; 500 * 2]).unwrap();
        w.finalize().unwrap();
    }

    // Create 1ch external body-pack ISO starting 200 samples later (TimeReference = 1200, 500 frames)
    let iso_path = base.join("track_e.wav");
    {
        let fmt = WavFormat::new(1, 48_000, SampleFormat::Float32).unwrap();
        let bext = BextChunk {
            time_reference: 1_200,
            ..BextChunk::default()
        };
        let ixml = IxmlMetadata {
            project: "Film".into(),
            scene: "1".into(),
            take: "T01".into(),
            ..IxmlMetadata::default()
        };
        let mut w = BwfWriter::create(&iso_path, WriterConfig::new(fmt, bext, ixml)).unwrap();
        w.write_interleaved_f32(&vec![0.25_f32; 500]).unwrap();
        w.finalize().unwrap();
    }

    // Place-by-Timecode merge -> 3ch file spanning 700 frames (1000..1700)
    let merged = base.join("merged.wav");
    let rep = place_by_timecode_merge(&[cart_path.clone(), iso_path], &merged).unwrap();
    assert_eq!(rep.total_channels, 3);
    assert_eq!(rep.total_frames, 700);
    assert_eq!(rep.earliest_time_reference, 1_000);

    let mut r = BwfReader::open(&merged).unwrap();
    let mut pcm = Vec::new();
    let n = r.read_frames_f32(700, &mut pcm).unwrap();
    assert_eq!(n, 700);
    // Frame 0: cart=[0.5, 0.5], body-pack=0.0 (not started yet)
    assert!((pcm[0] - 0.5).abs() < 1e-5 && (pcm[2] - 0.0).abs() < 1e-5);
    // Frame 250: cart=[0.5, 0.5], body-pack=0.25 (aligned!)
    assert!((pcm[250 * 3] - 0.5).abs() < 1e-5 && (pcm[250 * 3 + 2] - 0.25).abs() < 1e-5);
    // Frame 600: cart=[0.0, 0.0], body-pack=0.25 (tail!)
    assert!((pcm[600 * 3] - 0.0).abs() < 1e-5 && (pcm[600 * 3 + 2] - 0.25).abs() < 1e-5);

    // Stitch two copies of cart_path -> 1000 frames
    let stitched = base.join("stitched.wav");
    let total_stitched =
        stitch_auto_split_parts(&[cart_path.clone(), cart_path.clone()], &stitched).unwrap();
    assert_eq!(total_stitched, 1_000);

    // Poly -> Mono split
    let mono_dir = base.join("mono_out");
    let monos = split_poly_to_mono(&merged, &mono_dir).unwrap();
    assert_eq!(monos.len(), 3);

    let _ = std::fs::remove_dir_all(&base);
}

/// Regression: longer than one read block, every file held the sound again and again.
#[test]
fn split_and_stitched_files_are_as_long_as_the_take_and_hold_its_samples() {
    let dir = std::env::temp_dir().join(format!("rr-conform-long-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let frames = 48_000usize;
    let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).unwrap();
    let ixml = IxmlMetadata {
        project: "P".into(),
        scene: "1".into(),
        take: "01".into(),
        tape: "R1".into(),
        ..IxmlMetadata::default()
    };
    let poly = dir.join("poly.WAV");
    std::fs::create_dir_all(&dir).unwrap();
    let mut w =
        BwfWriter::create(&poly, WriterConfig::new(fmt, BextChunk::default(), ixml)).unwrap();
    // Every 24-bit step of its own, left and right different.
    let step = |i: usize| (i as f32 * 100.0) / 8_388_608.0;
    let sound: Vec<f32> = (0..frames).flat_map(|i| [step(i), -step(i)]).collect();
    w.write_interleaved_f32(&sound).unwrap();
    w.finalize().unwrap();

    let monos = split_poly_to_mono(&poly, &dir.join("mono")).unwrap();
    for (path, sign) in monos.iter().zip([1.0f32, -1.0]) {
        let mut r = BwfReader::open(path).unwrap();
        assert_eq!(r.metadata().frame_count, frames as u64);
        let mut pcm = Vec::new();
        r.read_frames_f32(frames, &mut pcm).unwrap();
        let good = (0..frames).all(|i| (pcm[i] - sign * step(i)).abs() < 1e-9);
        assert!(good, "{}", path.display());
    }
    let both = dir.join("both.WAV");
    stitch_auto_split_parts(&[poly.clone(), poly.clone()], &both).unwrap();
    assert_eq!(
        BwfReader::open(&both).unwrap().metadata().frame_count,
        2 * frames as u64
    );
    let merged = dir.join("merged.WAV");
    place_by_timecode_merge(&[poly.clone(), poly], &merged).unwrap();
    let mut pcm = Vec::new();
    BwfReader::open(&merged)
        .unwrap()
        .read_frames_f32(frames, &mut pcm)
        .unwrap();
    assert!((pcm[4 * 40_000] - step(40_000)).abs() < 1e-9);
    let _ = std::fs::remove_dir_all(&dir);
}

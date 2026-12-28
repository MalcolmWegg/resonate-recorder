//! `project.json`, the take list of a project, and poly to mono.

use rr_bwf::{
    BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig,
};
use rr_storage::{split_poly_to_mono, ProjectManifest, ProjectTakeDb, TakeRecord};

#[test]
fn the_take_list_of_a_project_is_searched_and_copied() {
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

    // Written out, the list alone is enough for another computer.
    db.checkpoint_wal().unwrap();
    let list = "take_log.sqlite";
    std::fs::create_dir_all(&back_proj).unwrap();
    std::fs::copy(prim_proj.join(list), back_proj.join(list)).unwrap();
    let back_db = ProjectTakeDb::open(&back_proj).unwrap();
    assert_eq!(back_db.search_takes("", None).unwrap().len(), 2);

    let _ = std::fs::remove_dir_all(&base);
}

/// Regression: longer than one read block, every file held the sound again and again.
#[test]
fn split_files_are_as_long_as_the_take_and_hold_its_samples() {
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
    let _ = std::fs::remove_dir_all(&dir);
}

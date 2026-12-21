//! Integration tests for dual + 3rd drive mirroring, `_PART2` sample-accurate auto-split,
//! Q37 metadata propagation, Catch-Up Sync, and Q63 Cloud upload queue.

use std::path::PathBuf;

use rr_bwf::{BextChunk, IxmlMetadata, RetagUpdate, SampleFormat, WavFormat, WriterConfig};
use rr_storage::{
    build_rclone_args, propagate_metadata_retag, run_catchup_sync, AutoSplitMode, CloudTarget,
    CloudUploadConfig, CloudUploadQueue, DriveFaultInjection, MirrorSession, MirrorSessionConfig,
};

fn make_bwf_cfg(ch: u16, sr: u32, tref: u64) -> WriterConfig {
    let fmt = WavFormat::new(ch, sr, SampleFormat::Pcm24).unwrap();
    let bext = BextChunk {
        time_reference: tref,
        ..BextChunk::default()
    };
    let ixml = IxmlMetadata {
        project: "TestFilm".into(),
        scene: "12A".into(),
        take: "T01".into(),
        ..IxmlMetadata::default()
    };
    WriterConfig::new(fmt, bext, ixml)
}

#[test]
fn dual_and_third_mirror_with_autosplit_and_q37_retag() {
    let base = std::env::temp_dir().join(format!("rr-storage-mirror-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let primary = base.join("primary");
    let backup = base.join("backup");
    let third = base.join("third");

    let ch = 4u16;
    let sr = 48_000u32;
    let rel = PathBuf::from("TestFilm/S001/12A_T01.WAV");
    let mut cfg = MirrorSessionConfig::new(
        primary.clone(),
        Some(backup.clone()),
        rel.clone(),
        "S001",
        make_bwf_cfg(ch, sr, 100_000),
    );
    cfg.third_mirror_root = Some(third.clone());
    // Split after 1,000 frames (4ch * 3B = 12 B/frame => 12,000 B)
    cfg.auto_split = AutoSplitMode::CustomBytes(12_000);

    let mut session = MirrorSession::start(cfg).unwrap();
    let block = vec![0.125_f32; 500 * ch as usize];
    for _ in 0..5 {
        assert!(session.write_block(&block).unwrap().is_none());
    }

    let summary = session.finalize().unwrap();
    assert!(summary.primary_backup_verified);
    assert!(!summary.backup_needs_catchup);
    assert_eq!(summary.primary.total_frames, 2_500);
    // 2500 frames split every 1000 => 3 parts (1000, 1000, 500)
    assert_eq!(summary.primary.parts.len(), 3);
    assert_eq!(summary.primary.parts[0].start_time_reference, 100_000);
    assert_eq!(summary.primary.parts[1].start_time_reference, 101_000);
    assert_eq!(summary.primary.parts[2].start_time_reference, 102_000);
    assert_eq!(summary.third_mirror_copied, 3);
    assert!(primary.join("S001.mhl").exists());
    assert!(backup.join("S001.sha256").exists());

    // Q37 Metadata propagation across Primary, Backup, Third, plus one offline root
    let offline = base.join("offline_sd");
    let mut updated_ixml = IxmlMetadata {
        project: "TestFilm".into(),
        scene: "12A".into(),
        take: "T01".into(),
        circled: true,
        note: "Print take!".into(),
        ..IxmlMetadata::default()
    };
    updated_ixml.tracks = rr_bwf::default_tracks(ch);
    let update = RetagUpdate {
        bext: BextChunk::default(),
        ixml: updated_ixml,
        cues: None,
        sync_sound_devices_description: true,
    };
    let prop = propagate_metadata_retag(
        &[
            primary.clone(),
            backup.clone(),
            third.clone(),
            offline.clone(),
        ],
        &rel,
        &update,
    )
    .unwrap();
    assert_eq!(prop.updated_roots.len(), 3);
    assert_eq!(prop.pending_offline_roots, vec![offline]);

    // Q63 Cloud queue pauses while rolling and uploads on STOP
    let cloud_dir = base.join("cloud_sync");
    let mut q = CloudUploadQueue::new(CloudUploadConfig {
        enabled: true,
        target: CloudTarget::LocalSyncFolder {
            folder: cloud_dir.clone(),
        },
        bandwidth_limit_kib_s: 5000,
        pause_while_rolling: true,
        rolling_throttle_kib_s: 500,
    });
    q.enqueue(primary.join(&rel), rel.clone());
    assert!(!q.step(true).unwrap());
    assert!(q.status().paused_for_recording);
    assert!(q.step(false).unwrap());
    assert_eq!(q.status().uploaded_count, 1);
    assert!(cloud_dir.join(&rel).exists());

    let args = build_rclone_args(&primary.join(&rel), "gdrive:Film", &rel, 2048);
    assert!(args.contains(&"--bwlimit".to_string()) && args.contains(&"2048K".to_string()));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn backup_disconnect_and_catchup_sync_preserves_primary() {
    let base = std::env::temp_dir().join(format!("rr-storage-catchup-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let primary = base.join("primary");
    let backup = base.join("backup");

    let ch = 4u16;
    let rel = PathBuf::from("Film/S001/1A_T01.WAV");
    let mut cfg = MirrorSessionConfig::new(
        primary.clone(),
        Some(backup.clone()),
        rel.clone(),
        "S001",
        make_bwf_cfg(ch, 48_000, 0),
    );
    cfg.backup_fault = DriveFaultInjection::DisconnectAtFrame(500);

    let mut session = MirrorSession::start(cfg).unwrap();
    let block = vec![0.25_f32; 500 * ch as usize];
    for _ in 0..6 {
        let _ = session.write_block(&block).unwrap();
    }
    let summary = session.finalize().unwrap();
    assert_eq!(summary.primary.total_frames, 3_000);
    assert!(summary.backup_needs_catchup);
    assert!(!summary.primary_backup_verified);

    // Run 1-click Catch-Up Sync after Backup reconnects
    let report = run_catchup_sync(&primary, &backup, Some("S001")).unwrap();
    assert!(report.files_copied >= 1);
    assert!(rr_storage::verify_mirror_pair(&primary.join(&rel), &backup.join(&rel)).is_ok());

    let _ = std::fs::remove_dir_all(&base);
}

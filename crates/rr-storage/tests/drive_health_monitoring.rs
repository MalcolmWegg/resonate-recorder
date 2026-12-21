//! Integration tests for Q39 remaining time thresholds, write latency stats, Q40 SD 2MB insert probe,
//! Q33 Safe exFAT formatter guard, and Q32 Safe Eject for DIT.

use std::path::PathBuf;

use rr_storage::{
    compute_remaining_minutes, evaluate_drive_health, format_remaining_hhmm,
    prepare_safe_eject_for_dit, query_disk_space, run_sd_insert_probe, validate_safe_exfat_format,
    DetectedVolume, DriveHealthInput, DriveHealthLevel, MhlEntry, RollManifest, StreamHasher,
    WriteLatencyTracker,
};

#[test]
fn q39_remaining_time_and_queue_depth_thresholds() {
    // 64ch * 48kHz * 3 bytes = 9,216,000 bytes/sec = 552,960,000 bytes/min
    let bytes_per_min = 64u64 * 48_000 * 3 * 60;
    assert_eq!(
        compute_remaining_minutes(bytes_per_min * 90, 64, 48_000, 3),
        90
    );
    assert_eq!(format_remaining_hhmm(90), "01:30 left");

    let warn = evaluate_drive_health(&DriveHealthInput {
        label: "Primary".into(),
        free_bytes: bytes_per_min * 45,
        total_bytes: bytes_per_min * 500,
        armed_channels: 64,
        sample_rate: 48_000,
        bytes_per_sample: 3,
        queue_used_bytes: 0,
        queue_capacity_bytes: 128 * 1024 * 1024,
        latency_us: (500, 1200, 2000),
    });
    assert_eq!(warn.level, DriveHealthLevel::Warning);

    let crit = evaluate_drive_health(&DriveHealthInput {
        label: "Primary".into(),
        free_bytes: bytes_per_min * 10,
        total_bytes: bytes_per_min * 500,
        armed_channels: 64,
        sample_rate: 48_000,
        bytes_per_sample: 3,
        queue_used_bytes: 0,
        queue_capacity_bytes: 128 * 1024 * 1024,
        latency_us: (500, 1200, 2000),
    });
    assert_eq!(crit.level, DriveHealthLevel::Critical);

    // Queue >= 95% overrides space health to Critical
    let q_crit = evaluate_drive_health(&DriveHealthInput {
        label: "SD".into(),
        free_bytes: bytes_per_min * 500,
        total_bytes: bytes_per_min * 500,
        armed_channels: 64,
        sample_rate: 48_000,
        bytes_per_sample: 3,
        queue_used_bytes: 96,
        queue_capacity_bytes: 100,
        latency_us: (100, 200, 300),
    });
    assert_eq!(q_crit.level, DriveHealthLevel::Critical);

    let mut lat = WriteLatencyTracker::new(16);
    for v in 1..=10 {
        lat.record(v * 100);
    }
    let (avg, p95, p99) = lat.stats();
    assert_eq!(avg, 550);
    assert_eq!(p95, 1000);
    assert_eq!(p99, 1000);
}

#[test]
fn sd_probe_safe_formatter_guard_and_safe_eject_q32_q33_q40() {
    let dir = std::env::temp_dir().join(format!("rr-storage-sd-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let (free, total) = query_disk_space(&dir).unwrap();
    assert!(total > 0 && free <= total);

    // Q40 SD Insert Probe (256 KiB in test for speed)
    let probe = run_sd_insert_probe(&dir, 256 * 1024);
    assert!(probe.passed && probe.sha256_verified);
    assert!(!dir.join(".rr-sd-insert-probe.bin").exists());

    // Q33 Safe Formatter Guard refuses non-removable, system, primary, or wrong confirmation
    let primary = PathBuf::from("/mnt/primary");
    let non_removable = DetectedVolume {
        volume_guid: "g1".into(),
        volume_label: "OS".into(),
        mount_path: PathBuf::from("C:\\"),
        filesystem: "NTFS".into(),
        is_removable: false,
    };
    assert!(validate_safe_exfat_format(&non_removable, &primary, "FORMAT OS", "NEW").is_err());

    let sd_vol = DetectedVolume {
        volume_guid: "g2".into(),
        volume_label: "SD_ROLL1".into(),
        mount_path: PathBuf::from("/mnt/sd1"),
        filesystem: "exFAT".into(),
        is_removable: true,
    };
    assert!(validate_safe_exfat_format(&sd_vol, &primary, "WRONG", "SD_ROLL2").is_err());
    let cmd = validate_safe_exfat_format(&sd_vol, &primary, "FORMAT SD_ROLL1", "SD_ROLL2").unwrap();
    assert_eq!(cmd.allocation_unit_bytes, 128 * 1024);
    assert_eq!(cmd.filesystem, "exFAT");

    // Q32 Safe Eject for DIT generates verified .mhl and .sha256
    let wav_path = dir.join("12A_T01.WAV");
    let payload = b"SIMULATED_WAV_DATA_123456";
    std::fs::write(&wav_path, payload).unwrap();
    let mut h = StreamHasher::new();
    h.update(payload);
    let cs = h.finalize();

    let mut manifest = RollManifest::new("S001", "2026-12-13T12:00:00Z");
    manifest.upsert(MhlEntry::from_checksums("12A_T01.WAV", &cs));
    let receipt = prepare_safe_eject_for_dit(&dir, &manifest).unwrap();
    assert!(receipt.safe_to_remove);
    assert_eq!(receipt.files_verified, 1);
    assert!(receipt.mhl_path.exists() && receipt.sha256_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

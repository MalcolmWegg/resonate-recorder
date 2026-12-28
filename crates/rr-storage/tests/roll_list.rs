//! The checksum list of a roll against the files it speaks of, and the free space of a drive.

use rr_storage::{query_disk_space, MhlEntry, RollManifest, StreamHasher};

#[test]
fn a_roll_is_checked_against_its_list() {
    let dir = std::env::temp_dir().join(format!("rr-storage-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let (free, total) = query_disk_space(&dir).unwrap();
    assert!(total > 0 && free <= total);

    let wav_path = dir.join("12A_T01.WAV");
    let payload = b"SIMULATED_WAV_DATA_123456";
    std::fs::write(&wav_path, payload).unwrap();
    let mut h = StreamHasher::new();
    h.update(payload);
    let cs = h.finalize();

    let mut manifest = RollManifest::new("S001", "2026-12-13T12:00:00Z");
    manifest.upsert(MhlEntry::from_checksums("12A_T01.WAV", &cs));
    assert_eq!(manifest.verify_against_dir(&dir).unwrap(), 1);
    let (mhl, sha) = manifest.write_to_dir(&dir).unwrap();
    assert!(mhl.exists() && sha.exists());

    std::fs::write(&wav_path, b"SIMULATED_WAV_DATA_123457").unwrap();
    assert!(manifest.verify_against_dir(&dir).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

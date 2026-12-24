//! Mandatory Chaos Test CT-111-A (`docs/RELIABILITY_AND_DPC.md` §5.1):
//! 64-Channel 24-bit 48 kHz Stress & Flat-RSS Memory-Leak Test (isolated process so
//! `/proc/self/statm` measures exact daemon RSS without sibling parallel test threads).

use std::time::{Duration, Instant};

use rr_bwf::BwfReader;
use rr_core::{
    VirtualAudioBackend, VirtualBackendConfig, VirtualFaultMode, VirtualPacing, VirtualSignal,
};
use rr_daemon::{current_rss_bytes, DaemonEngine, EngineConfig};
use rr_timecode::{FrameRate, Timecode};

#[test]
fn ct111_a_64ch_stress_and_flat_rss() {
    let base = std::env::temp_dir().join(format!("rr-chaos-ct111-a-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let primary = base.join("primary");
    let backup = base.join("backup");

    // Continuous 64ch virtual stream across 4 consecutive takes on ONE persistent DaemonEngine.
    // ~750 total blocks * 256 frames = 192,000 frames (~4s of 64ch 24-bit 48kHz = ~36.8 MiB/drive).
    let backend = VirtualAudioBackend::new(VirtualBackendConfig {
        default_signal: VirtualSignal::Sine {
            freq_hz: 1_000.0,
            amplitude: 0.1,
        },
        channel_overrides: vec![],
        pacing: VirtualPacing::RealTime,
        fault_mode: VirtualFaultMode::None,
        max_callbacks: None,
    });

    let mut cfg = EngineConfig::default_64ch(primary.clone(), Some(backup.clone()));
    cfg.pre_roll_secs = 3;
    // Production stall-absorber size: the test must exercise what a cart actually runs.
    cfg.queue_capacity_bytes = rr_storage::DEFAULT_QUEUE_BYTES;

    let mut engine = DaemonEngine::open(cfg, &backend, None, false).unwrap();

    // The pre-roll window (3 s of 64 channels) is in use from the first take on.
    let full = Instant::now() + Duration::from_secs(4);
    while Instant::now() < full {
        engine.tick().unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }

    // Helper: record at least `target_frames` on the persistent engine, finalize & verify SHA-256
    let mut record_take = |hour: u8, target_frames: u64| -> (u64, std::path::PathBuf) {
        let tc = Timecode::validated(hour, 0, 0, 0, FrameRate::Fps23_976).unwrap();
        engine.start_recording(tc).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        while engine.state_snapshot().frames_recorded < target_frames {
            assert!(Instant::now() < deadline, "CT-111-A timed out");
            engine.tick().unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let summary = engine.stop_recording().unwrap().unwrap();
        assert_eq!(engine.ring_dropped_frames(), 0, "CT-111-A dropped samples!");
        assert!(
            summary.primary_backup_verified,
            "Primary != Backup SHA-256!"
        );
        assert!(!summary.backup_needs_catchup);
        assert!(summary.primary.total_frames >= target_frames);
        (
            summary.primary.total_frames,
            summary.primary.parts[0].path.clone(),
        )
    };

    // Take 1 warms up ring buffer pages, BWF scratch buffers, and writer threads
    let (f1, p1) = record_take(1, 24_000);
    let rss_after_warmup = current_rss_bytes();

    // Takes 2 to 4 run steady-state 64ch dual-mirror recording
    let (f2, p2) = record_take(2, 48_000);
    let rss_after_second = current_rss_bytes();
    let (f3, p3) = record_take(3, 48_000);
    let rss_after_third = current_rss_bytes();
    let (f4, p4) = record_take(4, 24_000);
    let rss_end = current_rss_bytes();

    engine.shutdown().unwrap();

    // A leak grows with every take. A drive that is slow for a moment lets the queue in front of
    // it fill further than ever before, which is one step and stays (25 takes: 117 -> 122 MB in
    // three takes, then flat, now and then one step of 40 MB).
    let growth = [
        rss_after_second.saturating_sub(rss_after_warmup),
        rss_after_third.saturating_sub(rss_after_second),
        rss_end.saturating_sub(rss_after_third),
    ];
    assert!(
        growth.iter().any(|g| *g < 5 * 1024 * 1024 / 2),
        "RSS grows with every take: {growth:?} bytes"
    );

    for (path, exp_frames) in [(p1, f1), (p2, f2), (p3, f3), (p4, f4)] {
        let reader = BwfReader::open(&path).unwrap();
        assert_eq!(reader.metadata().frame_count, exp_frames);
        assert_eq!(reader.metadata().format.channels, 64);
    }

    let _ = std::fs::remove_dir_all(&base);
}

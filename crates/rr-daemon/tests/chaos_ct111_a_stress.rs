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

    // Continuous 64ch virtual stream across 3 consecutive takes on ONE persistent DaemonEngine.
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

    // Takes 2 & 3 run steady-state 64ch dual-mirror recording -> RSS must remain flat (< 5 MiB)
    let (f2, p2) = record_take(2, 48_000);
    let (f3, p3) = record_take(3, 48_000);
    let rss_end = current_rss_bytes();

    engine.shutdown().unwrap();

    if rss_after_warmup > 0 && rss_end > rss_after_warmup {
        let growth = rss_end - rss_after_warmup;
        assert!(
            growth < 5 * 1024 * 1024,
            "Steady-state RSS grew by {growth} bytes (>= 5 MiB limit)"
        );
    }

    for (path, exp_frames) in [(p1, f1), (p2, f2), (p3, f3)] {
        let reader = BwfReader::open(&path).unwrap();
        assert_eq!(reader.metadata().frame_count, exp_frames);
        assert_eq!(reader.metadata().format.channels, 64);
    }

    let _ = std::fs::remove_dir_all(&base);
}

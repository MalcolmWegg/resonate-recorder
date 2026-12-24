//! STOP closes and reads back two files. The sound that comes in meanwhile belongs to the
//! pre-roll of the next take, and must neither be lost nor pile up from take to take.

use std::time::{Duration, Instant};

use rr_core::{
    VirtualAudioBackend, VirtualBackendConfig, VirtualFaultMode, VirtualPacing, VirtualSignal,
};
use rr_daemon::{DaemonEngine, EngineConfig};
use rr_timecode::{FrameRate, Timecode};

const TAKE: u64 = 48_000;
const PRE_ROLL_SECS: u32 = 1;

#[test]
fn ten_takes_in_a_row_lose_nothing_and_do_not_grow() {
    let base = std::env::temp_dir().join(format!("rr-in-a-row-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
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
    let mut cfg = EngineConfig::default_64ch(base.join("main"), Some(base.join("backup")));
    cfg.pre_roll_secs = PRE_ROLL_SECS;
    let mut engine = DaemonEngine::open(cfg, &backend, None, false).unwrap();

    let mut lengths = Vec::new();
    for _ in 0..10 {
        let tc = Timecode::validated(1, 0, 0, 0, FrameRate::Fps23_976).unwrap();
        engine.start_recording(tc).unwrap();
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            engine.tick().unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        let take = engine.stop_recording().unwrap().unwrap();
        assert!(take.primary_backup_verified);
        lengths.push(take.primary.total_frames);
        for part in take.primary.parts.iter().chain(&take.backup.unwrap().parts) {
            let _ = std::fs::remove_file(&part.path);
        }
    }
    engine.shutdown().unwrap();
    let _ = std::fs::remove_dir_all(&base);

    assert_eq!(engine.ring_dropped_frames(), 0, "{lengths:?}");
    // The pre-roll, one second, and a second for a busy computer.
    let most = u64::from(PRE_ROLL_SECS) * 48_000 + 2 * TAKE;
    assert!(lengths.iter().all(|l| *l <= most), "{lengths:?}");
}

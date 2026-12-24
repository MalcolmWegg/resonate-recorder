//! Mandatory Automated Chaos & Fault-Injection CI Suite (`docs/RELIABILITY_AND_DPC.md` §5):
//! - CT-111-A: 64-Channel 24-bit 48 kHz Stress & Flat-RSS Memory-Leak Test
//! - CT-111-B: Mid-Take Backup Disconnect & ENOSPC Fault Injection + Catch-Up Sync
//! - CT-111-C: Hard Power-Loss Truncation & Recovery verified by `mediainfo` & `ffprobe`
//! - CT-111-D: RT Callback Jitter / DPC Spike Injection Test

use std::fs::OpenOptions;
use std::process::Command;
use std::time::{Duration, Instant};

use rr_bwf::{
    default_tracks, scan_and_recover_dir, BextChunk, BwfReader, BwfWriter, IxmlMetadata,
    RecoveryOptions, SampleFormat, WavFormat, WriterConfig,
};
use rr_core::{
    VirtualAudioBackend, VirtualBackendConfig, VirtualFaultMode, VirtualPacing, VirtualSignal,
};
use rr_daemon::{DaemonEngine, EngineConfig};
use rr_diagnostics::DpcSeverity;
use rr_storage::{run_catchup_sync, verify_mirror_pair, DriveFaultInjection};
use rr_timecode::{FrameRate, Timecode};

/// CT-111-B: Mid-Take Backup Disconnect (Scenario 1) & ENOSPC Disk Full (Scenario 2) + Catch-Up Sync.
#[test]
fn ct111_b_backup_disconnect_enospc_and_catchup() {
    let base = std::env::temp_dir().join(format!("rr-chaos-ct111-b-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);

    // Scenario 1: Backup disconnects mid-take at frame 4,096
    {
        let primary = base.join("s1_primary");
        let backup = base.join("s1_backup");
        let blocks = 80u64; // 20,480 frames
        let expected_frames = blocks * 256;
        let backend = VirtualAudioBackend::new(VirtualBackendConfig {
            default_signal: VirtualSignal::Sine {
                freq_hz: 440.0,
                amplitude: 0.2,
            },
            pacing: VirtualPacing::Accelerated,
            max_callbacks: Some(blocks),
            ..VirtualBackendConfig::default()
        });
        let mut cfg = EngineConfig::default_64ch(primary.clone(), Some(backup.clone()));
        cfg.pre_roll_secs = 1; // what came before REC counts too, however late REC is
        cfg.queue_capacity_bytes = 32 * 1024 * 1024;
        cfg.backup_fault = DriveFaultInjection::DisconnectAtFrame(4_096);

        let mut engine = DaemonEngine::open(cfg, &backend, None, false).unwrap();
        engine
            .start_recording(Timecode::validated(2, 0, 0, 0, FrameRate::Fps23_976).unwrap())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while engine.stream_is_running()
            || engine.state_snapshot().frames_recorded < expected_frames
        {
            assert!(Instant::now() < deadline, "CT-111-B timed out");
            engine.tick().unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        let summary = engine.stop_recording().unwrap().unwrap();
        engine.shutdown().unwrap();

        assert_eq!(engine.ring_dropped_frames(), 0);
        assert_eq!(summary.primary.total_frames, expected_frames);
        assert!(summary.backup_needs_catchup);
        assert!(!summary.alerts.is_empty());

        // Backup reconnects -> 1-click Catch-Up Sync copies & SHA-256 verifies
        let sync_rep = run_catchup_sync(&primary, &backup, Some("S001")).unwrap();
        assert!(sync_rep.files_copied >= 1);
        let p_file = &summary.primary.parts[0].path;
        let rel = p_file.strip_prefix(&primary).unwrap();
        verify_mirror_pair(p_file, &backup.join(rel)).unwrap();
    }

    // Scenario 2: ENOSPC disk full on Backup after 200 KiB
    {
        let primary = base.join("s2_primary");
        let backup = base.join("s2_backup");
        let blocks = 60u64;
        let expected_frames = blocks * 256;
        let backend = VirtualAudioBackend::new(VirtualBackendConfig {
            default_signal: VirtualSignal::Sine {
                freq_hz: 1_000.0,
                amplitude: 0.1,
            },
            pacing: VirtualPacing::Accelerated,
            max_callbacks: Some(blocks),
            ..VirtualBackendConfig::default()
        });
        let mut cfg = EngineConfig::default_64ch(primary.clone(), Some(backup.clone()));
        cfg.pre_roll_secs = 1; // what came before REC counts too, however late REC is
        cfg.queue_capacity_bytes = 32 * 1024 * 1024;
        cfg.backup_fault = DriveFaultInjection::EnospcAtBytes(200 * 1024);

        let mut engine = DaemonEngine::open(cfg, &backend, None, false).unwrap();
        engine
            .start_recording(Timecode::validated(3, 0, 0, 0, FrameRate::Fps23_976).unwrap())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while engine.stream_is_running()
            || engine.state_snapshot().frames_recorded < expected_frames
        {
            assert!(Instant::now() < deadline, "CT-111-B timed out");
            engine.tick().unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        let summary = engine.stop_recording().unwrap().unwrap();
        engine.shutdown().unwrap();

        assert_eq!(engine.ring_dropped_frames(), 0);
        assert_eq!(summary.primary.total_frames, expected_frames);
        let b_rep = summary.backup.unwrap();
        assert!(b_rep.failed_at_sample.is_some());
        assert!(b_rep.failure_reason.unwrap().contains("ENOSPC"));
    }

    let _ = std::fs::remove_dir_all(&base);
}

/// CT-111-C: Hard Power-Loss Truncation & Recovery verified by external `mediainfo` & `ffprobe`.
#[test]
fn ct111_c_hard_power_loss_truncation_and_external_validator_recovery() {
    let base = std::env::temp_dir().join(format!("rr-chaos-ct111-c-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    let wav_path = base.join("12A_T01.WAV");
    let ch = 64u16;
    let sr = 48_000u32;
    let fmt = WavFormat::new(ch, sr, SampleFormat::Pcm24).unwrap();
    let bext = BextChunk {
        time_reference: 48_000 * 3600,
        ..BextChunk::default()
    };
    let mut ixml = IxmlMetadata {
        project: "ChaosFilm".into(),
        tape: "S001".into(),
        scene: "12A".into(),
        take: "T01".into(),
        ..IxmlMetadata::default()
    };
    ixml.tracks = default_tracks(ch);

    let mut wcfg = WriterConfig::new(fmt, bext, ixml);
    wcfg.flush_interval_secs = 1;
    let mut writer = BwfWriter::create(&wav_path, wcfg).unwrap();

    // Write 16,384 frames (flush header at 8,192 frames, write 8,192 more, then simulate hard power cut!)
    let block = vec![0.125_f32; 8_192 * ch as usize];
    writer.write_interleaved_f32(&block).unwrap();
    writer.flush_header().unwrap();
    writer.write_interleaved_f32(&block).unwrap();
    // Simulate sudden power loss: drop writer WITHOUT calling finalize() + truncate 37 stray bytes mid-frame!
    drop(writer);
    let len = std::fs::metadata(&wav_path).unwrap().len();
    OpenOptions::new()
        .write(true)
        .open(&wav_path)
        .unwrap()
        .set_len(len - 37)
        .unwrap();

    // Startup Crash-Recovery Scanner detects and repairs the unfinalized 64ch file
    let reports = scan_and_recover_dir(&base, &RecoveryOptions::default()).unwrap();
    assert_eq!(reports.len(), 1);
    let rep = &reports[0];
    assert!(rep.recovered_frames >= 8_192);

    // Verify with internal BwfReader
    let reader = BwfReader::open(&rep.recovered_path).unwrap();
    assert_eq!(reader.metadata().format.channels, 64);
    assert_eq!(reader.metadata().format.sample_rate, 48_000);
    assert_eq!(reader.metadata().frame_count, rep.recovered_frames);

    // Verify with external `mediainfo --Output=XML`
    let mi = Command::new("mediainfo")
        .args(["--Output=XML", &rep.recovered_path.to_string_lossy()])
        .output()
        .expect("mediainfo must be installed in CT 111");
    assert!(mi.status.success(), "mediainfo failed on recovered WAV");
    let mi_xml = String::from_utf8_lossy(&mi.stdout);
    assert!(
        mi_xml.contains("<Channels>64</Channels>"),
        "mediainfo missing 64ch: {mi_xml}"
    );
    assert!(mi_xml.contains("<SamplingRate>48000</SamplingRate>"));

    // Verify with external `ffprobe`
    let fp = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,channels,sample_rate",
            "-of",
            "default=noprint_wrappers=1",
            &rep.recovered_path.to_string_lossy(),
        ])
        .output()
        .expect("ffprobe must be installed in CT 111");
    assert!(fp.status.success(), "ffprobe failed on recovered WAV");
    let fp_out = String::from_utf8_lossy(&fp.stdout);
    assert!(
        fp_out.contains("codec_name=pcm_s24le"),
        "ffprobe unexpected codec: {fp_out}"
    );
    assert!(
        fp_out.contains("channels=64"),
        "ffprobe unexpected channels: {fp_out}"
    );
    assert!(
        fp_out.contains("sample_rate=48000"),
        "ffprobe unexpected sr: {fp_out}"
    );

    let _ = std::fs::remove_dir_all(&base);
}

/// CT-111-D: RT Callback Jitter / DPC Spike Injection Test (2 ms, 5 ms, 10 ms spikes).
#[test]
fn ct111_d_rt_callback_jitter_dpc_spike_injection() {
    let base = std::env::temp_dir().join(format!("rr-chaos-ct111-d-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let primary = base.join("primary");

    let blocks = 45u64; // ~240 ms real-time + 17 ms spikes
    let expected_frames = blocks * 256;
    let backend = VirtualAudioBackend::new(VirtualBackendConfig {
        default_signal: VirtualSignal::Sine {
            freq_hz: 1_000.0,
            amplitude: 0.1,
        },
        pacing: VirtualPacing::RealTime,
        fault_mode: VirtualFaultMode::JitterSpikesUs {
            spikes: vec![(10, 2_500), (20, 5_500), (30, 11_000)],
        },
        max_callbacks: Some(blocks),
        ..VirtualBackendConfig::default()
    });

    let mut cfg = EngineConfig::default_64ch(primary.clone(), None);
    cfg.pre_roll_secs = 1; // as above
    cfg.queue_capacity_bytes = 32 * 1024 * 1024;

    let mut engine = DaemonEngine::open(cfg, &backend, None, true).unwrap();
    engine
        .start_recording(Timecode::validated(4, 0, 0, 0, FrameRate::Fps23_976).unwrap())
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    while engine.stream_is_running() || engine.state_snapshot().frames_recorded < expected_frames {
        assert!(Instant::now() < deadline, "CT-111-D timed out");
        engine.tick().unwrap();
        std::thread::sleep(Duration::from_millis(2));
    }

    let jitter = engine.jitter_summary();
    let summary = engine.stop_recording().unwrap().unwrap();
    let snap = engine.state_snapshot().clone();
    engine.shutdown().unwrap();

    // 1. rtrb absorbed spikes with zero dropped samples
    assert_eq!(engine.ring_dropped_frames(), 0);
    assert_eq!(summary.primary.total_frames, expected_frames);
    // 2. Jitter monitor measured spikes >= 10 ms and fired Critical DPC alert
    assert!(
        jitter.peak_10s_us >= 9_000,
        "expected >= 9 ms measured spike, got {} us",
        jitter.peak_10s_us
    );
    assert_eq!(jitter.severity, DpcSeverity::Critical);
    assert!(
        snap.alerts.iter().any(|a| a.code == "DPC_JITTER_SPIKE"),
        "expected DPC_JITTER_SPIKE alert in daemon state"
    );

    let _ = std::fs::remove_dir_all(&base);
}

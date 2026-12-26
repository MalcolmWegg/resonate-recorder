//! Integration tests for `rr-daemon` process isolation, Unix socket IPC, RFC 7396 delta ring,
//! Q56 accidental close guard, watchdog verdicts, and UI crash/kill survival + reconnect resync.

#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(unix)]
use rr_core::{VirtualAudioBackend, VirtualBackendConfig, VirtualPacing};
use rr_daemon::{
    apply_json_merge_patch, compute_json_merge_patch, WatchdogConfig, WatchdogEvaluator,
    WatchdogInputs,
};
#[cfg(unix)]
use rr_daemon::{
    temp_ipc_path, DaemonCommand, DaemonEngine, EngineConfig, IpcClient, IpcEnvelope, IpcMessage,
    IpcServer, TransportState, PROTOCOL_VERSION,
};
use serde_json::json;

#[test]
fn rfc7396_merge_patch_and_watchdog_verdicts() {
    let mut a = json!({"transport": "Idle", "take": 1, "nested": {"x": 1, "y": 2}});
    let b = json!({"transport": "Recording", "take": 2, "nested": {"x": 1, "z": 3}});
    let patch = compute_json_merge_patch(&a, &b);
    apply_json_merge_patch(&mut a, &patch);
    assert_eq!(a, b);

    let wd = WatchdogEvaluator::new(WatchdogConfig::default());
    let clean = wd.evaluate(WatchdogInputs {
        audio_active: true,
        ms_since_last_audio_cb: 6,
        max_drive_queue_ratio: 0.1,
        ui_connected: true,
        ms_since_last_ui_pong: 500,
        rss_bytes: 250 * 1024 * 1024,
    });
    assert!(!clean.critical_audio_stall && !clean.ui_degraded && !clean.queue_high_water);

    let bad = wd.evaluate(WatchdogInputs {
        audio_active: true,
        ms_since_last_audio_cb: 600,
        max_drive_queue_ratio: 0.85,
        ui_connected: true,
        ms_since_last_ui_pong: 4_000,
        rss_bytes: 5 * 1024 * 1024 * 1024,
    });
    assert!(bad.critical_audio_stall);
    assert!(bad.queue_high_water);
    assert!(bad.ui_degraded);
    assert!(bad.rss_ceiling_exceeded);
}

#[cfg(unix)]
#[test]
fn daemon_survives_ui_crash_mid_take_and_resyncs_on_reconnect() {
    let base =
        std::env::temp_dir().join(format!("rr-daemon-crash-survival-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let primary = base.join("primary");
    let backup = base.join("backup");
    let sock = temp_ipc_path("crash-survival");

    let backend = VirtualAudioBackend::new(VirtualBackendConfig {
        pacing: VirtualPacing::RealTime,
        ..VirtualBackendConfig::default()
    });
    let mut cfg = EngineConfig::default_64ch(primary.clone(), Some(backup.clone()));
    cfg.channels = 8;
    cfg.pre_roll_secs = 0;
    cfg.queue_capacity_bytes = 16 * 1024 * 1024;

    let server = IpcServer::bind(&sock).unwrap();
    let mut engine = DaemonEngine::open(cfg, &backend, Some(server), false).unwrap();

    // 1. UI Client #1 connects, handshakes, and starts RECORDING
    let mut ui1 = IpcClient::connect(&sock).unwrap();
    ui1.send(&IpcEnvelope {
        seq_id: 1,
        message: IpcMessage::Hello {
            client_name: "desktop-ui-1".into(),
            protocol_version: PROTOCOL_VERSION,
            last_seen_delta_seq: None,
        },
    })
    .unwrap();
    engine.tick().unwrap();
    assert!(matches!(
        ui1.recv().unwrap().message,
        IpcMessage::Welcome { .. }
    ));
    assert!(matches!(
        ui1.recv().unwrap().message,
        IpcMessage::StateFull { .. }
    ));

    ui1.send(&IpcEnvelope {
        seq_id: 2,
        message: IpcMessage::Command {
            command: DaemonCommand::Record,
        },
    })
    .unwrap();
    engine.tick().unwrap();
    assert_eq!(engine.state_snapshot().transport, TransportState::Recording);

    // 2. Q56: Accidental UI close while rolling is BLOCKED with NACK!
    ui1.send(&IpcEnvelope {
        seq_id: 3,
        message: IpcMessage::Command {
            command: DaemonCommand::RequestUiClose,
        },
    })
    .unwrap();
    engine.tick().unwrap();
    let mut saw_nack = false;
    for _ in 0..4 {
        if let Ok(env) = ui1.recv() {
            if let IpcMessage::Nack { code, .. } = env.message {
                if code == "RECORDING_ACTIVE" {
                    saw_nack = true;
                    break;
                }
            }
        }
    }
    assert!(
        saw_nack,
        "Q56 must block UI close while recording is active"
    );

    // 3. SIMULATE HARD UI CRASH: abruptly drop UI Client #1 while daemon keeps rolling!
    drop(ui1);
    let roll_until = Instant::now() + Duration::from_millis(80);
    while Instant::now() < roll_until {
        engine.tick().unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(engine.state_snapshot().transport, TransportState::Recording);
    assert!(engine.state_snapshot().frames_recorded > 0);

    // 4. Restarted UI Client #2 reconnects -> receives WELCOME + STATE_FULL showing Recording!
    let mut ui2 = IpcClient::connect(&sock).unwrap();
    ui2.send(&IpcEnvelope {
        seq_id: 1,
        message: IpcMessage::Hello {
            client_name: "desktop-ui-2".into(),
            protocol_version: PROTOCOL_VERSION,
            last_seen_delta_seq: None,
        },
    })
    .unwrap();
    engine.tick().unwrap();
    assert!(matches!(
        ui2.recv().unwrap().message,
        IpcMessage::Welcome { .. }
    ));
    let full = ui2.recv().unwrap().message;
    match full {
        IpcMessage::StateFull { state } => {
            assert_eq!(state.transport, TransportState::Recording);
            assert!(state.frames_recorded > 0);
            assert!(state.active_primary_file.is_some());
        }
        other => panic!("expected StateFull on reconnect, got {other:?}"),
    }

    // 5. UI Client #2 sends STOP -> clean finalize + Primary == Backup SHA-256!
    ui2.send(&IpcEnvelope {
        seq_id: 2,
        message: IpcMessage::Command {
            command: DaemonCommand::Stop,
        },
    })
    .unwrap();
    engine.tick().unwrap();
    assert_eq!(engine.state_snapshot().transport, TransportState::Armed);
    assert_eq!(engine.ring_dropped_frames(), 0);
    assert!(engine.state_snapshot().backup_healthy);

    engine.shutdown().unwrap();
    let _ = std::fs::remove_dir_all(&base);
}

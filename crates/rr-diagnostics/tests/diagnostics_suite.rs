//! Integration tests for `rr-diagnostics`: lock-free jitter/DPC monitor, Set Mode,
//! Pre-Flight cart health checks, ETW driver attribution, wedged-driver detection + circuit breaker,
//! and power/UPS state classification.

use std::path::PathBuf;

use rr_diagnostics::{
    aggregate_etw_events, create_jitter_monitor, query_power_status, run_preflight,
    select_non_core_zero, CheckStatus, DpcSeverity, EtwDpcEvent, HostAuditInputs, JitterThresholds,
    PowerHealth, PowerSource, PowerStatus, SetModeConfig, SetModeGuard, WedgeAction, WedgeDetector,
    WedgeTrigger,
};

#[test]
fn jitter_monitor_detects_spikes_p99_and_recommends_asio_buffer() {
    // 256 frames @ 48 kHz = 5333 us nominal period
    let (mut probe, mut analyzer) = create_jitter_monitor(256, 48_000, JitterThresholds::default());
    let mut ts = 0u64;
    probe.on_callback_at_us(ts);

    // 200 clean callbacks (jitter < 100 us)
    for _ in 0..200 {
        ts += 5_333;
        probe.on_callback_at_us(ts);
    }
    analyzer.drain();
    let s1 = analyzer.summary();
    assert_eq!(s1.severity, DpcSeverity::Green);
    assert_eq!(s1.peak_10s_us, 0);
    assert_eq!(s1.recommended_asio_buffer, None);

    // Inject 2.5 ms spike -> Yellow warning (> 1.5 ms)
    ts += 5_333 + 2_500;
    probe.on_callback_at_us(ts);
    analyzer.drain();
    let s2 = analyzer.summary();
    assert_eq!(s2.severity, DpcSeverity::Warning);
    assert_eq!(s2.peak_10s_us, 2_500);
    assert_eq!(s2.over_1ms_count, 1);

    // Inject 11 ms spike -> Red critical (> 10 ms)
    ts += 5_333 + 11_000;
    probe.on_callback_at_us(ts);
    analyzer.drain();
    let s3 = analyzer.summary();
    assert_eq!(s3.severity, DpcSeverity::Critical);
    assert_eq!(s3.over_10ms_count, 1);
}

#[test]
fn wedge_detector_ignores_silence_catches_stuck_dma_and_trips_circuit_breaker() {
    let mut wd = WedgeDetector::new();

    // 10 consecutive all-zero silent blocks MUST NEVER trigger a reset!
    let silence = vec![0.0_f32; 256];
    for i in 0..10 {
        assert_eq!(
            wd.observe_audio_block(&silence, i * 10),
            WedgeAction::Healthy
        );
    }

    // 4 consecutive bit-identical non-zero blocks trigger AutoReset #1
    let stuck = vec![0.25_f32; 256];
    assert_eq!(wd.observe_audio_block(&stuck, 100), WedgeAction::Healthy);
    assert_eq!(wd.observe_audio_block(&stuck, 110), WedgeAction::Healthy);
    assert_eq!(wd.observe_audio_block(&stuck, 120), WedgeAction::Healthy);
    assert_eq!(
        wd.observe_audio_block(&stuck, 130),
        WedgeAction::AutoResetAndResumePart(WedgeTrigger::StuckNonZeroDma {
            consecutive_blocks: 4
        })
    );

    // Hard callback stall (> 250ms) within 30s triggers AutoReset #2
    assert_eq!(wd.observe_stall_ms(200, 5_000), WedgeAction::Healthy);
    assert_eq!(
        wd.observe_stall_ms(300, 5_100),
        WedgeAction::AutoResetAndResumePart(WedgeTrigger::HardCallbackStall { stall_ms: 300 })
    );

    // 3rd auto-reset within 30s trips anti-loop circuit breaker!
    assert_eq!(
        wd.observe_asio_request(false, 10_000),
        WedgeAction::CircuitBreakerTripped {
            probe_interval_ms: 2_000
        }
    );
    assert!(wd.is_circuit_open());

    // Manual override resets circuit breaker and honors operator immediately
    assert_eq!(
        wd.manual_reset(),
        WedgeAction::AutoResetAndResumePart(WedgeTrigger::ManualOverride)
    );
    assert!(!wd.is_circuit_open());
}

#[test]
fn preflight_etw_set_mode_and_power_monitor() {
    let tmp = std::env::temp_dir().join(format!("rr-diag-preflight-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    let inputs = HostAuditInputs {
        defender_excluded_paths: Some(false),
        wifi_or_bt_active: Some(true),
        record_paths: vec![tmp.clone()],
        filesystem_types: vec![(PathBuf::from("E:\\"), "FAT32".into())],
        active_channels: 16,
        sample_rate: 48_000,
        bytes_per_sample: 3,
        benchmark_bytes: 512 * 1024,
        measured_jitter_p99_us: Some(1_500),
        current_buffer_frames: Some(256),
        ..HostAuditInputs::default()
    };
    let report = run_preflight(&inputs);
    assert!(report.has_failures());
    assert!(report
        .items
        .iter()
        .any(|i| i.id == "filesystem_fat32" && i.status == CheckStatus::Fail));
    assert!(report
        .items
        .iter()
        .any(|i| i.id == "asio_buffer_advisor" && i.status == CheckStatus::Warn));
    let _ = std::fs::remove_dir_all(&tmp);

    // Nothing measured => nothing may be reported as passing.
    let blank = run_preflight(&HostAuditInputs::default());
    assert!(blank.items.iter().all(|i| i.status != CheckStatus::Pass));
    assert_eq!(blank.overall, CheckStatus::Unknown);

    // ETW aggregation ranks top offender first
    let etw = aggregate_etw_events(
        &[
            EtwDpcEvent {
                driver_image: "ACPI.sys".into(),
                duration_us: 800,
                is_isr: false,
            },
            EtwDpcEvent {
                driver_image: "nvlddmkm.sys".into(),
                duration_us: 4_100,
                is_isr: false,
            },
            EtwDpcEvent {
                driver_image: "nvlddmkm.sys".into(),
                duration_us: 2_200,
                is_isr: true,
            },
        ],
        60,
    );
    assert_eq!(etw.offenders[0].driver_image, "nvlddmkm.sys");
    assert_eq!(etw.offenders[0].total_us, 6_300);
    assert!(etw.offenders[0].remediation.contains("NVIDIA"));

    // Set mode RAII + core-0 avoidance
    assert_eq!(select_non_core_zero(1), None);
    assert_eq!(select_non_core_zero(8), Some(7));
    let mut guard = SetModeGuard::activate(SetModeConfig::default());
    let _ = guard.reverify();

    // Power classification
    let low = PowerStatus::classify(PowerSource::Battery, Some(8), Some(12));
    assert_eq!(low.health, PowerHealth::CriticalLowBattery);
    let _host = query_power_status();
}

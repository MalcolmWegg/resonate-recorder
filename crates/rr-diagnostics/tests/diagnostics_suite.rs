//! Integration tests for `rr-diagnostics`: pre-flight check, Set Mode and the state of the
//! power supply.

use std::path::PathBuf;

use rr_diagnostics::{
    query_power_status, run_preflight, select_non_core_zero, CheckStatus, HostAuditInputs,
    PowerHealth, PowerSource, PowerStatus, SetModeConfig, SetModeGuard,
};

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

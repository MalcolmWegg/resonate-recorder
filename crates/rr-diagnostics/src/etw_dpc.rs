//! Elevated ETW Kernel-DPC / ISR Driver Attribution & Remediation Engine
//! (`docs/RELIABILITY_AND_DPC.md` §2.4).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Raw ETW kernel DPC or ISR execution event collected by `rr-dpc-tracer.exe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtwDpcEvent {
    pub driver_image: String,
    pub duration_us: u64,
    pub is_isr: bool,
}

/// Ranked per-driver DPC/ISR summary with actionable remediation hint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverDpcOffender {
    pub driver_image: String,
    pub dpc_count: u64,
    pub isr_count: u64,
    pub total_us: u64,
    pub max_us: u64,
    pub remediation: String,
}

/// Aggregated report from an ETW kernel trace session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EtwDpcReport {
    pub trace_duration_secs: u32,
    pub total_events: u64,
    pub offenders: Vec<DriverDpcOffender>,
}

/// Look up remediation guidance for well-known Windows kernel DPC/ISR offenders.
pub fn remediation_for_driver(image_name: &str) -> String {
    let lower = image_name.to_ascii_lowercase();
    if lower.contains("nvlddmkm") {
        "Update NVIDIA driver to Studio branch, enable MSI mode, or enable WebView2 GPU throttle"
            .into()
    } else if lower.contains("igdkmd") || lower.contains("dxgkrnl") {
        "Update Intel/GPU driver and enable WebView2 30fps GPU throttle while rolling".into()
    } else if lower.contains("netwtw") || lower.contains("rtwlane") || lower.contains("ndis") {
        "Disable Wi-Fi adapter during recording or disable NIC power-saving / EEE".into()
    } else if lower.contains("acpi") {
        "Update BIOS/UEFI firmware and disable battery polling / modern standby background tasks"
            .into()
    } else if lower.contains("storport") || lower.contains("stornvme") {
        "Disable NVMe/SATA link power management (HIPM/DIPM) and update storage controller driver"
            .into()
    } else if lower.contains("usbxhci") {
        "Move audio interface to a dedicated root USB controller and disable USB Selective Suspend"
            .into()
    } else {
        "Inspect driver version in Device Manager and disable power-saving features on this device"
            .into()
    }
}

/// Aggregate raw ETW events into a ranked offender report (sorted descending by `total_us`, then `max_us`).
pub fn aggregate_etw_events(events: &[EtwDpcEvent], trace_duration_secs: u32) -> EtwDpcReport {
    let mut map: HashMap<String, DriverDpcOffender> = HashMap::new();

    for ev in events {
        let entry = map
            .entry(ev.driver_image.clone())
            .or_insert_with(|| DriverDpcOffender {
                driver_image: ev.driver_image.clone(),
                dpc_count: 0,
                isr_count: 0,
                total_us: 0,
                max_us: 0,
                remediation: remediation_for_driver(&ev.driver_image),
            });
        if ev.is_isr {
            entry.isr_count += 1;
        } else {
            entry.dpc_count += 1;
        }
        entry.total_us = entry.total_us.saturating_add(ev.duration_us);
        entry.max_us = entry.max_us.max(ev.duration_us);
    }

    let mut offenders: Vec<DriverDpcOffender> = map.into_values().collect();
    offenders.sort_by(|a, b| {
        b.total_us
            .cmp(&a.total_us)
            .then_with(|| b.max_us.cmp(&a.max_us))
            .then_with(|| a.driver_image.cmp(&b.driver_image))
    });

    EtwDpcReport {
        trace_duration_secs,
        total_events: events.len() as u64,
        offenders,
    }
}

/// Build the CLI argument list for launching the optional elevated `rr-dpc-tracer.exe` helper.
pub fn tracer_helper_args(duration_secs: u32, output_json_path: &str) -> Vec<String> {
    vec![
        "--providers".into(),
        "Microsoft-Windows-Kernel-DPC,Microsoft-Windows-Kernel-Interrupt,Microsoft-Windows-Kernel-Power"
            .into(),
        "--duration-secs".into(),
        duration_secs.clamp(5, 600).to_string(),
        "--out".into(),
        output_json_path.to_string(),
    ]
}

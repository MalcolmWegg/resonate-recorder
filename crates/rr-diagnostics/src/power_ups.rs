//! Battery / AC / UPS Power State Monitor for cart brownout & emergency flush protection.

use serde::{Deserialize, Serialize};

/// Cart power supply state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerSource {
    AcOnline,
    Battery,
    Unknown,
}

/// Severity classification derived from battery charge and power state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerHealth {
    Healthy,
    /// Running on battery (`<= 25%` or unplugged AC) — warn mixer.
    OnBatteryWarning,
    /// Critical low battery (`<= 10%` on battery) — force immediate BWF header flush & alert!
    CriticalLowBattery,
}

/// Snapshot of host battery / UPS telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerStatus {
    pub source: PowerSource,
    pub battery_percent: Option<u8>,
    pub estimated_minutes_left: Option<u32>,
    pub health: PowerHealth,
}

impl PowerStatus {
    /// Classify a raw `(source, percent, minutes_left)` tuple into [`PowerStatus`].
    pub fn classify(
        source: PowerSource,
        battery_percent: Option<u8>,
        estimated_minutes_left: Option<u32>,
    ) -> Self {
        let health = match (source, battery_percent) {
            (PowerSource::Battery, Some(pct)) if pct <= 10 => PowerHealth::CriticalLowBattery,
            (PowerSource::Battery, _) => PowerHealth::OnBatteryWarning,
            _ => PowerHealth::Healthy,
        };
        Self {
            source,
            battery_percent,
            estimated_minutes_left,
            health,
        }
    }
}

/// Query current host AC/battery status (Windows `GetSystemPowerStatus`, Linux `/sys/class/power_supply`).
pub fn query_power_status() -> PowerStatus {
    #[cfg(windows)]
    {
        windows_power::query()
    }
    #[cfg(target_os = "linux")]
    {
        linux_power::query()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        PowerStatus::classify(PowerSource::Unknown, None, None)
    }
}

#[cfg(target_os = "linux")]
mod linux_power {
    use std::fs;
    use std::path::Path;

    use super::{PowerSource, PowerStatus};

    pub fn query() -> PowerStatus {
        let root = Path::new("/sys/class/power_supply");
        let Ok(entries) = fs::read_dir(root) else {
            return PowerStatus::classify(PowerSource::AcOnline, None, None);
        };
        let mut saw_battery = false;
        let mut discharging = false;
        let mut min_pct: Option<u8> = None;

        for entry in entries.flatten() {
            let p = entry.path();
            let kind = fs::read_to_string(p.join("type")).unwrap_or_default();
            if kind.trim().eq_ignore_ascii_case("Battery") {
                saw_battery = true;
                let st = fs::read_to_string(p.join("status")).unwrap_or_default();
                if st.trim().eq_ignore_ascii_case("Discharging") {
                    discharging = true;
                }
                if let Ok(cap) = fs::read_to_string(p.join("capacity")) {
                    if let Ok(pct) = cap.trim().parse::<u8>() {
                        min_pct = Some(min_pct.map_or(pct, |cur| cur.min(pct)));
                    }
                }
            }
        }

        if !saw_battery {
            PowerStatus::classify(PowerSource::AcOnline, None, None)
        } else if discharging {
            PowerStatus::classify(PowerSource::Battery, min_pct, None)
        } else {
            PowerStatus::classify(PowerSource::AcOnline, min_pct, None)
        }
    }
}

#[cfg(windows)]
mod windows_power {
    use super::{PowerSource, PowerStatus};

    #[repr(C)]
    struct SystemPowerStatus {
        ac_line_status: u8,
        battery_flag: u8,
        battery_life_percent: u8,
        system_status_flag: u8,
        battery_life_time: u32,
        battery_full_life_time: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemPowerStatus(lp_system_power_status: *mut SystemPowerStatus) -> i32;
    }

    pub fn query() -> PowerStatus {
        let mut raw = SystemPowerStatus {
            ac_line_status: 255,
            battery_flag: 255,
            battery_life_percent: 255,
            system_status_flag: 0,
            battery_life_time: u32::MAX,
            battery_full_life_time: u32::MAX,
        };
        // SAFETY: Valid pointer to properly sized SystemPowerStatus struct.
        let ok = unsafe { GetSystemPowerStatus(&mut raw) };
        if ok == 0 {
            return PowerStatus::classify(PowerSource::Unknown, None, None);
        }
        let source = match raw.ac_line_status {
            1 => PowerSource::AcOnline,
            0 => PowerSource::Battery,
            _ => PowerSource::Unknown,
        };
        let pct = (raw.battery_life_percent <= 100).then_some(raw.battery_life_percent);
        let mins = (raw.battery_life_time != u32::MAX).then_some(raw.battery_life_time / 60);
        PowerStatus::classify(source, pct, mins)
    }
}

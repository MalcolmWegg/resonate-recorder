//! Wireless Bluetooth LE Timecode trait & payload parsers (Tentacle Sync / Ambient LockitBT).

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
use crate::types::{Timecode, TimecodeFrame, TimecodeSource, UserBits};

/// Supported wireless BLE timecode generator ecosystems (`PLAYBACK_AND_TOOLKIT.md` §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BleDeviceKind {
    /// Tentacle Sync E / Track E / Original BLE beacon.
    TentacleSync,
    /// Ambient NanoLockit / LockitBT / ACN BLE timecode device.
    AmbientLockitBt,
    /// Generic BLE timecode peripheral.
    Generic,
}

/// Discovered or connected BLE timecode device metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleTimecodeDevice {
    pub id: String,
    pub name: String,
    pub kind: BleDeviceKind,
    pub rssi_dbm: i16,
    pub battery_percent: Option<u8>,
    pub connected: bool,
}

/// Events emitted by a [`BleTimecodeProvider`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BleTimecodeEvent {
    DeviceDiscovered(BleTimecodeDevice),
    Connected { device_id: String },
    Disconnected { device_id: String },
    TimecodeUpdate(TimecodeFrame),
    BatteryUpdate { device_id: String, percent: u8 },
}

/// Platform-agnostic Bluetooth LE timecode transport abstraction.
///
/// Linux CI and headless tests use [`MockBleTimecodeProvider`]; Windows builds
/// attach the WinRT BLE adapter behind this exact trait.
pub trait BleTimecodeProvider: Send {
    /// Scan for nearby Tentacle Sync / Ambient LockitBT peripherals.
    fn scan(&mut self) -> Result<Vec<BleTimecodeDevice>>;

    /// Connect to a peripheral by its platform `device_id`.
    fn connect(&mut self, device_id: &str) -> Result<()>;

    /// Disconnect the currently connected peripheral (if any).
    fn disconnect(&mut self) -> Result<()>;

    /// Drain pending BLE timecode / connection events without blocking.
    fn poll_events(&mut self) -> Vec<BleTimecodeEvent>;

    /// Return the currently connected device, if any.
    fn connected_device(&self) -> Option<&BleTimecodeDevice>;
}

/// Parse a compact 10-byte BLE timecode packet (`[rate_code, hh, mm, ss, ff, ub0..ub3, battery]`).
///
/// Rate codes: `0=23.976, 1=24, 2=25, 3=29.97DF, 4=29.97NDF, 5=30`.
/// Battery byte `0..=100` (or `0xFF` if unknown).
pub fn parse_ble_timecode_payload(payload: &[u8]) -> Result<(TimecodeFrame, Option<u8>)> {
    if payload.len() < 10 {
        return Err(TimecodeError::BleError(format!(
            "BLE timecode payload too short: {} bytes (need >= 10)",
            payload.len()
        )));
    }
    let rate = match payload[0] {
        0 => FrameRate::Fps23_976,
        1 => FrameRate::Fps24,
        2 => FrameRate::Fps25,
        3 => FrameRate::Fps29_97Df,
        4 => FrameRate::Fps29_97Ndf,
        5 => FrameRate::Fps30,
        other => {
            return Err(TimecodeError::BleError(format!(
                "unknown BLE framerate code {other}"
            )));
        }
    };
    let tc = Timecode::validated(payload[1], payload[2], payload[3], payload[4], rate)?;
    let user_bits = UserBits([payload[5], payload[6], payload[7], payload[8]]);
    let battery = if payload[9] <= 100 {
        Some(payload[9])
    } else {
        None
    };

    let frame = TimecodeFrame {
        tc,
        rate,
        user_bits,
        source: TimecodeSource::Ble,
        sample_position: None,
        color_frame: false,
        clock_sync: true,
    };
    Ok((frame, battery))
}

/// Encode a `TimecodeFrame` + optional battery percent into the 10-byte BLE payload format.
pub fn encode_ble_timecode_payload(frame: &TimecodeFrame, battery: Option<u8>) -> Result<[u8; 10]> {
    frame.tc.validate(frame.rate)?;
    let rate_code = match frame.rate {
        FrameRate::Fps23_976 => 0,
        FrameRate::Fps24 => 1,
        FrameRate::Fps25 => 2,
        FrameRate::Fps29_97Df => 3,
        FrameRate::Fps29_97Ndf => 4,
        FrameRate::Fps30 => 5,
    };
    Ok([
        rate_code,
        frame.tc.hours,
        frame.tc.minutes,
        frame.tc.seconds,
        frame.tc.frames,
        frame.user_bits.0[0],
        frame.user_bits.0[1],
        frame.user_bits.0[2],
        frame.user_bits.0[3],
        battery.map_or(0xFF, |b| b.min(100)),
    ])
}

/// Deterministic in-memory BLE provider for headless testing & Offline Prep Mode.
#[derive(Debug, Default)]
pub struct MockBleTimecodeProvider {
    devices: Vec<BleTimecodeDevice>,
    connected_idx: Option<usize>,
    pending_events: Vec<BleTimecodeEvent>,
}

impl MockBleTimecodeProvider {
    /// Create an empty mock BLE provider.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a simulated Tentacle Sync / Ambient LockitBT device.
    pub fn add_device(&mut self, device: BleTimecodeDevice) {
        self.pending_events
            .push(BleTimecodeEvent::DeviceDiscovered(device.clone()));
        self.devices.push(device);
    }

    /// Inject a raw BLE timecode packet from the currently connected device.
    pub fn push_raw_packet(&mut self, payload: &[u8]) -> Result<()> {
        let Some(idx) = self.connected_idx else {
            return Err(TimecodeError::BleError(
                "no BLE device connected".to_owned(),
            ));
        };
        let (frame, battery) = parse_ble_timecode_payload(payload)?;
        self.pending_events
            .push(BleTimecodeEvent::TimecodeUpdate(frame));
        if let Some(pct) = battery {
            if let Some(dev) = self.devices.get_mut(idx) {
                dev.battery_percent = Some(pct);
                self.pending_events.push(BleTimecodeEvent::BatteryUpdate {
                    device_id: dev.id.clone(),
                    percent: pct,
                });
            }
        }
        Ok(())
    }
}

impl BleTimecodeProvider for MockBleTimecodeProvider {
    fn scan(&mut self) -> Result<Vec<BleTimecodeDevice>> {
        Ok(self.devices.clone())
    }

    fn connect(&mut self, device_id: &str) -> Result<()> {
        let pos = self
            .devices
            .iter()
            .position(|d| d.id == device_id)
            .ok_or_else(|| TimecodeError::BleError(format!("device '{device_id}' not found")))?;
        if let Some(prev) = self.connected_idx {
            if let Some(d) = self.devices.get_mut(prev) {
                d.connected = false;
            }
        }
        if let Some(d) = self.devices.get_mut(pos) {
            d.connected = true;
        }
        self.connected_idx = Some(pos);
        self.pending_events.push(BleTimecodeEvent::Connected {
            device_id: device_id.to_owned(),
        });
        Ok(())
    }

    fn disconnect(&mut self) -> Result<()> {
        if let Some(idx) = self.connected_idx.take() {
            if let Some(dev) = self.devices.get_mut(idx) {
                dev.connected = false;
                self.pending_events.push(BleTimecodeEvent::Disconnected {
                    device_id: dev.id.clone(),
                });
            }
        }
        Ok(())
    }

    fn poll_events(&mut self) -> Vec<BleTimecodeEvent> {
        std::mem::take(&mut self.pending_events)
    }

    fn connected_device(&self) -> Option<&BleTimecodeDevice> {
        self.connected_idx.and_then(|i| self.devices.get(i))
    }
}

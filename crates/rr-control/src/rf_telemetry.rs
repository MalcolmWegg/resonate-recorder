//! Modular Wireless RF & Transmitter Battery Telemetry Plugins (Q41, `SIGNATURE_FEATURES.md` §5).
//!
//! Supports all 5 production sound receiver ecosystems strictly off the RT audio thread:
//! 1. Shure Axient Digital / ULX-D (ASCII TCP `:2202`)
//! 2. Sound Devices A20-Nexus / Astral (JSON/UDP)
//! 3. Wisycom (key-value UDP/TCP status frames)
//! 4. Lectrosonics (Wireless Designer / DSQD ASCII status frames)
//! 5. Sennheiser EW-DX / Spectera (SSC JSON-RPC)

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::{ControlError, Result};

/// Low transmitter battery alert threshold (`SIGNATURE_FEATURES.md` §5: `< 15%`).
pub const LOW_BATTERY_THRESHOLD_PCT: u8 = 15;
/// RF dropout alert threshold in dBm (`<= -95 dBm` treated as squelch/dropout risk).
pub const RF_DROPOUT_THRESHOLD_DBM: i16 = -95;

/// Supported wireless receiver brands (Q41).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RfBrand {
    ShureAxient,
    SoundDevicesA20,
    Wisycom,
    Lectrosonics,
    SennheiserEwDx,
}

/// Normalized RF & TX battery telemetry for one receiver channel mapped to a track strip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RfChannelTelemetry {
    pub brand: RfBrand,
    pub receiver_id: String,
    /// 1-based receiver slot/channel index.
    pub rx_channel: u16,
    /// Mapped logical Resonate Recorder track index (0-based), if assigned.
    pub mapped_track: Option<usize>,
    pub tx_name: String,
    pub frequency_mhz: f64,
    pub rf_level_dbm: i16,
    /// Normalized 0..=100 RF bar percentage for track strip overlay.
    pub rf_percent: u8,
    pub antenna_a_active: bool,
    pub antenna_b_active: bool,
    pub battery_percent: u8,
    pub battery_minutes_remaining: Option<u16>,
    pub tx_muted: bool,
    pub rf_dropout: bool,
    pub low_battery_alert: bool,
}

impl RfChannelTelemetry {
    /// Recompute normalized `rf_percent`, `rf_dropout`, and `low_battery_alert` flags.
    pub fn recompute_alerts(&mut self) {
        self.rf_percent = dbm_to_rf_percent(self.rf_level_dbm);
        if self.rf_level_dbm <= RF_DROPOUT_THRESHOLD_DBM
            || (!self.antenna_a_active && !self.antenna_b_active)
        {
            self.rf_dropout = true;
        }
        self.low_battery_alert = self.battery_percent < LOW_BATTERY_THRESHOLD_PCT;
    }
}

/// Trait implemented by every wireless RF receiver protocol plugin.
pub trait RfReceiverPlugin: Send + Sync {
    fn brand(&self) -> RfBrand;
    fn parse_frame(&self, receiver_id: &str, payload: &[u8]) -> Result<Vec<RfChannelTelemetry>>;
}

/// 1. Shure Axient Digital / ULX-D ASCII protocol (`< REP <ch> KEY VAL >`).
#[derive(Debug, Default)]
pub struct ShureAxientPlugin;

impl RfReceiverPlugin for ShureAxientPlugin {
    fn brand(&self) -> RfBrand {
        RfBrand::ShureAxient
    }

    fn parse_frame(&self, receiver_id: &str, payload: &[u8]) -> Result<Vec<RfChannelTelemetry>> {
        let text = std::str::from_utf8(payload)
            .map_err(|e| ControlError::Protocol(format!("invalid Shure UTF-8: {e}")))?;
        let mut by_ch: HashMap<u16, RfChannelTelemetry> = HashMap::new();

        for raw in text.split('>') {
            let trimmed = raw.trim();
            let Some(inner) = trimmed.strip_prefix('<') else {
                continue;
            };
            let tokens: Vec<&str> = inner.split_whitespace().collect();
            if tokens.len() < 4 || tokens[0] != "REP" {
                continue;
            }
            let Ok(ch) = tokens[1].parse::<u16>() else {
                continue;
            };
            let key = tokens[2];
            let val = tokens[3..].join(" ");
            let entry = by_ch
                .entry(ch)
                .or_insert_with(|| default_telemetry(RfBrand::ShureAxient, receiver_id, ch));
            match key {
                "CHAN_NAME" => entry.tx_name = val.trim_matches(['{', '}']).trim().to_owned(),
                "BATT_CHARGE" => {
                    if let Ok(pct) = val.parse::<u8>() {
                        entry.battery_percent = pct.min(100);
                    }
                }
                "BATT_RUN_TIME" => {
                    if let Ok(mins) = val.parse::<u16>() {
                        if mins < 65_530 {
                            entry.battery_minutes_remaining = Some(mins);
                        }
                    }
                }
                "RF_RSSI" | "RX_RF_LVL" => {
                    if let Ok(raw_lvl) = val.parse::<i16>() {
                        // Shure reports offset by +128 dBm on Axient (e.g. 68 -> -60 dBm) or signed dBm
                        entry.rf_level_dbm = if raw_lvl > 0 { raw_lvl - 128 } else { raw_lvl };
                    }
                }
                "RF_ANTENNA" => {
                    entry.antenna_a_active = val.starts_with('A');
                    entry.antenna_b_active = val.ends_with('B');
                }
                "FREQUENCY" => {
                    if let Ok(khz) = val.parse::<f64>() {
                        entry.frequency_mhz = if khz > 10_000.0 { khz / 1000.0 } else { khz };
                    }
                }
                "AUDIO_MUTE" => entry.tx_muted = val == "ON",
                _ => {}
            }
        }

        finalize_channel_map(by_ch)
    }
}

/// 2. Sound Devices A20-Nexus / Astral JSON UDP telemetry plugin.
#[derive(Debug, Default)]
pub struct SoundDevicesA20Plugin;

#[derive(Deserialize)]
struct A20ChannelPacket {
    channel: u16,
    #[serde(default)]
    tx_name: String,
    #[serde(default)]
    freq_mhz: f64,
    #[serde(default = "default_dbm")]
    rf_dbm: i16,
    #[serde(default)]
    batt_pct: u8,
    batt_mins: Option<u16>,
    #[serde(default = "default_true")]
    ant_a: bool,
    #[serde(default = "default_true")]
    ant_b: bool,
    #[serde(default)]
    muted: bool,
}

fn default_dbm() -> i16 {
    -110
}
fn default_true() -> bool {
    true
}

impl RfReceiverPlugin for SoundDevicesA20Plugin {
    fn brand(&self) -> RfBrand {
        RfBrand::SoundDevicesA20
    }

    fn parse_frame(&self, receiver_id: &str, payload: &[u8]) -> Result<Vec<RfChannelTelemetry>> {
        let items: Vec<A20ChannelPacket> = serde_json::from_slice(payload)
            .map_err(|e| ControlError::Protocol(format!("invalid A20-Nexus JSON: {e}")))?;
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let mut t = default_telemetry(RfBrand::SoundDevicesA20, receiver_id, item.channel);
            t.tx_name = item.tx_name;
            t.frequency_mhz = item.freq_mhz;
            t.rf_level_dbm = item.rf_dbm;
            t.battery_percent = item.batt_pct.min(100);
            t.battery_minutes_remaining = item.batt_mins;
            t.antenna_a_active = item.ant_a;
            t.antenna_b_active = item.ant_b;
            t.tx_muted = item.muted;
            t.recompute_alerts();
            out.push(t);
        }
        Ok(out)
    }
}

/// 3. Wisycom MCR54 / MRK key-value telemetry parser (`CH=1;NAME=Lav1;RF=-64;BATT=82;FREQ=542.200;ANT=AB`).
#[derive(Debug, Default)]
pub struct WisycomPlugin;

impl RfReceiverPlugin for WisycomPlugin {
    fn brand(&self) -> RfBrand {
        RfBrand::Wisycom
    }

    fn parse_frame(&self, receiver_id: &str, payload: &[u8]) -> Result<Vec<RfChannelTelemetry>> {
        parse_kv_telemetry(RfBrand::Wisycom, receiver_id, payload, ';')
    }
}

/// 4. Lectrosonics DSQD / Wireless Designer status line parser (`CH=1 NAME=Boom RF=-58 BATT=44 FREQ=566.100 ANT=A`).
#[derive(Debug, Default)]
pub struct LectrosonicsPlugin;

impl RfReceiverPlugin for LectrosonicsPlugin {
    fn brand(&self) -> RfBrand {
        RfBrand::Lectrosonics
    }

    fn parse_frame(&self, receiver_id: &str, payload: &[u8]) -> Result<Vec<RfChannelTelemetry>> {
        parse_kv_telemetry(RfBrand::Lectrosonics, receiver_id, payload, ' ')
    }
}

/// 5. Sennheiser EW-DX / Spectera SSC JSON-RPC telemetry plugin.
#[derive(Debug, Default)]
pub struct SennheiserEwDxPlugin;

#[derive(Deserialize)]
struct SscTelemetryPacket {
    rx_channel: u16,
    #[serde(default)]
    name: String,
    #[serde(default)]
    rf_dbm: i16,
    #[serde(default)]
    battery_charge: u8,
    #[serde(default)]
    frequency_khz: f64,
    #[serde(default)]
    mute: bool,
    #[serde(default = "default_true")]
    rf_link_ok: bool,
}

impl RfReceiverPlugin for SennheiserEwDxPlugin {
    fn brand(&self) -> RfBrand {
        RfBrand::SennheiserEwDx
    }

    fn parse_frame(&self, receiver_id: &str, payload: &[u8]) -> Result<Vec<RfChannelTelemetry>> {
        let pkt: SscTelemetryPacket = serde_json::from_slice(payload)
            .map_err(|e| ControlError::Protocol(format!("invalid Sennheiser SSC JSON: {e}")))?;
        let mut t = default_telemetry(RfBrand::SennheiserEwDx, receiver_id, pkt.rx_channel);
        t.tx_name = pkt.name;
        t.rf_level_dbm = pkt.rf_dbm;
        t.battery_percent = pkt.battery_charge.min(100);
        t.frequency_mhz = pkt.frequency_khz / 1000.0;
        t.tx_muted = pkt.mute;
        t.antenna_a_active = pkt.rf_link_ok;
        t.antenna_b_active = pkt.rf_link_ok;
        t.rf_dropout = !pkt.rf_link_ok;
        t.recompute_alerts();
        Ok(vec![t])
    }
}

/// Central RF telemetry registry mapping receiver channels to Resonate Recorder Lav tracks.
#[derive(Debug, Default)]
pub struct RfTelemetryRegistry {
    track_map: HashMap<(RfBrand, String, u16), usize>,
    latest: HashMap<(RfBrand, String, u16), RfChannelTelemetry>,
}

impl RfTelemetryRegistry {
    pub fn bind_track(
        &mut self,
        brand: RfBrand,
        receiver_id: impl Into<String>,
        rx_channel: u16,
        track_index: usize,
    ) {
        self.track_map
            .insert((brand, receiver_id.into(), rx_channel), track_index);
    }

    pub fn ingest(
        &mut self,
        plugin: &dyn RfReceiverPlugin,
        receiver_id: &str,
        payload: &[u8],
    ) -> Result<usize> {
        let mut items = plugin.parse_frame(receiver_id, payload)?;
        let count = items.len();
        for mut item in items.drain(..) {
            let key = (item.brand, item.receiver_id.clone(), item.rx_channel);
            item.mapped_track = self.track_map.get(&key).copied();
            item.recompute_alerts();
            self.latest.insert(key, item);
        }
        Ok(count)
    }

    pub fn snapshot(&self) -> Vec<RfChannelTelemetry> {
        let mut list: Vec<RfChannelTelemetry> = self.latest.values().cloned().collect();
        list.sort_by(|a, b| {
            a.mapped_track
                .cmp(&b.mapped_track)
                .then_with(|| a.rx_channel.cmp(&b.rx_channel))
        });
        list
    }

    pub fn low_battery_alerts(&self) -> Vec<&RfChannelTelemetry> {
        self.latest
            .values()
            .filter(|t| t.low_battery_alert)
            .collect()
    }

    pub fn rf_dropout_alerts(&self) -> Vec<&RfChannelTelemetry> {
        self.latest.values().filter(|t| t.rf_dropout).collect()
    }
}

fn parse_kv_telemetry(
    brand: RfBrand,
    receiver_id: &str,
    payload: &[u8],
    delim: char,
) -> Result<Vec<RfChannelTelemetry>> {
    let text = std::str::from_utf8(payload)
        .map_err(|e| ControlError::Protocol(format!("invalid RF UTF-8: {e}")))?;
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut t = default_telemetry(brand, receiver_id, 1);
        let mut saw_field = false;
        for token in trimmed.split(delim) {
            let Some((k, v)) = token.trim().split_once('=') else {
                continue;
            };
            saw_field = true;
            match k.to_ascii_uppercase().as_str() {
                "CH" => {
                    if let Ok(ch) = v.parse::<u16>() {
                        t.rx_channel = ch;
                    }
                }
                "NAME" => t.tx_name = v.to_owned(),
                "RF" => {
                    if let Ok(dbm) = v.parse::<i16>() {
                        t.rf_level_dbm = dbm;
                    }
                }
                "BATT" => {
                    if let Ok(pct) = v.parse::<u8>() {
                        t.battery_percent = pct.min(100);
                    }
                }
                "MINS" => t.battery_minutes_remaining = v.parse::<u16>().ok(),
                "FREQ" => {
                    if let Ok(f) = v.parse::<f64>() {
                        t.frequency_mhz = f;
                    }
                }
                "ANT" => {
                    t.antenna_a_active = v.contains('A');
                    t.antenna_b_active = v.contains('B');
                }
                "MUTE" => t.tx_muted = v == "1" || v.eq_ignore_ascii_case("ON"),
                _ => {}
            }
        }
        if saw_field {
            t.recompute_alerts();
            out.push(t);
        }
    }
    if out.is_empty() {
        return Err(ControlError::Protocol(
            "no valid RF telemetry fields found".into(),
        ));
    }
    Ok(out)
}

fn default_telemetry(brand: RfBrand, receiver_id: &str, rx_channel: u16) -> RfChannelTelemetry {
    RfChannelTelemetry {
        brand,
        receiver_id: receiver_id.to_owned(),
        rx_channel,
        mapped_track: None,
        tx_name: format!("RX {rx_channel}"),
        frequency_mhz: 0.0,
        rf_level_dbm: -110,
        rf_percent: 0,
        antenna_a_active: true,
        antenna_b_active: true,
        battery_percent: 100,
        battery_minutes_remaining: None,
        tx_muted: false,
        rf_dropout: false,
        low_battery_alert: false,
    }
}

fn finalize_channel_map(map: HashMap<u16, RfChannelTelemetry>) -> Result<Vec<RfChannelTelemetry>> {
    if map.is_empty() {
        return Err(ControlError::Protocol("no Shure REP messages found".into()));
    }
    let mut out: Vec<RfChannelTelemetry> = map
        .into_values()
        .map(|mut t| {
            t.recompute_alerts();
            t
        })
        .collect();
    out.sort_by_key(|t| t.rx_channel);
    Ok(out)
}

fn dbm_to_rf_percent(dbm: i16) -> u8 {
    // Map -105 dBm -> 0%, -45 dBm -> 100%
    let clamped = dbm.clamp(-105, -45);
    (((clamped + 105) as i32 * 100) / 60) as u8
}

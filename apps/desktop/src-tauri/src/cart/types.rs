//! Shared serializable DTOs exchanged between the Tauri v2 backend and React frontend.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiTransportState {
    Idle,
    PreRoll,
    Recording,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDto {
    pub index: usize,
    pub number: usize,
    pub name: String,
    pub role: String,
    pub color_group: String,
    pub armed: bool,
    pub solo: bool,
    pub pfl: bool,
    pub mute: bool,
    pub stereo_linked_next: bool,
    /// Trim on the headphones and mix only; the recorded track stays as it came in. The same
    /// goes for `hpf_hz` (0 = off), `phase_invert` and the automixer.
    pub gain_db: f32,
    #[serde(default)]
    pub hpf_hz: f32,
    #[serde(default)]
    pub phase_invert: bool,
    pub pan: f32,
    pub dugan_mode: String,
    pub dugan_weight_db: f32,
    pub dugan_gr_db: f32,
    /// Hardware input channel (`None` = unpatched / silent; `-1` on the IPC wire).
    #[serde(with = "crate::audio::input_route::serde_opt_source")]
    pub input_source: Option<usize>,
    pub ltc_channel: bool,
    /// Has the mixer's voice on SLATE and nothing else. It is patched to the talkback mic.
    #[serde(default)]
    pub slate: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeDto {
    pub id: String,
    pub scene: String,
    pub take: u32,
    pub roll: String,
    pub tc_start: String,
    pub duration_secs: f64,
    pub duration_tc: String,
    pub track_count: usize,
    pub circled: bool,
    pub wild_track: bool,
    pub false_take: bool,
    pub notes: String,
    pub filename: String,
    #[serde(default)]
    pub file_path: Option<String>,
    pub verified: bool,
    pub track_names: Vec<String>,
    /// Sample rate the take was actually recorded at (absent for legacy rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    /// Read-back SHA-256 of the primary file (`None` until verification has run).
    #[serde(default)]
    pub sha256: Option<String>,
    /// `Some(true)` only when a backup copy exists and its SHA-256 matches the primary;
    /// `Some(false)` = mirror mismatch/missing; `None` = no mirror drive (or not checked yet).
    #[serde(default)]
    pub mirror_verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<String>,
    /// Edited in the take list, and a file does not say so yet (or has the old name or roll).
    #[serde(default)]
    pub edit_owed: bool,
    /// Its files are on their way to the folder of another roll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving: Option<crate::takes::take_move::Moving>,
    /// What its files will be called after an edit, without the ending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveDto {
    pub id: String,
    pub role: String,
    pub label: String,
    pub path: String,
    pub volume_guid: String,
    pub free_gb: f64,
    pub remaining_hhmm: String,
    pub status: String,
    pub queue_pct: u8,
    pub verified_count: usize,
}

/// How the computer is powered, on one that has a battery (or a UPS it can read).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerDto {
    pub on_battery: bool,
    pub percent: Option<u8>,
    pub minutes_left: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorDto {
    pub output_mode: String,
    pub source: String,
    pub solo_mode: String,
    pub dim: bool,
    pub slate_active: bool,
    pub private_line_active: bool,
    pub mix_limiter_enabled: bool,
    pub meter_tap: String,
    pub level_pct: u8,
}

/// Levels to a hundredth of a dB. They go to the screen 60 times a second, and all their digits
/// made the message twice as long.
fn short<S: serde::Serializer>(levels: &[f32], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(levels.iter().map(|db| (db * 100.0).round() / 100.0))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeterFrameDto {
    pub timecode: String,
    pub frames_recorded: u64,
    /// Sample rate of the take. The interface may not run at the project's.
    pub rec_sample_rate: u32,
    #[serde(serialize_with = "short")]
    pub peaks_dbfs: Vec<f32>,
    #[serde(serialize_with = "short")]
    pub rms_dbfs: Vec<f32>,
    #[serde(serialize_with = "short")]
    pub peak_hold_dbfs: Vec<f32>,
    /// The recorded input clipped, wherever the meters are tapped.
    pub clipped: Vec<bool>,
    /// Level on every hardware input of the interface, patched or not.
    #[serde(serialize_with = "short")]
    pub input_peaks_dbfs: Vec<f32>,
    /// Output buses in the order of the output matrix (-96 = silent or off).
    #[serde(serialize_with = "short")]
    pub bus_peaks_dbfs: Vec<f32>,
    #[serde(serialize_with = "short")]
    pub dugan_gr_db: Vec<f32>,
    /// Empty while no window shows the spectrum.
    #[serde(serialize_with = "short")]
    pub spectrum_bins: Vec<f32>,
    pub dpc_peak_us: u64,
    pub dpc_p99_us: u64,
    pub dpc_severity: String,
    pub tc_source: String,
    pub tc_locked: bool,
    /// Badge text: `TC LOCKED`, `JAMMED`, `LTC LOST`, `FREE-RUN`, `REC RUN`, ...
    pub tc_status: String,
    /// User bits being stamped and sent right now (`"12 22 26 00"`).
    pub user_bits: String,
    /// Backend-raised health banners (device loss, dropouts, write/mirror failures).
    pub banners: Vec<BannerDto>,
    /// Changes when backend state was modified outside a UI command; UI re-reads state.
    pub state_rev: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BannerDto {
    pub id: String,
    pub severity: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullStateDto {
    pub project: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub notes: String,
    pub fps: String,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub pre_roll_secs: u8,
    pub transport: UiTransportState,
    pub timecode: String,
    pub tc_source: String,
    pub tc_locked: bool,
    /// Badge text: `TC LOCKED`, `JAMMED`, `LTC LOST`, `FREE-RUN`, `REC RUN`, ...
    pub tc_status: String,
    /// User bits being stamped and sent right now (`"12 22 26 00"`).
    pub user_bits: String,
    pub tc_mode: crate::timecode::tc_settings::TcMode,
    pub ubits_config: crate::timecode::tc_settings::UbitsConfig,
    /// AUTO-ROLL: `off`, `armed`, `rolling`, ... (see `auto_roll.rs`).
    pub auto_roll: String,
    pub tone_active: bool,
    pub hold_tone_on_rec: bool,
    pub wild_armed: bool,
    pub prep_mode: bool,
    pub drives: Vec<DriveDto>,
    /// `None` = no battery.
    #[serde(default)]
    pub power: Option<PowerDto>,
    pub tracks: Vec<TrackDto>,
    pub takes: Vec<TakeDto>,
    pub monitor: MonitorDto,
    pub banners: Vec<BannerDto>,
    pub dpc_peak_us: u64,
    pub dpc_p99_us: u64,
    pub dpc_severity: String,
    /// Another value: the recording drive has brought another show, load the screens again.
    #[serde(default)]
    pub show_rev: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportExportResultDto {
    pub format: String,
    pub filename: String,
    pub byte_len: usize,
    pub preview: String,
    /// Drives the file could not be written to, although it is on another one.
    pub not_saved: Option<String>,
}

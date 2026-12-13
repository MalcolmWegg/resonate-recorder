//! Unified external control actions, events, live status snapshot, and `rr-daemon` command bridge.

use std::time::{SystemTime, UNIX_EPOCH};

use rr_daemon::DaemonCommand;
use serde::{Deserialize, Serialize};

use crate::rf_telemetry::RfChannelTelemetry;

/// Source subsystem that originated a control command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlSource {
    HttpApi,
    WebSocket,
    WebCompanion,
    Osc,
    Midi,
    MackieControl,
    MixingStation,
    GpioSerial,
    FootPedal,
    Hotkey,
}

/// Metadata update payload sent from Stream Deck, OSC, Web Companion, or MIDI surfaces.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MetadataPatch {
    pub scene: Option<String>,
    pub take: Option<u32>,
    pub roll: Option<String>,
    pub notes: Option<String>,
    pub circled: Option<bool>,
    pub wild_track: Option<bool>,
    pub false_take: Option<bool>,
}

/// Unified control action dispatched from any external hardware or network interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ControlAction {
    Record,
    Stop,
    ToggleRecord,
    Play,
    MarkCircle,
    MarkFalseTake,
    MarkWildTrack,
    MarkCue {
        label: String,
    },
    SceneStepLetter,
    SceneStepNumber,
    TakeIncrement,
    TakeDecrement,
    UpdateMetadata(MetadataPatch),
    SetTrackArm {
        track: usize,
        armed: bool,
    },
    SetTrackSolo {
        track: usize,
        solo: bool,
    },
    SetTrackMute {
        track: usize,
        mute: bool,
    },
    SetTrackGain {
        track: usize,
        gain_db: f32,
    },
    SetTrackName {
        track: usize,
        name: String,
    },
    /// Q62: Voice Slate (Mix L/R + Video Village + HP; dims HP).
    SlatePtt {
        active: bool,
    },
    SlateLatchToggle,
    /// Q62: Private Line (Boom Op / A2 IFB ONLY — hard-blocked from Mix & ISOs).
    PrivateLinePtt {
        active: bool,
    },
    PrivateLineLatchToggle,
    ToggleTone,
    ClearSolos,
    ResetDriver,
    NewRoll,
    /// Q61: Mixing Station console preamp/phantom/mute control.
    ConsolePreamp {
        channel: u16,
        gain_db: Option<f32>,
        phantom_48v: Option<bool>,
        mute: Option<bool>,
    },
}

impl ControlAction {
    /// Convert actions that map directly onto `rr-daemon` IPC commands.
    pub fn to_daemon_command(&self) -> Option<DaemonCommand> {
        match self {
            Self::Record => Some(DaemonCommand::Record),
            Self::Stop => Some(DaemonCommand::Stop),
            Self::MarkFalseTake => Some(DaemonCommand::MarkFalseTake),
            Self::MarkCue { label } => Some(DaemonCommand::MarkCue {
                label: label.clone(),
            }),
            Self::SetTrackArm { track, armed } => Some(DaemonCommand::ArmTrack {
                track_index: *track,
                armed: *armed,
            }),
            Self::UpdateMetadata(patch) => Some(DaemonCommand::SetSlate {
                scene: patch.scene.clone(),
                take: patch.take,
                roll: patch.roll.clone(),
                notes: patch.notes.clone(),
            }),
            Self::ResetDriver => Some(DaemonCommand::ResetDriver),
            _ => None,
        }
    }
}

/// Timestamped control event placed on the non-RT command queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlEvent {
    pub source: ControlSource,
    pub action: ControlAction,
    pub timestamp_ms: u64,
}

impl ControlEvent {
    pub fn now(source: ControlSource, action: ControlAction) -> Self {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        Self {
            source,
            action,
            timestamp_ms,
        }
    }
}

/// Live status snapshot served over HTTP `/api/status`, WebSocket `/ws`, and OSC broadcast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlStatus {
    pub recording: bool,
    pub transport_state: String,
    pub timecode: String,
    pub fps: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub notes: String,
    pub circled: bool,
    pub wild_track: bool,
    pub false_take: bool,
    pub armed_tracks: u16,
    pub total_tracks: u16,
    pub primary_drive_ok: bool,
    pub backup_drive_ok: bool,
    pub slate_active: bool,
    pub private_line_active: bool,
    pub tone_active: bool,
    pub dpc_healthy: bool,
    /// Per-channel peak dBFS snapshot for Stream Deck / OSC meter clients.
    pub meter_peaks_dbfs: Vec<f32>,
    /// Live wireless RF/TX battery overlay (`SIGNATURE_FEATURES.md` §5, Q41).
    pub rf_channels: Vec<RfChannelTelemetry>,
}

impl Default for ControlStatus {
    fn default() -> Self {
        Self {
            recording: false,
            transport_state: "IDLE".to_owned(),
            timecode: "00:00:00:00".to_owned(),
            fps: "23.976".to_owned(),
            roll: "S001".to_owned(),
            scene: "1".to_owned(),
            take: 1,
            notes: String::new(),
            circled: false,
            wild_track: false,
            false_take: false,
            armed_tracks: 0,
            total_tracks: 64,
            primary_drive_ok: true,
            backup_drive_ok: true,
            slate_active: false,
            private_line_active: false,
            tone_active: false,
            dpc_healthy: true,
            meter_peaks_dbfs: Vec::new(),
            rf_channels: Vec::new(),
        }
    }
}

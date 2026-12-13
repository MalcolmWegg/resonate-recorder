//! Mixing Station Universal Console Bridge (Q61) — unified OSC + REST/WS integration
//! unlocking 30+ consoles (X32/Wing, SQ/Avantis/dLive, Yamaha DM3/QL/CL, M32, Soundcraft).
//!
//! Enforces Q42/Q61 Fill-Empty-Only name sync by default so custom actor names are never clobbered.

use serde::{Deserialize, Serialize};

use crate::command::{ControlAction, ControlEvent, ControlSource};
use crate::error::{ControlError, Result};
use crate::osc::{OscArg, OscMessage};

/// Channel name/color sync policy between Mixing Station console channels and local tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NameSyncPolicy {
    /// Default (Q42/Q61): only populate tracks whose name is empty or generic (`Track N` / `Ch N`).
    #[default]
    FillEmptyOnly,
    /// Explicit user override: overwrite all mapped track names and colors from the console.
    OverwriteAll,
}

/// Snapshot of a single Mixing Station console channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsoleChannelInfo {
    /// 1-based console channel index (`1..=64`).
    pub channel: u16,
    pub name: String,
    /// Hex RGB color string (e.g. `"#00BCD4"`).
    pub color_hex: Option<String>,
    pub preamp_gain_db: f32,
    pub phantom_48v: bool,
    pub muted: bool,
}

/// Local recorder track descriptor updated during console sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTrackSlot {
    pub track_index: usize,
    pub console_channel: u16,
    pub name: String,
    pub color_hex: Option<String>,
}

/// Summary of applied console-to-recorder track name/color updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSyncDiff {
    pub updated_tracks: Vec<(usize, String, Option<String>)>,
    pub skipped_custom_tracks: usize,
}

/// Bidirectional console user-button mapping (`Mixing Station` -> `Resonate Recorder`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleUserButtonMap {
    pub rec_button_id: u16,
    pub stop_button_id: u16,
    pub false_take_button_id: u16,
    pub slate_mute_group: u8,
    pub pl_mute_group: u8,
}

impl Default for ConsoleUserButtonMap {
    fn default() -> Self {
        Self {
            rec_button_id: 1,
            stop_button_id: 2,
            false_take_button_id: 3,
            slate_mute_group: 1,
            pl_mute_group: 2,
        }
    }
}

/// Synchronize console channel names & colors into local track slots under `policy`.
pub fn sync_channel_names_and_colors(
    local_tracks: &mut [LocalTrackSlot],
    console_channels: &[ConsoleChannelInfo],
    policy: NameSyncPolicy,
) -> ChannelSyncDiff {
    let mut updated_tracks = Vec::new();
    let mut skipped_custom_tracks = 0usize;

    for slot in local_tracks.iter_mut() {
        let Some(ch) = console_channels
            .iter()
            .find(|c| c.channel == slot.console_channel)
        else {
            continue;
        };
        let console_name = ch.name.trim();
        if console_name.is_empty() {
            continue;
        }
        let can_overwrite = match policy {
            NameSyncPolicy::OverwriteAll => true,
            NameSyncPolicy::FillEmptyOnly => is_default_or_empty_name(&slot.name),
        };
        if can_overwrite {
            slot.name = console_name.to_owned();
            if ch.color_hex.is_some() {
                slot.color_hex = ch.color_hex.clone();
            }
            updated_tracks.push((slot.track_index, slot.name.clone(), slot.color_hex.clone()));
        } else {
            skipped_custom_tracks += 1;
        }
    }

    ChannelSyncDiff {
        updated_tracks,
        skipped_custom_tracks,
    }
}

/// Build Mixing Station unified OSC message to adjust preamp gain (dB).
pub fn encode_preamp_gain_osc(channel: u16, gain_db: f32) -> OscMessage {
    OscMessage::new(
        format!("/ch/{channel}/preamp/gain"),
        vec![OscArg::Float(gain_db)],
    )
}

/// Build Mixing Station unified OSC message to toggle 48V phantom power.
pub fn encode_phantom_48v_osc(channel: u16, enabled: bool) -> OscMessage {
    OscMessage::new(
        format!("/ch/{channel}/preamp/phantom"),
        vec![OscArg::Int(i32::from(enabled))],
    )
}

/// Build Mixing Station unified OSC message to toggle channel mute.
pub fn encode_channel_mute_osc(channel: u16, muted: bool) -> OscMessage {
    OscMessage::new(
        format!("/ch/{channel}/mix/on"),
        vec![OscArg::Int(i32::from(!muted))],
    )
}

/// Build Mixing Station OSC message to trigger console `SLATE` or `PL` mute group (Q61/Q62).
pub fn encode_comms_mute_group_osc(
    map: &ConsoleUserButtonMap,
    is_private_line: bool,
    active: bool,
) -> OscMessage {
    let group = if is_private_line {
        map.pl_mute_group
    } else {
        map.slate_mute_group
    };
    // Mute group off (0) unmutes the comms path when active=true
    OscMessage::new(
        format!("/mutegroup/{group}/on"),
        vec![OscArg::Int(i32::from(!active))],
    )
}

/// Translate an inbound Mixing Station OSC message (User Buttons / preamp / mute / name)
/// into a `ControlEvent`.
pub fn parse_mixing_station_osc(
    msg: &OscMessage,
    button_map: &ConsoleUserButtonMap,
) -> Option<ControlEvent> {
    let arg0 = msg.args.first();
    // Console User Buttons: `/userbutton/{id}` -> REC / STOP / FALSE TAKE
    if let Some(rest) = msg.address.strip_prefix("/userbutton/") {
        let id: u16 = rest.split('/').next()?.parse().ok()?;
        let pressed = arg0.is_none_or(OscArg::as_bool);
        if !pressed {
            return None;
        }
        let action = if id == button_map.rec_button_id {
            ControlAction::Record
        } else if id == button_map.stop_button_id {
            ControlAction::Stop
        } else if id == button_map.false_take_button_id {
            ControlAction::MarkFalseTake
        } else {
            return None;
        };
        return Some(ControlEvent::now(ControlSource::MixingStation, action));
    }

    // Console channel updates: `/ch/{n}/...`
    if let Some(rest) = msg.address.strip_prefix("/ch/") {
        let (ch_str, subpath) = rest.split_once('/')?;
        let channel: u16 = ch_str.parse().ok()?;
        let track = usize::from(channel.checked_sub(1)?);
        let action = match subpath {
            "cfg/name" => ControlAction::SetTrackName {
                track,
                name: arg0?.as_str()?.to_owned(),
            },
            "preamp/gain" => ControlAction::ConsolePreamp {
                channel,
                gain_db: arg0?.as_f32(),
                phantom_48v: None,
                mute: None,
            },
            "preamp/phantom" => ControlAction::ConsolePreamp {
                channel,
                gain_db: None,
                phantom_48v: Some(arg0?.as_bool()),
                mute: None,
            },
            "mix/on" => ControlAction::ConsolePreamp {
                channel,
                gain_db: None,
                phantom_48v: None,
                mute: Some(!arg0?.as_bool()),
            },
            _ => return None,
        };
        return Some(ControlEvent::now(ControlSource::MixingStation, action));
    }

    None
}

/// Parse Mixing Station HTTP REST `/console/channels` JSON array into `ConsoleChannelInfo`.
pub fn parse_mixing_station_rest_channels(json: &str) -> Result<Vec<ConsoleChannelInfo>> {
    serde_json::from_str::<Vec<ConsoleChannelInfo>>(json)
        .map_err(|e| ControlError::Protocol(format!("invalid Mixing Station JSON: {e}")))
}

fn is_default_or_empty_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    for prefix in ["track ", "trk ", "ch ", "iso ", "input "] {
        if let Some(num) = lower.strip_prefix(prefix) {
            if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

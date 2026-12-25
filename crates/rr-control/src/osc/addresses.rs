//! What each `/resonate/*` address does, and what is told to those who listen.

use super::{OscArg, OscMessage};
use crate::command::{ControlAction, ControlStatus, MetadataPatch};

/// Addresses that do something when a button goes down.
const ONE_PRESS: [&str; 8] = [
    "/resonate/record",
    "/resonate/stop",
    "/resonate/circle",
    "/resonate/false_take",
    "/resonate/false-take",
    "/resonate/wild_track",
    "/resonate/wild-track",
    "/resonate/tone",
];

/// Translate a standard `/resonate/*` OSC message into a `ControlAction`.
pub fn osc_message_to_action(msg: &OscMessage) -> Option<ControlAction> {
    let arg0 = msg.args.first();
    let address = msg.address.as_str();
    // The buttons of a touch panel send 1 when pressed and 0 when let go. That is one press.
    if ONE_PRESS.contains(&address) && arg0.is_some_and(|a| !a.as_bool()) {
        return None;
    }
    match address {
        "/resonate/record" => Some(ControlAction::Record),
        "/resonate/stop" => Some(ControlAction::Stop),
        "/resonate/circle" => Some(ControlAction::MarkCircle),
        "/resonate/false_take" | "/resonate/false-take" => Some(ControlAction::MarkFalseTake),
        "/resonate/wild_track" | "/resonate/wild-track" => Some(ControlAction::MarkWildTrack),
        "/resonate/tone" => Some(ControlAction::ToggleTone),
        "/resonate/slate" => Some(match arg0 {
            Some(a) => ControlAction::SlatePtt {
                active: a.as_bool(),
            },
            None => ControlAction::SlateLatchToggle,
        }),
        "/resonate/pl" | "/resonate/private_line" => Some(match arg0 {
            Some(a) => ControlAction::PrivateLinePtt {
                active: a.as_bool(),
            },
            None => ControlAction::PrivateLineLatchToggle,
        }),
        "/resonate/scene" => arg0?.as_str().map(|s| {
            ControlAction::UpdateMetadata(MetadataPatch {
                scene: Some(s.to_owned()),
                ..MetadataPatch::default()
            })
        }),
        "/resonate/take" => {
            let take_num = match arg0? {
                OscArg::Int(v) if *v > 0 => *v as u32,
                OscArg::Float(f) if *f >= 1.0 => f.round() as u32,
                OscArg::String(s) => s.trim_start_matches('T').parse::<u32>().ok()?,
                _ => return None,
            };
            Some(ControlAction::UpdateMetadata(MetadataPatch {
                take: Some(take_num),
                ..MetadataPatch::default()
            }))
        }
        "/resonate/roll" => arg0?.as_str().map(|s| {
            ControlAction::UpdateMetadata(MetadataPatch {
                roll: Some(s.to_owned()),
                ..MetadataPatch::default()
            })
        }),
        "/resonate/notes" => arg0?.as_str().map(|s| {
            ControlAction::UpdateMetadata(MetadataPatch {
                notes: Some(s.to_owned()),
                ..MetadataPatch::default()
            })
        }),
        other => parse_track_osc(other, arg0),
    }
}

fn parse_track_osc(address: &str, arg0: Option<&OscArg>) -> Option<ControlAction> {
    let rest = address.strip_prefix("/resonate/track/")?;
    let (idx_str, cmd) = rest.split_once('/')?;
    let track_1based: usize = idx_str.parse().ok()?;
    let track = track_1based.checked_sub(1)?;
    match cmd {
        "arm" => Some(ControlAction::SetTrackArm {
            track,
            armed: arg0.is_none_or(OscArg::as_bool),
        }),
        "solo" => Some(ControlAction::SetTrackSolo {
            track,
            solo: arg0.is_none_or(OscArg::as_bool),
        }),
        "mute" => Some(ControlAction::SetTrackMute {
            track,
            mute: arg0.is_none_or(OscArg::as_bool),
        }),
        "gain" => Some(ControlAction::SetTrackGain {
            track,
            gain_db: arg0?.as_f32().filter(|db| db.is_finite())?,
        }),
        "name" => Some(ControlAction::SetTrackName {
            track,
            name: arg0?.as_str()?.to_owned(),
        }),
        _ => None,
    }
}

/// Build outbound `/resonate/status/*` and `/resonate/meter/*` OSC messages for clients.
pub fn build_status_osc_messages(status: &ControlStatus) -> Vec<OscMessage> {
    let mut msgs = vec![
        OscMessage::new(
            "/resonate/status/tc",
            vec![OscArg::String(status.timecode.clone())],
        ),
        OscMessage::new(
            "/resonate/status/state",
            vec![OscArg::String(status.transport_state.clone())],
        ),
        OscMessage::new(
            "/resonate/status/recording",
            vec![OscArg::Int(i32::from(status.recording))],
        ),
        OscMessage::new(
            "/resonate/status/scene",
            vec![OscArg::String(status.scene.clone())],
        ),
        OscMessage::new(
            "/resonate/status/take",
            vec![OscArg::Int(status.take as i32)],
        ),
    ];
    for (idx, &peak) in status.meter_peaks_dbfs.iter().enumerate() {
        msgs.push(OscMessage::new(
            format!("/resonate/meter/{}", idx + 1),
            vec![OscArg::Float(peak)],
        ));
    }
    msgs
}

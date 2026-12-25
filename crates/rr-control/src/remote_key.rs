//! What one button of a MIDI controller or one footswitch can do.

use serde::{Deserialize, Serialize};

use crate::command::ControlAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteKey {
    Record,
    Stop,
    Circle,
    FalseTake,
    WildTrack,
    /// Open as long as the button is held.
    Slate,
    /// Open as long as the button is held.
    PrivateLine,
    Tone,
    ClearSolos,
}

impl RemoteKey {
    pub fn press(self) -> ControlAction {
        match self {
            Self::Record => ControlAction::Record,
            Self::Stop => ControlAction::Stop,
            Self::Circle => ControlAction::MarkCircle,
            Self::FalseTake => ControlAction::MarkFalseTake,
            Self::WildTrack => ControlAction::MarkWildTrack,
            Self::Slate => ControlAction::SlatePtt { active: true },
            Self::PrivateLine => ControlAction::PrivateLinePtt { active: true },
            Self::Tone => ControlAction::ToggleTone,
            Self::ClearSolos => ControlAction::ClearSolos,
        }
    }

    /// What letting go does. Only the talk keys care.
    pub fn release(self) -> Option<ControlAction> {
        match self {
            Self::Slate => Some(ControlAction::SlatePtt { active: false }),
            Self::PrivateLine => Some(ControlAction::PrivateLinePtt { active: false }),
            _ => None,
        }
    }
}

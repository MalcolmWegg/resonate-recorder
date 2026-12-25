//! Footswitches on the input pins of a serial port (CTS, DSR, DCD, RI), command lines from a
//! small controller on the same port, and the line that lights its lamps.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::command::ControlAction;
use crate::remote_key::RemoteKey;

/// Contacts bounce for some milliseconds.
const DEBOUNCE_MS: u64 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpioPin {
    Cts,
    Dsr,
    Dcd,
    Ri,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpioPinBinding {
    pub pin: GpioPin,
    pub key: RemoteKey,
}

/// REC, STOP, SLATE and PRIVATE LINE on the four pins.
pub fn usual_pins() -> Vec<GpioPinBinding> {
    [
        (GpioPin::Cts, RemoteKey::Record),
        (GpioPin::Dsr, RemoteKey::Stop),
        (GpioPin::Dcd, RemoteKey::Slate),
        (GpioPin::Ri, RemoteKey::PrivateLine),
    ]
    .map(|(pin, key)| GpioPinBinding { pin, key })
    .to_vec()
}

#[derive(Debug, Clone, Copy)]
struct PinState {
    /// How the pin was when the port was opened: a switch that rests closed counts as open.
    rest: bool,
    high: bool,
    since_ms: u64,
}

/// Turns the pins of one opened port into key presses. Never presses by itself: how the pins
/// are at the first look is how they rest.
#[derive(Debug, Default)]
pub struct GpioController {
    bindings: Vec<GpioPinBinding>,
    pins: HashMap<GpioPin, PinState>,
}

impl GpioController {
    pub fn new(bindings: Vec<GpioPinBinding>) -> Self {
        Self {
            bindings,
            pins: HashMap::new(),
        }
    }

    pub fn update_pin(&mut self, pin: GpioPin, high: bool, now_ms: u64) -> Option<ControlAction> {
        let key = self.bindings.iter().find(|b| b.pin == pin)?.key;
        let Some(state) = self.pins.get_mut(&pin) else {
            let first = PinState {
                rest: high,
                high,
                since_ms: now_ms,
            };
            self.pins.insert(pin, first);
            return None;
        };
        if state.high == high || now_ms.saturating_sub(state.since_ms) < DEBOUNCE_MS {
            return None;
        }
        (state.high, state.since_ms) = (high, now_ms);
        if high == state.rest {
            key.release()
        } else {
            Some(key.press())
        }
    }

    /// The port is gone: let go of what was held.
    pub fn let_go(&mut self) -> Vec<ControlAction> {
        let held = |b: &&GpioPinBinding| self.pins.get(&b.pin).is_some_and(|p| p.high != p.rest);
        let keys: Vec<RemoteKey> = self.bindings.iter().filter(held).map(|b| b.key).collect();
        self.pins.clear();
        keys.into_iter().filter_map(RemoteKey::release).collect()
    }
}

/// One line such as `REC` or `SLATE=1` from a controller.
pub fn parse_serial_command_line(line: &str) -> Option<ControlAction> {
    let action = match line.trim().to_ascii_uppercase().as_str() {
        "REC" | "RECORD" => ControlAction::Record,
        "STOP" => ControlAction::Stop,
        "FALSE" | "FALSE_TAKE" => ControlAction::MarkFalseTake,
        "CIRCLE" => ControlAction::MarkCircle,
        "WILD" | "WILD_TRACK" => ControlAction::MarkWildTrack,
        "SLATE=1" | "SLATE ON" => ControlAction::SlatePtt { active: true },
        "SLATE=0" | "SLATE OFF" => ControlAction::SlatePtt { active: false },
        "PL=1" | "PL ON" => ControlAction::PrivateLinePtt { active: true },
        "PL=0" | "PL OFF" => ControlAction::PrivateLinePtt { active: false },
        _ => return None,
    };
    Some(action)
}

/// Sent to the controller whenever one of the three changes.
pub fn encode_tally_frame(recording: bool, slate_active: bool, pl_active: bool) -> String {
    format!(
        "TALLY REC={} SLATE={} PL={}\r\n",
        u8::from(recording),
        u8::from(slate_active),
        u8::from(pl_active)
    )
}

//! GPIO / Serial RS-232 contact closure trigger & tally controller (Q43).
//!
//! Supports debounced RS-232 control pins (CTS/DSR/DCD/RI/Aux) for camera tally / external
//! footswitch / cart GPO contact closures, plus ASCII serial line commands and tally outputs.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::command::{ControlAction, ControlEvent, ControlSource};

/// Physical RS-232 / GPIO contact-closure input pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GpioPin {
    Cts,
    Dsr,
    Dcd,
    Ri,
    Aux(u8),
}

/// Electrical polarity of a contact closure pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PinPolarity {
    #[default]
    ActiveHigh,
    ActiveLow,
}

/// Edge-triggered action vs momentary Push-to-Talk (`SLATE` / `PL`) pin behavior.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GpioTriggerMode {
    /// Fire `action` once on logical inactive -> active edge.
    RisingEdge(ControlAction),
    /// Fire `on_press` when asserted and `on_release` when released (e.g. PTT Slate/PL).
    Momentary {
        on_press: ControlAction,
        on_release: ControlAction,
    },
}

/// Configuration for a single GPIO / RS-232 input line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpioPinBinding {
    pub pin: GpioPin,
    pub polarity: PinPolarity,
    pub debounce_ms: u64,
    pub mode: GpioTriggerMode,
}

#[derive(Debug, Clone, Copy)]
struct PinState {
    logical_active: bool,
    last_transition_ms: u64,
}

/// Debounced GPIO / RS-232 contact-closure state machine.
#[derive(Debug, Default)]
pub struct GpioController {
    bindings: HashMap<GpioPin, GpioPinBinding>,
    states: HashMap<GpioPin, PinState>,
}

impl GpioController {
    /// Create a controller with sensible cart defaults:
    /// - `CTS` -> `Record`
    /// - `DSR` -> `Stop`
    /// - `DCD` -> `SlatePtt` momentary
    /// - `RI`  -> `PrivateLinePtt` momentary
    pub fn with_cart_defaults() -> Self {
        let mut ctrl = Self::default();
        ctrl.bind(GpioPinBinding {
            pin: GpioPin::Cts,
            polarity: PinPolarity::ActiveHigh,
            debounce_ms: 25,
            mode: GpioTriggerMode::RisingEdge(ControlAction::Record),
        });
        ctrl.bind(GpioPinBinding {
            pin: GpioPin::Dsr,
            polarity: PinPolarity::ActiveHigh,
            debounce_ms: 25,
            mode: GpioTriggerMode::RisingEdge(ControlAction::Stop),
        });
        ctrl.bind(GpioPinBinding {
            pin: GpioPin::Dcd,
            polarity: PinPolarity::ActiveHigh,
            debounce_ms: 20,
            mode: GpioTriggerMode::Momentary {
                on_press: ControlAction::SlatePtt { active: true },
                on_release: ControlAction::SlatePtt { active: false },
            },
        });
        ctrl.bind(GpioPinBinding {
            pin: GpioPin::Ri,
            polarity: PinPolarity::ActiveHigh,
            debounce_ms: 20,
            mode: GpioTriggerMode::Momentary {
                on_press: ControlAction::PrivateLinePtt { active: true },
                on_release: ControlAction::PrivateLinePtt { active: false },
            },
        });
        ctrl
    }

    pub fn bind(&mut self, binding: GpioPinBinding) {
        self.bindings.insert(binding.pin, binding);
    }

    /// Feed a raw hardware pin level sample at `now_ms`; emits a `ControlEvent` if a valid
    /// debounced edge occurred.
    pub fn update_pin(
        &mut self,
        pin: GpioPin,
        raw_high: bool,
        now_ms: u64,
    ) -> Option<ControlEvent> {
        let binding = self.bindings.get(&pin)?;
        let logical = match binding.polarity {
            PinPolarity::ActiveHigh => raw_high,
            PinPolarity::ActiveLow => !raw_high,
        };

        let prev = self.states.get(&pin).copied();
        if let Some(st) = prev {
            if st.logical_active == logical {
                return None;
            }
            if now_ms.saturating_sub(st.last_transition_ms) < binding.debounce_ms {
                return None;
            }
        } else if !logical {
            // Initialize resting low state without firing a spurious release event
            self.states.insert(
                pin,
                PinState {
                    logical_active: false,
                    last_transition_ms: now_ms,
                },
            );
            return None;
        }

        self.states.insert(
            pin,
            PinState {
                logical_active: logical,
                last_transition_ms: now_ms,
            },
        );

        let action = match &binding.mode {
            GpioTriggerMode::RisingEdge(act) if logical => Some(act.clone()),
            GpioTriggerMode::RisingEdge(_) => None,
            GpioTriggerMode::Momentary {
                on_press,
                on_release,
            } => Some(if logical {
                on_press.clone()
            } else {
                on_release.clone()
            }),
        }?;

        Some(ControlEvent::now(ControlSource::GpioSerial, action))
    }
}

/// Parse an ASCII RS-232 serial command line (`REC`, `STOP`, `FALSE`, `WILD`, `SLATE=1`, `PL=1`).
pub fn parse_serial_command_line(line: &str) -> Option<ControlEvent> {
    let cmd = line.trim().to_ascii_uppercase();
    let action = match cmd.as_str() {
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
    Some(ControlEvent::now(ControlSource::GpioSerial, action))
}

/// Encode an outbound RS-232 tally status frame for external RED-LIGHT / cart indicators.
pub fn encode_tally_frame(recording: bool, slate_active: bool, pl_active: bool) -> String {
    format!(
        "TALLY REC={} SLATE={} PL={}\r\n",
        u8::from(recording),
        u8::from(slate_active),
        u8::from(pl_active)
    )
}

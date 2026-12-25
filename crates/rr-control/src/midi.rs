//! MIDI: messages, MIDI Machine Control, and buttons of any controller that the operator taught.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::command::ControlAction;
use crate::error::{ControlError, Result};
use crate::remote_key::RemoteKey;

/// MIDI Machine Control (MMC) transport commands (`F0 7F <dev> 06 <cmd> F7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MmcCommand {
    Stop = 0x01,
    Play = 0x02,
    RecordStrobe = 0x06,
    RecordExit = 0x07,
    Pause = 0x09,
}

/// Parsed raw MIDI 1.0 message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MidiMessage {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    ControlChange {
        channel: u8,
        controller: u8,
        value: u8,
    },
    PitchBend {
        channel: u8,
        value: u16,
    },
    MtcQuarterFrame(u8),
    SysEx(Vec<u8>),
}

/// Which button of a controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MidiBindingKey {
    Note { channel: u8, note: u8 },
    ControlChange { channel: u8, controller: u8 },
}

/// Parse raw MIDI 1.0 wire bytes into a `MidiMessage`.
pub fn parse_midi_bytes(bytes: &[u8]) -> Result<MidiMessage> {
    let first = *bytes
        .first()
        .ok_or_else(|| ControlError::Protocol("empty MIDI message".into()))?;
    if first == 0xF0 {
        if *bytes.last().unwrap_or(&0) != 0xF7 || bytes.len() < 2 {
            return Err(ControlError::Protocol("unterminated MIDI SysEx".into()));
        }
        return Ok(MidiMessage::SysEx(bytes.to_vec()));
    }
    if first == 0xF1 {
        let data = *bytes
            .get(1)
            .ok_or_else(|| ControlError::Protocol("truncated MTC quarter frame".into()))?;
        return Ok(MidiMessage::MtcQuarterFrame(data));
    }

    let status = first & 0xF0;
    let channel = first & 0x0F;
    if bytes.len() < 3 {
        return Err(ControlError::Protocol(
            "truncated 3-byte MIDI message".into(),
        ));
    }
    let d1 = bytes[1] & 0x7F;
    let d2 = bytes[2] & 0x7F;

    match status {
        0x80 => Ok(MidiMessage::NoteOff {
            channel,
            note: d1,
            velocity: d2,
        }),
        0x90 => {
            if d2 == 0 {
                Ok(MidiMessage::NoteOff {
                    channel,
                    note: d1,
                    velocity: 0,
                })
            } else {
                Ok(MidiMessage::NoteOn {
                    channel,
                    note: d1,
                    velocity: d2,
                })
            }
        }
        0xB0 => Ok(MidiMessage::ControlChange {
            channel,
            controller: d1,
            value: d2,
        }),
        0xE0 => Ok(MidiMessage::PitchBend {
            channel,
            value: u16::from(d1) | (u16::from(d2) << 7),
        }),
        _ => Err(ControlError::Protocol(format!(
            "unsupported MIDI status byte 0x{first:02X}"
        ))),
    }
}

/// Encode an MMC SysEx transport command (`F0 7F <device_id> 06 <cmd> F7`).
pub fn encode_mmc_sysex(device_id: u8, cmd: MmcCommand) -> Vec<u8> {
    vec![0xF0, 0x7F, device_id & 0x7F, 0x06, cmd as u8, 0xF7]
}

/// Decode an MMC SysEx frame if valid.
pub fn decode_mmc_sysex(sysex: &[u8]) -> Option<MmcCommand> {
    if sysex.len() >= 6 && sysex[0] == 0xF0 && sysex[1] == 0x7F && sysex[3] == 0x06 {
        return match sysex[4] {
            0x01 => Some(MmcCommand::Stop),
            0x02 => Some(MmcCommand::Play),
            0x06 => Some(MmcCommand::RecordStrobe),
            0x07 => Some(MmcCommand::RecordExit),
            0x09 => Some(MmcCommand::Pause),
            _ => None,
        };
    }
    None
}

/// Turns what a MIDI controller sends into actions: MMC, and the keys the operator taught it.
#[derive(Debug, Default)]
pub struct MidiRouter {
    learning: Option<RemoteKey>,
    keys: Vec<MidiKey>,
    /// Last value of every taught controller, 0 for a note that was let go.
    last: HashMap<MidiBindingKey, u8>,
}

/// One button of a controller and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiKey {
    pub on: MidiBindingKey,
    pub key: RemoteKey,
}

#[derive(Debug, Default)]
pub struct MidiRoutingResult {
    pub action: Option<ControlAction>,
    /// The button that was just taught.
    pub learned: Option<MidiKey>,
    /// Nothing taught and no MMC: for the surface, if there is one.
    pub unused: Option<MidiMessage>,
}

impl MidiRouter {
    pub fn new(keys: Vec<MidiKey>) -> Self {
        Self {
            keys,
            ..Self::default()
        }
    }

    /// The next button that is pressed does `key` from then on. `None`: no longer.
    pub fn learn(&mut self, key: Option<RemoteKey>) {
        self.learning = key;
    }

    pub fn learning(&self) -> Option<RemoteKey> {
        self.learning
    }

    pub fn keys(&self) -> &[MidiKey] {
        &self.keys
    }

    pub fn handle_bytes(&mut self, raw: &[u8]) -> Result<MidiRoutingResult> {
        let msg = parse_midi_bytes(raw)?;
        let mut res = MidiRoutingResult::default();
        let (on, value) = match &msg {
            MidiMessage::SysEx(sysex) => {
                res.action = decode_mmc_sysex(sysex).map(mmc_action);
                return Ok(res);
            }
            MidiMessage::NoteOn { channel, note, .. } => (note_key(*channel, *note), 127),
            MidiMessage::NoteOff { channel, note, .. } => (note_key(*channel, *note), 0),
            MidiMessage::ControlChange {
                channel,
                controller,
                value,
            } => {
                let (channel, controller) = (*channel, *controller);
                let on = MidiBindingKey::ControlChange {
                    channel,
                    controller,
                };
                (on, *value)
            }
            MidiMessage::PitchBend { .. } => {
                res.unused = Some(msg);
                return Ok(res);
            }
            MidiMessage::MtcQuarterFrame(_) => return Ok(res),
        };
        let before = self.last.insert(on, value).unwrap_or(0);
        if value >= PRESSED {
            if let Some(key) = self.learning.take() {
                self.keys.retain(|k| k.on != on && k.key != key);
                let learned = MidiKey { on, key };
                self.keys.push(learned);
                res.learned = Some(learned);
                return Ok(res);
            }
        }
        match self.keys.iter().find(|k| k.on == on) {
            // A knob passes the middle once. A pedal that never sends 0 sends 127 every time.
            Some(k) if value >= PRESSED && (before < PRESSED || value == 127) => {
                res.action = Some(k.key.press());
            }
            Some(k) if value < PRESSED && before >= PRESSED => res.action = k.key.release(),
            Some(_) => {}
            None => res.unused = Some(msg),
        }
        Ok(res)
    }

    /// The controller is gone: let go of what was held.
    pub fn let_go(&mut self) -> Vec<ControlAction> {
        let last = std::mem::take(&mut self.last);
        let held = |k: &&MidiKey| last.get(&k.on).is_some_and(|v| *v >= PRESSED);
        let keys = self.keys.iter().filter(held);
        keys.filter_map(|k| k.key.release()).collect()
    }
}

/// From this value on a controller counts as pressed.
const PRESSED: u8 = 64;

fn note_key(channel: u8, note: u8) -> MidiBindingKey {
    MidiBindingKey::Note { channel, note }
}

fn mmc_action(command: MmcCommand) -> ControlAction {
    match command {
        MmcCommand::RecordStrobe => ControlAction::Record,
        MmcCommand::Stop | MmcCommand::RecordExit | MmcCommand::Pause => ControlAction::Stop,
        MmcCommand::Play => ControlAction::Play,
    }
}

//! MIDI 1.0 codec, MIDI Machine Control (MMC), bidirectional Mackie Control Universal (Q45),
//! MTC passthrough to `rr-timecode::MtcParser`, and serializable MIDI Learn (`SPEC.md` §2.2.6).

use std::collections::HashMap;

use rr_timecode::{FrameRate, MtcParser, TimecodeFrame};
use serde::{Deserialize, Serialize};

use crate::command::{ControlAction, ControlEvent, ControlSource};
use crate::error::{ControlError, Result};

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

/// Key used in `MidiLearnMap` to bind arbitrary CC or Note triggers to any `ControlAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MidiBindingKey {
    Note { channel: u8, note: u8 },
    ControlChange { channel: u8, controller: u8 },
}

/// Bidirectional Mackie Control Universal (MCU) feedback snapshot (Q45).
#[derive(Debug, Clone, Default)]
pub struct MackieSurfaceFeedback {
    pub recording: bool,
    pub playing: bool,
    pub timecode: String,
    /// Up to 8 visible fader strips: `(name_7chars, gain_db, rec_led, solo_led, mute_led)`.
    pub strips: Vec<(String, f32, bool, bool, bool)>,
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

/// Generate full bidirectional Mackie Control Universal (MCU) feedback packets (Q45):
/// motorized fader pitch-bend, REC/Solo/Mute LEDs, 7-segment TC display, and LCD scribble strip.
pub fn encode_mackie_feedback(fb: &MackieSurfaceFeedback) -> Vec<Vec<u8>> {
    let mut out = Vec::new();

    // Transport LEDs: Stop (0x5D), Play (0x5E), Rec (0x5F)
    out.push(vec![0x90, 0x5F, if fb.recording { 0x7F } else { 0x00 }]);
    out.push(vec![0x90, 0x5E, if fb.playing { 0x7F } else { 0x00 }]);
    out.push(vec![
        0x90,
        0x5D,
        if !fb.recording && !fb.playing {
            0x7F
        } else {
            0x00
        },
    ]);

    // Channel strips (0..8): motorized fader + Rec/Solo/Mute LEDs + LCD scribble strip
    let mut lcd = vec![0xF0, 0x00, 0x00, 0x66, 0x14, 0x12, 0x00];
    for (idx, (name, gain_db, rec, solo, mute)) in fb.strips.iter().take(8).enumerate() {
        let ch = idx as u8;
        let pb = db_to_mcu_fader(*gain_db);
        out.push(vec![0xE0 | ch, (pb & 0x7F) as u8, ((pb >> 7) & 0x7F) as u8]);
        out.push(vec![0x90, ch, if *rec { 0x7F } else { 0x00 }]);
        out.push(vec![0x90, 0x08 + ch, if *solo { 0x7F } else { 0x00 }]);
        out.push(vec![0x90, 0x10 + ch, if *mute { 0x7F } else { 0x00 }]);

        // 7-char fixed cell per channel on MCU LCD top row
        let mut cell = [b' '; 7];
        for (i, b) in name.bytes().take(7).enumerate() {
            cell[i] = if b.is_ascii_graphic() { b } else { b' ' };
        }
        lcd.extend_from_slice(&cell);
    }
    lcd.push(0xF7);
    if !fb.strips.is_empty() {
        out.push(lcd);
    }

    // 7-segment Timecode display CCs (`0x40` rightmost digit .. `0x49` leftmost)
    let digits: Vec<u8> = fb
        .timecode
        .bytes()
        .filter(|b| b.is_ascii_digit())
        .rev()
        .take(10)
        .collect();
    for (i, &ascii) in digits.iter().enumerate() {
        let val = ascii - b'0' + 0x30;
        out.push(vec![0xB0, 0x40 + i as u8, val & 0x7F]);
    }

    out
}

/// MIDI router combining MMC, Mackie Control Universal, MTC passthrough, and MIDI Learn.
#[derive(Debug, Default)]
pub struct MidiRouter {
    mtc: MtcParser,
    learn_target: Option<ControlAction>,
    learned: HashMap<MidiBindingKey, ControlAction>,
    pub mackie_enabled: bool,
}

/// Output produced by feeding one raw MIDI packet into `MidiRouter`.
#[derive(Debug, Default)]
pub struct MidiRoutingResult {
    pub event: Option<ControlEvent>,
    pub mtc_frame: Option<TimecodeFrame>,
    pub learned_binding: Option<MidiBindingKey>,
}

impl MidiRouter {
    pub fn new(mackie_enabled: bool) -> Self {
        Self {
            mtc: MtcParser::new(Some(FrameRate::Fps23_976)),
            learn_target: None,
            learned: HashMap::new(),
            mackie_enabled,
        }
    }

    /// Arm MIDI Learn so the very next Note On or CC binds to `action`.
    pub fn start_learn(&mut self, action: ControlAction) {
        self.learn_target = Some(action);
    }

    pub fn bind(&mut self, key: MidiBindingKey, action: ControlAction) {
        self.learned.insert(key, action);
    }

    pub fn bindings(&self) -> &HashMap<MidiBindingKey, ControlAction> {
        &self.learned
    }

    /// Route raw MIDI 1.0 bytes through MTC, MIDI Learn, MMC, and Mackie Control.
    pub fn handle_bytes(&mut self, raw: &[u8]) -> Result<MidiRoutingResult> {
        let msg = parse_midi_bytes(raw)?;
        let mut res = MidiRoutingResult::default();

        // 1. MTC Quarter-Frame or Full-Frame SysEx passthrough -> rr-timecode
        match &msg {
            MidiMessage::MtcQuarterFrame(_) => {
                if let Ok(Some(frame)) = self.mtc.parse_message(raw) {
                    res.mtc_frame = Some(frame);
                }
                return Ok(res);
            }
            MidiMessage::SysEx(sysex) => {
                if let Ok(Some(frame)) = self.mtc.parse_message(sysex) {
                    res.mtc_frame = Some(frame);
                    return Ok(res);
                }
                if let Some(mmc) = decode_mmc_sysex(sysex) {
                    let action = match mmc {
                        MmcCommand::RecordStrobe => ControlAction::Record,
                        MmcCommand::Stop | MmcCommand::RecordExit | MmcCommand::Pause => {
                            ControlAction::Stop
                        }
                        MmcCommand::Play => ControlAction::Play,
                    };
                    res.event = Some(ControlEvent::now(ControlSource::Midi, action));
                    return Ok(res);
                }
                return Ok(res);
            }
            _ => {}
        }

        // 2. MIDI Learn capture
        if let Some(target_action) = self.learn_target.take() {
            let key = match msg {
                MidiMessage::NoteOn { channel, note, .. } => {
                    Some(MidiBindingKey::Note { channel, note })
                }
                MidiMessage::ControlChange {
                    channel,
                    controller,
                    ..
                } => Some(MidiBindingKey::ControlChange {
                    channel,
                    controller,
                }),
                _ => None,
            };
            if let Some(k) = key {
                self.learned.insert(k, target_action);
                res.learned_binding = Some(k);
                return Ok(res);
            }
            self.learn_target = Some(target_action);
        }

        // 3. Explicit user MIDI Learn bindings take precedence
        match msg {
            MidiMessage::NoteOn { channel, note, .. } => {
                if let Some(action) = self.learned.get(&MidiBindingKey::Note { channel, note }) {
                    res.event = Some(ControlEvent::now(ControlSource::Midi, action.clone()));
                    return Ok(res);
                }
            }
            MidiMessage::ControlChange {
                channel,
                controller,
                value,
            } if value > 0 => {
                if let Some(action) = self.learned.get(&MidiBindingKey::ControlChange {
                    channel,
                    controller,
                }) {
                    res.event = Some(ControlEvent::now(ControlSource::Midi, action.clone()));
                    return Ok(res);
                }
            }
            _ => {}
        }

        // 4. Mackie Control Universal surface decoding
        if self.mackie_enabled {
            if let Some(action) = decode_mackie_message(&msg) {
                res.event = Some(ControlEvent::now(ControlSource::MackieControl, action));
            }
        }

        Ok(res)
    }
}

fn decode_mackie_message(msg: &MidiMessage) -> Option<ControlAction> {
    match *msg {
        MidiMessage::NoteOn {
            channel: 0, note, ..
        } => match note {
            0x5F => Some(ControlAction::Record),
            0x5D => Some(ControlAction::Stop),
            0x5E => Some(ControlAction::Play),
            0x00..=0x07 => Some(ControlAction::SetTrackArm {
                track: usize::from(note),
                armed: true,
            }),
            0x08..=0x0F => Some(ControlAction::SetTrackSolo {
                track: usize::from(note - 0x08),
                solo: true,
            }),
            0x10..=0x17 => Some(ControlAction::SetTrackMute {
                track: usize::from(note - 0x10),
                mute: true,
            }),
            _ => None,
        },
        MidiMessage::PitchBend { channel, value } if channel < 8 => {
            Some(ControlAction::SetTrackGain {
                track: usize::from(channel),
                gain_db: mcu_fader_to_db(value),
            })
        }
        _ => None,
    }
}

fn mcu_fader_to_db(val_14bit: u16) -> f32 {
    let norm = f32::from(val_14bit.min(16_383)) / 16_383.0;
    // Map 0..1 linearly across -60 dB .. +10 dB (0 dB around ~0.857)
    -60.0 + norm * 70.0
}

fn db_to_mcu_fader(gain_db: f32) -> u16 {
    let norm = ((gain_db.clamp(-60.0, 10.0) + 60.0) / 70.0).clamp(0.0, 1.0);
    (norm * 16_383.0).round() as u16
}

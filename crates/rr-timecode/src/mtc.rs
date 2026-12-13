//! Zero-allocation MIDI Timecode (MTC) Quarter-Frame (`0xF1`) and Full-Frame SysEx parser & encoder.

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
use crate::types::{Timecode, TimecodeFrame, TimecodeSource, UserBits};

/// 2-bit SMPTE framerate code carried by MIDI Timecode (MMA RP-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MtcRate {
    /// Code `0`: 24 fps (also used for 23.976 pull-down over MTC).
    Fps24 = 0,
    /// Code `1`: 25 fps.
    Fps25 = 1,
    /// Code `2`: 29.97 Drop-Frame.
    Fps29_97Df = 2,
    /// Code `3`: 30 fps (also used for 29.97 NDF over MTC).
    Fps30 = 3,
}

impl MtcRate {
    /// Decode from the 2-bit MTC rate field (`0..=3`).
    pub fn from_code(code: u8) -> Result<Self> {
        match code & 0x03 {
            0 => Ok(Self::Fps24),
            1 => Ok(Self::Fps25),
            2 => Ok(Self::Fps29_97Df),
            3 => Ok(Self::Fps30),
            _ => Err(TimecodeError::InvalidMtc("invalid MTC rate code")),
        }
    }

    /// Encode a [`FrameRate`] into the closest 2-bit MTC code.
    pub const fn from_framerate(rate: FrameRate) -> Self {
        match rate {
            FrameRate::Fps23_976 | FrameRate::Fps24 => Self::Fps24,
            FrameRate::Fps25 => Self::Fps25,
            FrameRate::Fps29_97Df => Self::Fps29_97Df,
            FrameRate::Fps29_97Ndf | FrameRate::Fps30 => Self::Fps30,
        }
    }

    /// Convert to a [`FrameRate`], preserving project pull-down (`23.976` / `29.97 NDF`) if matching.
    pub const fn to_framerate(self, project_hint: Option<FrameRate>) -> FrameRate {
        match (self, project_hint) {
            (Self::Fps24, Some(FrameRate::Fps23_976)) => FrameRate::Fps23_976,
            (Self::Fps24, _) => FrameRate::Fps24,
            (Self::Fps25, _) => FrameRate::Fps25,
            (Self::Fps29_97Df, _) => FrameRate::Fps29_97Df,
            (Self::Fps30, Some(FrameRate::Fps29_97Ndf)) => FrameRate::Fps29_97Ndf,
            (Self::Fps30, _) => FrameRate::Fps30,
        }
    }
}

/// Zero-allocation streaming MIDI Timecode parser supporting both Quarter-Frame (`0xF1`)
/// and Full-Frame SysEx (`F0 7F <dev> 01 01 <hr> <mn> <sc> <fr> F7`) messages.
#[derive(Debug, Clone)]
pub struct MtcParser {
    project_hint: Option<FrameRate>,
    /// Quarter-frame nibbles `[piece 0 .. piece 7]`.
    qf_nibbles: [u8; 8],
    /// Next expected quarter-frame piece index (`0..=7`).
    expected_piece: u8,
    /// True after receiving `0xF1` status byte, awaiting its data byte.
    expecting_qf_data: bool,
    /// Fixed-size SysEx assembly buffer (`10` bytes for MTC full-frame).
    sysex_buf: [u8; 10],
    sysex_len: usize,
    in_sysex: bool,
    /// Count of rejected out-of-order / malformed quarter-frame pieces.
    rejected_pieces: u64,
}

impl Default for MtcParser {
    fn default() -> Self {
        Self::new(None)
    }
}

impl MtcParser {
    /// Create a new MTC parser with an optional project [`FrameRate`] hint for pull-down resolution.
    pub const fn new(project_hint: Option<FrameRate>) -> Self {
        Self {
            project_hint,
            qf_nibbles: [0u8; 8],
            expected_piece: 0,
            expecting_qf_data: false,
            sysex_buf: [0u8; 10],
            sysex_len: 0,
            in_sysex: false,
            rejected_pieces: 0,
        }
    }

    /// Number of quarter-frame pieces rejected due to out-of-order or duplicate indices.
    pub const fn rejected_pieces(&self) -> u64 {
        self.rejected_pieces
    }

    /// Reset partial quarter-frame and SysEx state.
    pub fn reset(&mut self) {
        self.qf_nibbles = [0u8; 8];
        self.expected_piece = 0;
        self.expecting_qf_data = false;
        self.sysex_len = 0;
        self.in_sysex = false;
    }

    /// Parse a single complete MIDI message slice (2-byte `F1 <data>` or 10-byte Full-Frame SysEx).
    pub fn parse_message(&mut self, msg: &[u8]) -> Result<Option<TimecodeFrame>> {
        if msg.len() == 2 && msg[0] == 0xF1 {
            return self.handle_quarter_frame_data(msg[1]);
        }
        if msg.len() == 10 && msg[0] == 0xF0 && msg[9] == 0xF7 {
            return self.parse_full_frame_sysex(msg).map(Some);
        }
        Err(TimecodeError::InvalidMtc(
            "expected 2-byte quarter-frame (0xF1) or 10-byte MTC full-frame SysEx",
        ))
    }

    /// Feed a single raw MIDI byte into the streaming parser (zero-alloc).
    pub fn push_byte(&mut self, byte: u8) -> Result<Option<TimecodeFrame>> {
        // Real-time messages (0xF8..=0xFF) may interleave inside SysEx without aborting it.
        if byte >= 0xF8 {
            return Ok(None);
        }

        if byte == 0xF0 {
            self.in_sysex = true;
            self.expecting_qf_data = false;
            self.sysex_buf[0] = 0xF0;
            self.sysex_len = 1;
            return Ok(None);
        }

        if self.in_sysex {
            if byte == 0xF7 {
                self.in_sysex = false;
                if self.sysex_len == 9 {
                    self.sysex_buf[9] = 0xF7;
                    let buf = self.sysex_buf;
                    self.sysex_len = 0;
                    return self.parse_full_frame_sysex(&buf).map(Some);
                }
                self.sysex_len = 0;
                return Ok(None);
            }
            if byte >= 0x80 {
                // Unexpected non-RT status aborts SysEx.
                self.in_sysex = false;
                self.sysex_len = 0;
            } else {
                if self.sysex_len < 9 {
                    self.sysex_buf[self.sysex_len] = byte;
                }
                self.sysex_len = self.sysex_len.saturating_add(1);
                return Ok(None);
            }
        }

        if byte == 0xF1 {
            self.expecting_qf_data = true;
            return Ok(None);
        }

        if self.expecting_qf_data {
            self.expecting_qf_data = false;
            if byte >= 0x80 {
                return Err(TimecodeError::InvalidMtc(
                    "quarter-frame data byte has MSB set",
                ));
            }
            return self.handle_quarter_frame_data(byte);
        }

        Ok(None)
    }

    fn handle_quarter_frame_data(&mut self, data: u8) -> Result<Option<TimecodeFrame>> {
        if data & 0x80 != 0 {
            return Err(TimecodeError::InvalidMtc("quarter-frame data byte >= 0x80"));
        }
        let piece = (data >> 4) & 0x07;
        let nibble = data & 0x0F;

        if piece != self.expected_piece {
            self.rejected_pieces = self.rejected_pieces.saturating_add(1);
            // If piece 0 arrives, allow immediate resync to start of next 8-piece cycle.
            if piece == 0 {
                self.qf_nibbles[0] = nibble;
                self.expected_piece = 1;
            } else {
                self.expected_piece = 0;
            }
            return Err(TimecodeError::InvalidMtc(
                "out-of-order or duplicate quarter-frame piece",
            ));
        }

        self.qf_nibbles[usize::from(piece)] = nibble;
        if piece < 7 {
            self.expected_piece = piece + 1;
            return Ok(None);
        }

        // Piece 7 completed — assemble full timecode and reset for next cycle.
        self.expected_piece = 0;
        let frames = ((self.qf_nibbles[1] & 0x01) << 4) | self.qf_nibbles[0];
        let seconds = ((self.qf_nibbles[3] & 0x03) << 4) | self.qf_nibbles[2];
        let minutes = ((self.qf_nibbles[5] & 0x03) << 4) | self.qf_nibbles[4];
        let hours = ((self.qf_nibbles[7] & 0x01) << 4) | self.qf_nibbles[6];
        let mtc_rate = MtcRate::from_code((self.qf_nibbles[7] >> 1) & 0x03)?;
        let rate = mtc_rate.to_framerate(self.project_hint);
        let tc = Timecode::validated(hours, minutes, seconds, frames, rate)?;

        Ok(Some(TimecodeFrame {
            tc,
            rate,
            user_bits: UserBits::ZERO,
            source: TimecodeSource::Mtc,
            sample_position: None,
            color_frame: false,
            clock_sync: false,
        }))
    }

    fn parse_full_frame_sysex(&mut self, msg: &[u8]) -> Result<TimecodeFrame> {
        if msg.len() != 10
            || msg[0] != 0xF0
            || msg[1] != 0x7F
            || msg[3] != 0x01
            || msg[4] != 0x01
            || msg[9] != 0xF7
        {
            return Err(TimecodeError::InvalidMtc(
                "invalid MTC full-frame SysEx header",
            ));
        }

        // Full-frame resets any in-progress quarter-frame assembly (§3.2).
        self.expected_piece = 0;

        let hr_byte = msg[5];
        let mn_byte = msg[6];
        let sc_byte = msg[7];
        let fr_byte = msg[8];
        if (hr_byte | mn_byte | sc_byte | fr_byte) & 0x80 != 0 {
            return Err(TimecodeError::InvalidMtc("SysEx timecode byte has MSB set"));
        }

        let mtc_rate = MtcRate::from_code((hr_byte >> 5) & 0x03)?;
        let hours = hr_byte & 0x1F;
        let rate = mtc_rate.to_framerate(self.project_hint);
        let tc = Timecode::validated(hours, mn_byte, sc_byte, fr_byte, rate)?;

        Ok(TimecodeFrame {
            tc,
            rate,
            user_bits: UserBits::ZERO,
            source: TimecodeSource::Mtc,
            sample_position: None,
            color_frame: false,
            clock_sync: false,
        })
    }
}

/// Encode a `Timecode` and `FrameRate` into a 10-byte MTC Full-Frame SysEx message.
pub fn encode_full_frame_sysex(tc: Timecode, rate: FrameRate, device_id: u8) -> Result<[u8; 10]> {
    tc.validate(rate)?;
    let rate_bits = (MtcRate::from_framerate(rate) as u8) << 5;
    let hr = rate_bits | (tc.hours & 0x1F);
    Ok([
        0xF0,
        0x7F,
        device_id & 0x7F,
        0x01,
        0x01,
        hr,
        tc.minutes,
        tc.seconds,
        tc.frames,
        0xF7,
    ])
}

/// Encode a `Timecode` and `FrameRate` into 8 sequential 2-byte MTC Quarter-Frame messages.
pub fn encode_quarter_frames(tc: Timecode, rate: FrameRate) -> Result<[[u8; 2]; 8]> {
    tc.validate(rate)?;
    let rate_code = MtcRate::from_framerate(rate) as u8;
    let pieces = [
        tc.frames & 0x0F,
        (tc.frames >> 4) & 0x01,
        tc.seconds & 0x0F,
        (tc.seconds >> 4) & 0x03,
        tc.minutes & 0x0F,
        (tc.minutes >> 4) & 0x03,
        tc.hours & 0x0F,
        ((rate_code & 0x03) << 1) | ((tc.hours >> 4) & 0x01),
    ];
    let mut out = [[0u8; 2]; 8];
    for (idx, nibble) in pieces.iter().enumerate() {
        out[idx] = [0xF1, ((idx as u8) << 4) | (nibble & 0x0F)];
    }
    Ok(out)
}

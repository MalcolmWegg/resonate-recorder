//! SMPTE 12M-1 80-bit LTC frame bit packing and unpacking.

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
use crate::types::{Timecode, UserBits};

/// Forward SMPTE 12M 16-bit sync word (bits 64..=79 transmitted MSB-first: `0011 1111 1111 1101`).
pub const LTC_SYNC_WORD: u16 = 0x3FFD;
/// Bitwise complement of [`LTC_SYNC_WORD`] (for bit-inverted streams).
pub const LTC_SYNC_WORD_INVERTED: u16 = !LTC_SYNC_WORD;
/// Reverse-direction sync word (`1011 1111 1111 1100`).
pub const LTC_SYNC_WORD_REVERSE: u16 = 0xBFFC;

/// Complete 80-bit SMPTE 12M LTC frame payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LtcFrame {
    pub tc: Timecode,
    pub drop_frame: bool,
    pub color_frame: bool,
    pub user_bits: UserBits,
    pub bgf0: bool,
    pub bgf1: bool,
    pub bgf2: bool,
    pub polarity_bit: bool,
}

impl LtcFrame {
    /// Construct a standard LTC frame from a `Timecode`, `FrameRate`, and `UserBits`.
    pub fn new(tc: Timecode, rate: FrameRate, user_bits: UserBits) -> Result<Self> {
        tc.validate(rate)?;
        Ok(Self {
            tc,
            drop_frame: rate.is_drop_frame(),
            color_frame: false,
            user_bits,
            bgf0: false,
            bgf1: false,
            bgf2: false,
            polarity_bit: false,
        })
    }

    /// Pack into an 80-bit SMPTE 12M-1 buffer (`[u8; 10]`, bit `i` at `(buf[i/8] >> (i%8)) & 1`).
    ///
    /// Automatically sets the biphase-mark polarity correction bit (bit 27 for 24/23.976/29.97/30 fps,
    /// bit 59 for 25 fps) so the total number of `0` bits across all 80 bits is even.
    pub fn encode_bits(&self, rate: FrameRate) -> Result<[u8; 10]> {
        self.tc.validate(rate)?;
        let mut bits = [0u8; 10];
        let bg = self.user_bits.nibbles();

        // Bits 0..=3: frame units; 4..=7: BG1; 8..=9: frame tens; 10: DF; 11: CF; 12..=15: BG2
        write_nibble(&mut bits, 0, self.tc.frames % 10, 4);
        write_nibble(&mut bits, 4, bg[0], 4);
        write_nibble(&mut bits, 8, self.tc.frames / 10, 2);
        set_bit(&mut bits, 10, self.drop_frame || rate.is_drop_frame());
        set_bit(&mut bits, 11, self.color_frame);
        write_nibble(&mut bits, 12, bg[1], 4);

        // Bits 16..=19: seconds units; 20..=23: BG3; 24..=26: seconds tens; 27: pol/bgf0; 28..=31: BG4
        write_nibble(&mut bits, 16, self.tc.seconds % 10, 4);
        write_nibble(&mut bits, 20, bg[2], 4);
        write_nibble(&mut bits, 24, self.tc.seconds / 10, 3);
        write_nibble(&mut bits, 28, bg[3], 4);

        // Bits 32..=35: minutes units; 36..=39: BG5; 40..=42: minutes tens; 43: bgf0/bgf2; 44..=47: BG6
        write_nibble(&mut bits, 32, self.tc.minutes % 10, 4);
        write_nibble(&mut bits, 36, bg[4], 4);
        write_nibble(&mut bits, 40, self.tc.minutes / 10, 3);
        write_nibble(&mut bits, 44, bg[5], 4);

        // Bits 48..=51: hours units; 52..=55: BG7; 56..=57: hours tens; 58: bgf1; 59: bgf2/pol; 60..=63: BG8
        write_nibble(&mut bits, 48, self.tc.hours % 10, 4);
        write_nibble(&mut bits, 52, bg[6], 4);
        write_nibble(&mut bits, 56, self.tc.hours / 10, 2);
        set_bit(&mut bits, 58, self.bgf1);
        write_nibble(&mut bits, 60, bg[7], 4);

        // Rate-specific flag placement (SMPTE 12M-1 Table 6)
        let pol_bit_pos = if rate == FrameRate::Fps25 {
            set_bit(&mut bits, 27, self.bgf0);
            set_bit(&mut bits, 43, self.bgf2);
            59
        } else {
            set_bit(&mut bits, 43, self.bgf0);
            set_bit(&mut bits, 59, self.bgf2);
            27
        };

        // Bits 64..=79: sync word 0x3FFD (bit 64 = MSB bit 15, bit 79 = LSB bit 0)
        for i in 0..16 {
            let sync_bit = ((LTC_SYNC_WORD >> (15 - i)) & 1) != 0;
            set_bit(&mut bits, 64 + i, sync_bit);
        }

        // Biphase-mark polarity correction: keep total number of 1s (and thus 0s) even across 80 bits.
        let ones: u32 = bits.iter().map(|b| b.count_ones()).sum();
        if !ones.is_multiple_of(2) {
            set_bit(&mut bits, pol_bit_pos, true);
        }

        Ok(bits)
    }

    /// Unpack an 80-bit SMPTE 12M-1 buffer and validate sync word + BCD ranges.
    pub fn decode_bits(bits: &[u8; 10], expected_rate: Option<FrameRate>) -> Result<Self> {
        let mut sync: u16 = 0;
        for i in 0..16 {
            sync = (sync << 1) | u16::from(get_bit(bits, 64 + i));
        }
        if sync != LTC_SYNC_WORD {
            return Err(TimecodeError::InvalidLtcFrame("sync word mismatch"));
        }

        let frame_units = read_nibble(bits, 0, 4);
        let frame_tens = read_nibble(bits, 8, 2);
        let sec_units = read_nibble(bits, 16, 4);
        let sec_tens = read_nibble(bits, 24, 3);
        let min_units = read_nibble(bits, 32, 4);
        let min_tens = read_nibble(bits, 40, 3);
        let hour_units = read_nibble(bits, 48, 4);
        let hour_tens = read_nibble(bits, 56, 2);

        if frame_units > 9 || sec_units > 9 || min_units > 9 || hour_units > 9 {
            return Err(TimecodeError::InvalidLtcFrame(
                "invalid BCD units digit (>9)",
            ));
        }
        if frame_tens > 2 || sec_tens > 5 || min_tens > 5 || hour_tens > 2 {
            return Err(TimecodeError::InvalidLtcFrame("invalid BCD tens digit"));
        }

        let frames = frame_tens * 10 + frame_units;
        let seconds = sec_tens * 10 + sec_units;
        let minutes = min_tens * 10 + min_units;
        let hours = hour_tens * 10 + hour_units;

        if hours >= 24 || minutes >= 60 || seconds >= 60 || frames >= 30 {
            return Err(TimecodeError::InvalidLtcFrame(
                "timecode field out of range",
            ));
        }

        let drop_frame = get_bit(bits, 10) != 0;
        let color_frame = get_bit(bits, 11) != 0;
        let tc = Timecode::new(hours, minutes, seconds, frames);

        if let Some(rate) = expected_rate {
            if rate.is_drop_frame() == drop_frame {
                tc.validate(rate)?;
            } else if drop_frame {
                tc.validate(FrameRate::Fps29_97Df)?;
            }
        } else if drop_frame {
            tc.validate(FrameRate::Fps29_97Df)?;
        }

        let bg = [
            read_nibble(bits, 4, 4),
            read_nibble(bits, 12, 4),
            read_nibble(bits, 20, 4),
            read_nibble(bits, 28, 4),
            read_nibble(bits, 36, 4),
            read_nibble(bits, 44, 4),
            read_nibble(bits, 52, 4),
            read_nibble(bits, 60, 4),
        ];

        let is_25 = expected_rate == Some(FrameRate::Fps25);
        let (bgf0, bgf2, polarity_bit) = if is_25 {
            (
                get_bit(bits, 27) != 0,
                get_bit(bits, 43) != 0,
                get_bit(bits, 59) != 0,
            )
        } else {
            (
                get_bit(bits, 43) != 0,
                get_bit(bits, 59) != 0,
                get_bit(bits, 27) != 0,
            )
        };

        Ok(Self {
            tc,
            drop_frame,
            color_frame,
            user_bits: UserBits::from_nibbles(bg),
            bgf0,
            bgf1: get_bit(bits, 58) != 0,
            bgf2,
            polarity_bit,
        })
    }
}

/// Read a single bit (`0` or `1`) at index `0..80` from the 10-byte LTC frame.
#[inline]
pub fn get_bit(bits: &[u8; 10], idx: usize) -> u8 {
    (bits[idx / 8] >> (idx % 8)) & 1
}

/// Set a single bit at index `0..80` in the 10-byte LTC frame.
#[inline]
fn set_bit(bits: &mut [u8; 10], idx: usize, val: bool) {
    if val {
        bits[idx / 8] |= 1 << (idx % 8);
    } else {
        bits[idx / 8] &= !(1 << (idx % 8));
    }
}

#[inline]
fn write_nibble(bits: &mut [u8; 10], start: usize, value: u8, width: usize) {
    for i in 0..width {
        set_bit(bits, start + i, ((value >> i) & 1) != 0);
    }
}

#[inline]
fn read_nibble(bits: &[u8; 10], start: usize, width: usize) -> u8 {
    let mut val = 0u8;
    for i in 0..width {
        val |= get_bit(bits, start + i) << i;
    }
    val
}

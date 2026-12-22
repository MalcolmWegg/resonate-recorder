//! SMPTE 12M 32-bit User Bits (8 binary groups of 4 bits each) & shoot-date BCD encoding.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};

/// 32-bit SMPTE 12M User Bits (8 binary groups of 4 bits each, stored as 4 bytes).
///
/// Bytes are in reading order: the first digit shown is binary group 8 and the last is
/// group 1, which is how slates, cameras and libltc display them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct UserBits(pub [u8; 4]);

impl UserBits {
    /// All-zero user bits (`00 00 00 00`).
    pub const ZERO: Self = Self([0, 0, 0, 0]);

    /// Construct from 4 raw bytes (each byte carries 2 hex/BCD nibbles).
    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self(bytes)
    }

    /// Construct from 8 SMPTE 12M 4-bit binary groups `[BG1..BG8]`.
    pub const fn from_nibbles(bg: [u8; 8]) -> Self {
        Self([
            ((bg[7] & 0x0F) << 4) | (bg[6] & 0x0F),
            ((bg[5] & 0x0F) << 4) | (bg[4] & 0x0F),
            ((bg[3] & 0x0F) << 4) | (bg[2] & 0x0F),
            ((bg[1] & 0x0F) << 4) | (bg[0] & 0x0F),
        ])
    }

    /// Return the 8 4-bit binary groups `[BG1..BG8]`.
    pub const fn nibbles(self) -> [u8; 8] {
        [
            self.0[3] & 0x0F,
            (self.0[3] >> 4) & 0x0F,
            self.0[2] & 0x0F,
            (self.0[2] >> 4) & 0x0F,
            self.0[1] & 0x0F,
            (self.0[1] >> 4) & 0x0F,
            self.0[0] & 0x0F,
            (self.0[0] >> 4) & 0x0F,
        ]
    }

    /// Parse 8 hex digits as displayed (`"12222600"`; spaces allowed).
    pub fn parse_hex(s: &str) -> Option<Self> {
        let mut out = [0u8; 4];
        let mut n = 0;
        for c in s.chars().filter(|c| !c.is_whitespace()) {
            let d = c.to_digit(16)? as u8;
            let slot = out.get_mut(n / 2)?;
            *slot = (*slot << 4) | d;
            n += 1;
        }
        (n == 8).then_some(Self(out))
    }

    /// Encode a shoot date (`MMDDYY00` BCD) per `docs/DECISIONS_Q1_Q30.md` Q6.
    pub fn from_shoot_date(month: u8, day: u8, year_2digit: u8) -> Result<Self> {
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || year_2digit > 99 {
            return Err(TimecodeError::InvalidUserBits(
                "shoot date must have month 1..=12, day 1..=31, year 0..=99",
            ));
        }
        let bcd = |v: u8| ((v / 10) << 4) | (v % 10);
        Ok(Self([bcd(month), bcd(day), bcd(year_2digit), 0x00]))
    }

    /// Format as spaced uppercase hex matching iXML default (`"12 13 26 00"`).
    pub fn to_spaced_hex(self) -> String {
        format!(
            "{:02X} {:02X} {:02X} {:02X}",
            self.0[0], self.0[1], self.0[2], self.0[3]
        )
    }

    /// Format as compact 8-character uppercase hex (`"12132600"`).
    pub fn to_compact_hex(self) -> String {
        format!(
            "{:02X}{:02X}{:02X}{:02X}",
            self.0[0], self.0[1], self.0[2], self.0[3]
        )
    }
}

impl fmt::Display for UserBits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:02X} {:02X} {:02X} {:02X}",
            self.0[0], self.0[1], self.0[2], self.0[3]
        )
    }
}

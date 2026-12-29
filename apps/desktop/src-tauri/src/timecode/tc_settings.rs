//! Timecode mode and user-bits settings, kept in `desktop-settings.json` across restarts.

use rr_timecode::UserBits;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TcMode {
    /// Follow incoming LTC; keep counting from the last good frame if it drops.
    #[default]
    FollowLtc,
    /// Take LTC once, then free-run and ignore the input.
    JamOnce,
    TimeOfDay,
    /// Free-run from a TC the operator typed.
    FreeRun,
    /// TC only advances while recording.
    RecRun,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UbitsSource {
    /// Copy from LTC when it carries any, otherwise the shoot date (Q6).
    #[default]
    Auto,
    Date,
    Roll,
    Custom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UbitsDateFormat {
    #[default]
    Mmddyy,
    Ddmmyy,
    Yymmdd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UbitsConfig {
    pub source: UbitsSource,
    pub date_format: UbitsDateFormat,
    /// Last two digits after the date (unit or cart number).
    pub date_suffix: String,
    /// Eight hex digits.
    pub custom: String,
}

impl Default for UbitsConfig {
    fn default() -> Self {
        Self {
            source: UbitsSource::default(),
            date_format: UbitsDateFormat::default(),
            date_suffix: "00".into(),
            custom: "00000000".into(),
        }
    }
}

/// The running clock as last written to disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTc {
    /// Real time since TC 00:00:00:00, in microseconds.
    pub tc_us: u64,
    /// Wall clock when it was saved, in microseconds since 1970.
    pub unix_us: u64,
    pub fps: String,
    pub from_ltc: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TcSettings {
    pub mode: TcMode,
    pub ubits: UbitsConfig,
    /// AUTO-ROLL is switched on.
    pub auto_roll: bool,
    pub saved: Option<SavedTc>,
}

impl UbitsConfig {
    /// Reject anything that is not hex of the right length, and normalise to uppercase.
    pub fn validated(mut self) -> Result<Self, String> {
        self.custom = clean_hex(&self.custom, 8)
            .ok_or("Custom user bits need exactly 8 digits (0-9, A-F)")?;
        self.date_suffix = clean_hex(&self.date_suffix, 2)
            .ok_or("The two digits after the date must be 0-9 or A-F")?;
        Ok(self)
    }

    /// Work out the user bits to stamp. `date` is `YYYY-MM-DD`.
    pub fn resolve(&self, ltc: Option<UserBits>, roll: &str, date: &str) -> UserBits {
        let hex = match self.source {
            UbitsSource::Auto => match ltc {
                Some(b) => return b,
                None => self.date_digits(date),
            },
            UbitsSource::Date => self.date_digits(date),
            UbitsSource::Roll => {
                let digits: Vec<char> = roll.chars().filter(char::is_ascii_digit).collect();
                let tail: String = digits[digits.len().saturating_sub(8)..].iter().collect();
                format!("{tail:0>8}")
            }
            UbitsSource::Custom => self.custom.clone(),
        };
        UserBits::parse_hex(&hex).unwrap_or(UserBits::ZERO)
    }

    fn date_digits(&self, date: &str) -> String {
        let (Some(yy), Some(mm), Some(dd)) = (date.get(2..4), date.get(5..7), date.get(8..10))
        else {
            return String::new();
        };
        let s = &self.date_suffix;
        match self.date_format {
            UbitsDateFormat::Mmddyy => format!("{mm}{dd}{yy}{s}"),
            UbitsDateFormat::Ddmmyy => format!("{dd}{mm}{yy}{s}"),
            UbitsDateFormat::Yymmdd => format!("{yy}{mm}{dd}{s}"),
        }
    }
}

fn clean_hex(s: &str, len: usize) -> Option<String> {
    let v: String = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    (v.len() == len && v.chars().all(|c| c.is_ascii_hexdigit())).then_some(v)
}

/// The running clock in the settings file.
#[derive(Default)]
pub(crate) struct TcSaved {
    /// Off in tests.
    pub on: bool,
    /// When it was saved, and what it ran on then (`TcEngine::source`).
    pub at: Option<(std::time::Instant, Option<bool>)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(source: UbitsSource) -> UbitsConfig {
        UbitsConfig {
            source,
            ..UbitsConfig::default()
        }
    }

    #[test]
    fn resolves_every_source() {
        let d = "2026-12-22";
        let ltc = UserBits::parse_hex("AB12CD34");
        assert_eq!(
            cfg(UbitsSource::Auto)
                .resolve(None, "S001", d)
                .to_compact_hex(),
            "12222600"
        );
        assert_eq!(
            cfg(UbitsSource::Auto)
                .resolve(ltc, "S001", d)
                .to_compact_hex(),
            "AB12CD34"
        );
        assert_eq!(
            cfg(UbitsSource::Date)
                .resolve(ltc, "S001", d)
                .to_compact_hex(),
            "12222600"
        );
        assert_eq!(
            cfg(UbitsSource::Roll)
                .resolve(ltc, "S001", d)
                .to_compact_hex(),
            "00000001"
        );
        assert_eq!(
            cfg(UbitsSource::Roll)
                .resolve(None, "é A123456789", d)
                .to_compact_hex(),
            "23456789"
        );
        let mut c = cfg(UbitsSource::Date);
        c.date_suffix = "07".into();
        c.date_format = UbitsDateFormat::Ddmmyy;
        assert_eq!(
            c.resolve(None, "", "2026-03-09").to_compact_hex(),
            "09032607"
        );
        c.date_format = UbitsDateFormat::Yymmdd;
        assert_eq!(
            c.resolve(None, "", "2026-03-09").to_compact_hex(),
            "26030907"
        );
    }

    #[test]
    fn validation_normalises_and_rejects() {
        let mut c = cfg(UbitsSource::Custom);
        c.custom = "de ad be ef".into();
        let ok = c.clone().validated().expect("valid");
        assert_eq!(ok.resolve(None, "", "").to_spaced_hex(), "DE AD BE EF");
        c.custom = "XYZ".into();
        assert!(c.validated().is_err());
    }
}

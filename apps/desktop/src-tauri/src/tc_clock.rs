//! Real timecode for the desktop cart: live LTC (sample-accurate, extrapolated from the last
//! decoded frame) with a Time-of-Day fallback from the system clock in local time. All
//! TC <-> sample conversion goes through `rr-timecode` (exact 23.976 / 29.97 DF math).

use rr_timecode::{FrameRate, Timecode, TodClock, TodConfig};

use crate::live_dsp_bridge::LtcAnchor;

pub const SECS_PER_DAY: u64 = 86_400;

/// Parse the UI frame-rate label (`"23.976"`, `"24"`, `"25"`, `"29.97 DF"`, `"29.97 NDF"`, `"30"`).
pub fn parse_frame_rate(fps: &str) -> FrameRate {
    FrameRate::parse(
        fps,
        fps.to_ascii_uppercase().contains("DF") && !fps.to_ascii_uppercase().contains("NDF"),
    )
    .unwrap_or(FrameRate::Fps23_976)
}

/// Take length as `HH:MM:SS`.
pub fn format_duration_hms(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// End timecode of a take: `tc_start` plus `duration_frames` samples (wraps at midnight).
/// Returns `tc_start` unchanged if it cannot be parsed.
pub fn tc_end_str(tc_start: &str, fps: &str, sample_rate: u32, duration_frames: u64) -> String {
    match tc_str_to_samples(tc_start, fps, sample_rate) {
        Ok(start) => samples_to_tc_str(
            start.saturating_add(duration_frames),
            parse_frame_rate(fps),
            sample_rate,
        ),
        Err(_) => tc_start.to_owned(),
    }
}

/// True if `fps` is one of the supported labels.
pub fn is_valid_fps_label(fps: &str) -> bool {
    matches!(
        fps.trim(),
        "23.976" | "24" | "25" | "29.97 DF" | "29.97 NDF" | "30"
    )
}

fn day_samples(sample_rate: u32) -> u64 {
    SECS_PER_DAY * u64::from(sample_rate)
}

/// `HH:MM:SS:FF` -> BEXT samples since midnight (exact, frame-accurate, NTSC/DF aware).
pub fn tc_str_to_samples(tc: &str, fps: &str, sample_rate: u32) -> Result<u64, String> {
    let rate = parse_frame_rate(fps);
    let parsed = Timecode::parse(tc, rate).map_err(|e| format!("Invalid timecode '{tc}': {e}"))?;
    parsed
        .to_time_reference(rate, sample_rate)
        .map_err(|e| format!("Timecode conversion failed for '{tc}': {e}"))
}

/// BEXT samples since midnight -> `HH:MM:SS:FF` (or `;FF` for drop-frame).
pub fn samples_to_tc_str(samples: u64, rate: FrameRate, sample_rate: u32) -> String {
    let wrapped = samples % day_samples(sample_rate.max(1));
    Timecode::from_time_reference(wrapped, rate, sample_rate)
        .map(|tc| tc.format(rate))
        .unwrap_or_else(|_| "00:00:00:00".into())
}

/// Samples-since-midnight at absolute capture frame `abs_frame`, extrapolated from an LTC anchor.
pub fn ltc_time_reference_at(anchor: &LtcAnchor, abs_frame: u64, sample_rate: u32) -> Option<u64> {
    let base = anchor.tc.to_time_reference(anchor.rate, sample_rate).ok()?;
    let day = day_samples(sample_rate.max(1)) as i128;
    let delta = abs_frame as i128 - anchor.abs_frame as i128;
    Some(((base as i128 + delta).rem_euclid(day)) as u64)
}

/// Local UTC offset in seconds (0 if the OS refuses to report it).
pub fn local_utc_offset_secs() -> i64 {
    time::UtcOffset::current_local_offset()
        .map(|o| i64::from(o.whole_seconds()))
        .unwrap_or(0)
}

/// Local `(YYYY-MM-DD, HH:MM:SS)` for BEXT OriginationDate/Time.
pub fn local_date_time_strings(utc_offset_secs: i64) -> (String, String) {
    let now = time::OffsetDateTime::now_utc();
    let local = time::UtcOffset::from_whole_seconds(utc_offset_secs as i32)
        .map(|o| now.to_offset(o))
        .unwrap_or(now);
    (
        format!(
            "{:04}-{:02}-{:02}",
            local.year(),
            u8::from(local.month()),
            local.day()
        ),
        format!(
            "{:02}:{:02}:{:02}",
            local.hour(),
            local.minute(),
            local.second()
        ),
    )
}

/// What the cart currently displays as timecode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcReading {
    pub timecode: String,
    pub source: String,
    pub locked: bool,
}

/// Time-of-Day clock in local time, used whenever LTC is absent.
pub struct TimecodeClock {
    tod: TodClock,
    utc_offset_secs: i64,
}

impl Default for TimecodeClock {
    fn default() -> Self {
        Self::new(local_utc_offset_secs())
    }
}

impl TimecodeClock {
    pub fn new(utc_offset_secs: i64) -> Self {
        Self {
            tod: TodClock::new(TodConfig {
                utc_offset_secs,
                ..TodConfig::default()
            }),
            utc_offset_secs,
        }
    }

    pub fn utc_offset_secs(&self) -> i64 {
        self.utc_offset_secs
    }

    /// Local wall-clock seconds since midnight.
    pub fn local_secs_since_midnight(&mut self) -> f64 {
        let unix = self.tod.now_unix_secs();
        (unix + self.utc_offset_secs as f64).rem_euclid(SECS_PER_DAY as f64)
    }

    /// Time-of-Day samples since local midnight.
    pub fn tod_samples_since_midnight(&mut self, sample_rate: u32) -> u64 {
        (self.local_secs_since_midnight() * f64::from(sample_rate)).floor() as u64
    }

    /// Current display reading: LTC (extrapolated to `now_abs_frame`) if locked, else ToD.
    pub fn reading(
        &mut self,
        rate: FrameRate,
        sample_rate: u32,
        ltc: Option<(&LtcAnchor, u64, Option<usize>)>,
    ) -> TcReading {
        if let Some((anchor, now_abs, ch)) = ltc {
            if let Some(tr) = ltc_time_reference_at(anchor, now_abs, sample_rate) {
                return TcReading {
                    timecode: samples_to_tc_str(tr, rate, sample_rate),
                    source: match ch {
                        Some(c) => format!("LTC IN {}", c + 1),
                        None => "LTC".into(),
                    },
                    locked: true,
                };
            }
        }
        let tr = self.tod_samples_since_midnight(sample_rate);
        TcReading {
            timecode: samples_to_tc_str(tr, rate, sample_rate),
            source: "TOD (system clock)".into(),
            locked: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_and_drop_frame_time_reference_math_is_exact() {
        // 23.976: 01:00:00:00 = 86,400 frames * 1001/24000 s = 3603.6 s
        assert_eq!(
            tc_str_to_samples("01:00:00:00", "23.976", 48_000),
            Ok(3_603_600 * 48)
        );
        // Frames are honoured (old code dropped them): 00:00:01:12 @ 24 = 1.5 s
        assert_eq!(tc_str_to_samples("00:00:01:12", "24", 48_000), Ok(72_000));
        // 29.97 DF: 01:00:00;00 is 107,892 frames = 3599.9964 s ~ real hour
        let df = tc_str_to_samples("01:00:00;00", "29.97 DF", 48_000).expect("df");
        let (n, d) = (107_892u64 * 1001 * 48_000, 30_000u64);
        assert_eq!(df, (n + d / 2) / d);
        // Round trip
        let rate = parse_frame_rate("29.97 DF");
        assert_eq!(samples_to_tc_str(df, rate, 48_000), "01:00:00;00");
    }

    #[test]
    fn parses_ui_labels() {
        assert_eq!(parse_frame_rate("29.97 DF"), FrameRate::Fps29_97Df);
        assert_eq!(parse_frame_rate("29.97 NDF"), FrameRate::Fps29_97Ndf);
        assert_eq!(parse_frame_rate("25"), FrameRate::Fps25);
        assert_eq!(parse_frame_rate("garbage"), FrameRate::Fps23_976);
        assert!(is_valid_fps_label("30"));
        assert!(!is_valid_fps_label("31"));
    }

    #[test]
    fn ltc_extrapolates_from_anchor_and_wraps_midnight() {
        let anchor = LtcAnchor {
            tc: Timecode::new(23, 59, 59, 23),
            rate: FrameRate::Fps24,
            abs_frame: 10_000,
        };
        let at_anchor = ltc_time_reference_at(&anchor, 10_000, 48_000).expect("tr");
        assert_eq!(
            samples_to_tc_str(at_anchor, FrameRate::Fps24, 48_000),
            "23:59:59:23"
        );
        let later = ltc_time_reference_at(&anchor, 10_000 + 2_000, 48_000).expect("tr");
        assert_eq!(
            samples_to_tc_str(later, FrameRate::Fps24, 48_000),
            "00:00:00:00"
        );
        let earlier = ltc_time_reference_at(&anchor, 0, 48_000).expect("tr");
        assert!(earlier < at_anchor);
    }

    #[test]
    fn tod_reading_is_unlocked_and_well_formed() {
        let mut clk = TimecodeClock::new(0);
        let r = clk.reading(FrameRate::Fps25, 48_000, None);
        assert!(!r.locked);
        assert_eq!(r.timecode.len(), 11);
        assert!(r.source.starts_with("TOD"));
    }
}

//! Real timecode for the desktop cart: live LTC (sample-accurate, extrapolated from the last
//! decoded frame) with a Time-of-Day fallback from the system clock in local time. All
//! TC <-> sample conversion goes through `rr-timecode` (exact 23.976 / 29.97 DF math).

use std::sync::atomic::{AtomicI64, Ordering};

use rr_timecode::{FrameRate, Timecode, TodClock, TodConfig};

use crate::audio::live_dsp_bridge::LtcAnchor;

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

/// Samples in one 24-hour *timecode* day. At 23.976 and 29.97 NDF that is 86.4 s longer than
/// a real day, so wrapping at 86,400 s would roll the display over before 23:59:59.
pub fn tc_day_samples(rate: FrameRate, sample_rate: u32) -> u64 {
    let sr = sample_rate.max(1);
    rate.samples_for_frame_count(rate.frames_per_day(), sr)
        .unwrap_or(SECS_PER_DAY * u64::from(sr))
        .max(1)
}

/// `HH:MM:SS:FF` -> BEXT samples since midnight (exact, frame-accurate, NTSC/DF aware).
pub fn tc_str_to_samples(tc: &str, fps: &str, sample_rate: u32) -> Result<u64, String> {
    let rate = parse_frame_rate(fps);
    let parsed = Timecode::parse(tc, rate).map_err(|e| format!("Invalid timecode '{tc}': {e}"))?;
    parsed
        .to_time_reference(rate, sample_rate)
        .map_err(|e| format!("Timecode conversion failed for '{tc}': {e}"))
}

/// BEXT samples since midnight -> the frame running at that sample, as the display shows it:
/// `HH:MM:SS:FF` (or `;FF` for drop-frame).
pub fn samples_to_tc_str(samples: u64, rate: FrameRate, sample_rate: u32) -> String {
    let spf = rate.samples_per_frame_f64(sample_rate).unwrap_or(1.0);
    // Frame starts are rounded to samples, and sums of them can be a sample early.
    let at = (samples % tc_day_samples(rate, sample_rate)) as f64 + 1.51;
    Timecode::from_frame_count((at / spf) as u64, rate).format(rate)
}

/// Samples-since-midnight at absolute capture frame `abs_frame`, extrapolated from an LTC anchor.
pub fn ltc_time_reference_at(anchor: &LtcAnchor, abs_frame: u64, sample_rate: u32) -> Option<u64> {
    let base = anchor.tc.to_time_reference(anchor.rate, sample_rate).ok()?;
    let day = i128::from(tc_day_samples(anchor.rate, sample_rate));
    let delta = abs_frame as i128 - anchor.abs_frame as i128;
    Some(((base as i128 + delta).rem_euclid(day)) as u64)
}

/// Local UTC offset in seconds. macOS and Linux only tell while the app has a single thread,
/// so the last answer counts until there is a new one (0 before the first).
pub fn local_utc_offset_secs() -> i64 {
    static LAST: AtomicI64 = AtomicI64::new(0);
    if let Ok(o) = time::UtcOffset::current_local_offset() {
        LAST.store(i64::from(o.whole_seconds()), Ordering::Relaxed);
    }
    LAST.load(Ordering::Relaxed)
}

/// Local `(YYYY-MM-DD, HH:MM:SS)` for BEXT OriginationDate/Time.
pub fn local_date_time_strings(utc_offset_secs: i64) -> (String, String) {
    date_time_strings_at(time::OffsetDateTime::now_utc(), utc_offset_secs)
}

/// The same for another moment.
pub fn date_time_strings_at(now: time::OffsetDateTime, utc_offset_secs: i64) -> (String, String) {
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

    /// Take the computer clock and time zone as they are now. Without this a correction made
    /// while the app is open is only followed at 500 ppm, which takes hours.
    pub fn resync(&mut self) {
        *self = Self::new(local_utc_offset_secs());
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
    pub fn tod_samples_since_midnight(&mut self, sample_rate: u32) -> f64 {
        self.local_secs_since_midnight() * f64::from(sample_rate)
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
            user_bits: rr_timecode::UserBits::ZERO,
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
    fn last_minutes_before_midnight_do_not_wrap_early() {
        for fps in ["23.976", "24", "25", "29.97 DF", "29.97 NDF", "30"] {
            let rate = parse_frame_rate(fps);
            let sep = if rate.is_drop_frame() { ';' } else { ':' };
            for sr in [44_100, 48_000, 96_000] {
                let tc = format!("23:59:59{sep}20");
                let tr = tc_str_to_samples(&tc, fps, sr).expect("parse");
                assert_eq!(samples_to_tc_str(tr, rate, sr), tc, "{fps} @ {sr}");
                let next = tr + tc_str_to_samples(&format!("00:00:01{sep}00"), fps, sr).expect("s");
                assert_eq!(
                    samples_to_tc_str(next, rate, sr),
                    format!("00:00:00{sep}20")
                );
            }
        }
    }

    #[test]
    fn a_take_is_listed_with_the_frame_that_was_running() {
        let rate = FrameRate::Fps25;
        let start = tc_str_to_samples("10:00:00:05", "25", 48_000).expect("tr");
        for into_frame in [0, 900, 1_000, 1_900] {
            let tc = samples_to_tc_str(start + into_frame, rate, 48_000);
            assert_eq!(tc, "10:00:00:05", "{into_frame} samples into the frame");
        }
        assert_eq!(
            samples_to_tc_str(start + 1_920, rate, 48_000),
            "10:00:00:06"
        );
    }

    #[test]
    fn a_corrected_computer_clock_counts_when_asked() {
        let mut clk = TimecodeClock::default();
        let now = |c: &mut TimecodeClock| c.tod.now_unix_secs();
        let right = now(&mut clk);
        // The computer was 40 s slow when the app started and has been set right since.
        clk.tod = TodClock::from_epoch_secs(right - 40.0, TodConfig::default());
        assert!((now(&mut clk) - right + 40.0).abs() < 1.0);
        clk.resync();
        assert!((now(&mut clk) - right).abs() < 1.0);
    }

    #[test]
    fn tod_is_within_a_real_day() {
        let mut clk = TimecodeClock::new(0);
        assert!((0.0..86_400.0 * 48_000.0).contains(&clk.tod_samples_since_midnight(48_000)));
    }
}

//! Time-of-Day (ToD) monotonic free-run clock with smooth drift compensation
//! and mid-take LTC loss seamless free-run fallback (`DECISIONS_Q1_Q30.md` Q6–Q7).

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
use crate::types::{Timecode, TimecodeFrame, TimecodeSource, UserBits};

/// Default interval between wall-clock drift measurements (`docs/TIMECODE_AND_ROLL.md` §2.2).
pub const DEFAULT_SYNC_INTERVAL_SECS: f64 = 10.0;
/// First-order low-pass filter time constant in seconds (§2.2).
pub const DEFAULT_LPF_TAU_SECS: f64 = 60.0;
/// Maximum gradual clock-rate slew correction in parts per million (±500 ppm, §2.2).
pub const MAX_CORRECTION_PPM: f64 = 500.0;

/// Configuration for [`TodClock`] drift compensation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TodConfig {
    /// Seconds between wall-clock comparisons (default `10.0`).
    pub sync_interval_secs: f64,
    /// Low-pass filter time constant in seconds (default `60.0`).
    pub lpf_tau_secs: f64,
    /// Maximum rate correction in ppm (default `500.0`).
    pub max_correction_ppm: f64,
    /// Optional local timezone offset from UTC in seconds (e.g., `-18000` for EST).
    pub utc_offset_secs: i64,
}

impl Default for TodConfig {
    fn default() -> Self {
        Self {
            sync_interval_secs: DEFAULT_SYNC_INTERVAL_SECS,
            lpf_tau_secs: DEFAULT_LPF_TAU_SECS,
            max_correction_ppm: MAX_CORRECTION_PPM,
            utc_offset_secs: 0,
        }
    }
}

/// Monotonic Time-of-Day free-run clock with smooth ±500 ppm NTP-slew tracking.
///
/// Supports deterministic time injection via [`Self::from_epoch_secs`] and
/// [`Self::sample_at`] so unit tests can simulate hours of drift without sleeping.
#[derive(Debug, Clone)]
pub struct TodClock {
    config: TodConfig,
    /// Current compensated virtual wall-clock timestamp in Unix seconds.
    virtual_unix_secs: f64,
    /// Monotonic time of last advancement (seconds since clock origin).
    last_mono_secs: f64,
    /// Monotonic time of last wall-clock drift comparison.
    last_sync_mono_secs: f64,
    /// Low-pass filtered wall-clock offset error in seconds.
    filtered_offset_secs: f64,
    /// Current rate correction in ppm (clamped to `±max_correction_ppm`).
    rate_correction_ppm: f64,
    /// Optional real OS monotonic origin (used by [`Self::now_unix_secs`]).
    origin_instant: Instant,
}

impl TodClock {
    /// Create a ToD clock anchored to the system RTC (`SystemTime::now()`).
    pub fn new(config: TodConfig) -> Self {
        let now_unix = system_time_unix_secs();
        Self::from_epoch_secs(now_unix, config)
    }

    /// Create a deterministic ToD clock anchored at `initial_unix_secs` (monotonic `t = 0`).
    pub fn from_epoch_secs(initial_unix_secs: f64, config: TodConfig) -> Self {
        Self {
            config,
            virtual_unix_secs: initial_unix_secs,
            last_mono_secs: 0.0,
            last_sync_mono_secs: 0.0,
            filtered_offset_secs: 0.0,
            rate_correction_ppm: 0.0,
            origin_instant: Instant::now(),
        }
    }

    /// Current applied drift compensation rate in parts per million (`±500 ppm`).
    pub const fn rate_correction_ppm(&self) -> f64 {
        self.rate_correction_ppm
    }

    /// Current low-pass filtered offset between virtual clock and wall clock (seconds).
    pub const fn filtered_offset_secs(&self) -> f64 {
        self.filtered_offset_secs
    }

    /// Advance the clock using the real OS monotonic & system clocks and return Unix seconds.
    pub fn now_unix_secs(&mut self) -> f64 {
        let mono_secs = self.origin_instant.elapsed().as_secs_f64();
        let wall_secs = system_time_unix_secs();
        self.sample_at(mono_secs, wall_secs)
    }

    /// Deterministic clock step at monotonic elapsed `mono_secs` and wall-clock `wall_unix_secs`.
    ///
    /// Guarantees strictly monotonic output (never steps backwards even if wall clock jumps).
    pub fn sample_at(&mut self, mono_secs: f64, wall_unix_secs: f64) -> f64 {
        let dt = (mono_secs - self.last_mono_secs).max(0.0);
        let rate_mult = 1.0 + (self.rate_correction_ppm * 1e-6);
        let advanced = self.virtual_unix_secs + dt * rate_mult;
        // Strict monotonicity floor.
        if advanced > self.virtual_unix_secs {
            self.virtual_unix_secs = advanced;
        }
        self.last_mono_secs = mono_secs.max(self.last_mono_secs);

        let since_sync = self.last_mono_secs - self.last_sync_mono_secs;
        if since_sync >= self.config.sync_interval_secs {
            let error = wall_unix_secs - self.virtual_unix_secs;
            let tau = self.config.lpf_tau_secs.max(1.0);
            let alpha = since_sync / (tau + since_sync);
            self.filtered_offset_secs += alpha * (error - self.filtered_offset_secs);

            // Convert filtered offset into a gentle slew rate over `tau` seconds, clamped to ±max ppm.
            let desired_ppm = (self.filtered_offset_secs / tau) * 1e6;
            let limit = self.config.max_correction_ppm.abs();
            self.rate_correction_ppm = desired_ppm.clamp(-limit, limit);
            self.last_sync_mono_secs = self.last_mono_secs;
        }

        self.virtual_unix_secs
    }

    /// Convert a Unix timestamp (seconds) into a [`Timecode`] for `rate` + configured UTC offset.
    pub fn unix_secs_to_timecode(&self, unix_secs: f64, rate: FrameRate) -> Timecode {
        let local_secs = unix_secs + self.config.utc_offset_secs as f64;
        let secs_in_day = local_secs.rem_euclid(86_400.0);
        let (fps_num, fps_den) = rate.rational_fps();
        let exact_fps = fps_num as f64 / fps_den as f64;
        let frame_count = (secs_in_day * exact_fps).floor() as u64;
        Timecode::from_frame_count(frame_count, rate)
    }

    /// Derive shoot-date `MMDDYY00` user bits from a Unix timestamp (UTC + configured offset).
    pub fn unix_secs_to_shoot_date_ubits(&self, unix_secs: f64) -> UserBits {
        let local_secs = (unix_secs.floor() as i64).saturating_add(self.config.utc_offset_secs);
        let days = local_secs.div_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let yy = (year.rem_euclid(100)) as u8;
        UserBits::from_shoot_date(month, day, yy).unwrap_or(UserBits::ZERO)
    }

    /// Sample the real system clock and emit a complete [`TimecodeFrame`] with shoot-date UBITS.
    pub fn current_frame(&mut self, rate: FrameRate) -> TimecodeFrame {
        let unix = self.now_unix_secs();
        TimecodeFrame {
            tc: self.unix_secs_to_timecode(unix, rate),
            rate,
            user_bits: self.unix_secs_to_shoot_date_ubits(unix),
            source: TimecodeSource::Tod,
            sample_position: None,
            color_frame: false,
            clock_sync: true,
        }
    }
}

/// Seamless internal free-run fallback jammed from the last valid LTC frame (Q7).
///
/// When external LTC drops mid-take, recording continues uninterrupted while this
/// fallback advances frame-accurately from the audio hardware sample counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeRunFallback {
    jam_tc: Timecode,
    jam_sample: u64,
    rate: FrameRate,
    sample_rate: u32,
    user_bits: UserBits,
    active: bool,
}

impl FreeRunFallback {
    /// Jam the fallback generator from the latest valid LTC frame and audio sample index.
    pub fn jam(
        tc: Timecode,
        sample_position: u64,
        rate: FrameRate,
        sample_rate: u32,
        user_bits: UserBits,
    ) -> Result<Self> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        tc.validate(rate)?;
        Ok(Self {
            jam_tc: tc,
            jam_sample: sample_position,
            rate,
            sample_rate,
            user_bits,
            active: false,
        })
    }

    /// Mark free-run fallback active (`LTC LOST — FREE-RUN` amber badge state).
    pub fn activate(&mut self) {
        self.active = true;
    }

    /// Mark external LTC recovered and re-jam to the fresh frame.
    pub fn re_jam(
        &mut self,
        tc: Timecode,
        sample_position: u64,
        user_bits: UserBits,
    ) -> Result<()> {
        tc.validate(self.rate)?;
        self.jam_tc = tc;
        self.jam_sample = sample_position;
        self.user_bits = user_bits;
        self.active = false;
        Ok(())
    }

    /// True while running on internal free-run fallback after LTC loss.
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Synthesize the current free-run [`TimecodeFrame`] at hardware `current_sample`.
    pub fn frame_at_sample(&self, current_sample: u64) -> Result<TimecodeFrame> {
        let elapsed_samples = current_sample.saturating_sub(self.jam_sample);
        let delta_frames = self
            .rate
            .frame_count_for_samples(elapsed_samples, self.sample_rate)?;
        let tc = self
            .jam_tc
            .wrapping_add_frames(delta_frames as i64, self.rate)?;
        Ok(TimecodeFrame {
            tc,
            rate: self.rate,
            user_bits: self.user_bits,
            source: TimecodeSource::FreeRunFallback,
            sample_position: Some(current_sample),
            color_frame: false,
            clock_sync: false,
        })
    }
}

fn system_time_unix_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01 -> `(year, month, day)`).
fn civil_from_days(days_since_epoch: i64) -> (i64, u8, u8) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u8, d as u8)
}

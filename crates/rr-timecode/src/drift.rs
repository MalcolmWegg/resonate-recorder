//! LTC vs. Sample-Clock Drift Watchdog (`RELIABILITY_AND_DPC.md` §3.3)
//! and FPS Mismatch Detector (`DECISIONS_Q1_Q30.md` Q8).

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
use crate::types::Timecode;

/// Drift severity thresholds in frames (`docs/RELIABILITY_AND_DPC.md` §3.3).
pub const DRIFT_WARNING_FRAMES: f64 = 0.25;
pub const DRIFT_CRITICAL_FRAMES: f64 = 0.50;
pub const DRIFT_AUTO_SPLIT_FRAMES: f64 = 2.00;

/// Drift severity level reported to the UI badge and Sound Report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DriftSeverity {
    /// `< ±0.25` frames — healthy lock.
    Normal,
    /// `≥ ±0.25` frames — yellow `TC DRIFT` badge.
    Warning,
    /// `≥ ±0.50` frames — red `TC DRIFT CRITICAL` alert + Sound Report entry.
    Critical,
    /// `≥ ±2.00` frames — automatic take split with fresh `TimeReference` (when enabled).
    AutoSplitRequired,
}

/// Snapshot of a single LTC vs. sample-clock drift measurement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DriftMeasurement {
    pub take_start_tc: Timecode,
    pub expected_tc: Timecode,
    pub actual_tc: Timecode,
    /// Signed drift `actual - expected` in frames.
    pub drift_frames: f64,
    /// Elapsed recording duration in seconds (based on hardware sample count).
    pub elapsed_secs: f64,
    /// Drift rate in frames per second (`drift_frames / elapsed_secs`).
    pub drift_fps: f64,
    /// Nominal configured audio sample rate (Hz).
    pub nominal_sample_rate_hz: f64,
    /// Implied effective hardware sample clock rate relative to external LTC (Hz).
    pub measured_sample_rate_hz: f64,
    pub severity: DriftSeverity,
}

impl DriftMeasurement {
    /// Format a Sound Report entry matching `docs/RELIABILITY_AND_DPC.md` §3.3.
    pub fn format_sound_report_entry(&self, rate: FrameRate) -> String {
        let elapsed_tc = Timecode::from_frame_count(
            (self.elapsed_secs * rate.exact_fps_f64()).round() as u64,
            rate,
        );
        format!(
            "TC DRIFT WARNING at {} (take TC {}):\n  \
             Expected LTC: {}\n  \
             Actual LTC:   {}\n  \
             Drift: {:+.2} frames over {:.1} seconds ({:+.5} fps)\n  \
             Sample clock: {:.1} Hz nominal, measured {:.3} Hz",
            elapsed_tc.format(rate),
            self.take_start_tc.format(rate),
            self.expected_tc.format(rate),
            self.actual_tc.format(rate),
            self.drift_frames,
            self.elapsed_secs,
            self.drift_fps,
            self.nominal_sample_rate_hz,
            self.measured_sample_rate_hz
        )
    }
}

/// Monitors sample-clock drift relative to incoming LTC across multi-hour & midnight rolls.
#[derive(Debug, Clone)]
pub struct DriftMonitor {
    take_start_tc: Timecode,
    rate: FrameRate,
    sample_rate: u32,
    auto_split_enabled: bool,
    last_actual_tc: Timecode,
    /// Unwrapped cumulative actual LTC frames elapsed since take start (handles midnight + >24h).
    unwrapped_actual_frames: i64,
    max_abs_drift_frames: f64,
    last_measurement: Option<DriftMeasurement>,
}

impl DriftMonitor {
    /// Anchor a new drift monitor at take start (`samples_recorded == 0`).
    pub fn new(
        take_start_tc: Timecode,
        rate: FrameRate,
        sample_rate: u32,
        auto_split_enabled: bool,
    ) -> Result<Self> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        take_start_tc.validate(rate)?;
        Ok(Self {
            take_start_tc,
            rate,
            sample_rate,
            auto_split_enabled,
            last_actual_tc: take_start_tc,
            unwrapped_actual_frames: 0,
            max_abs_drift_frames: 0.0,
            last_measurement: None,
        })
    }

    /// Peak absolute drift observed during this take (frames).
    pub const fn max_abs_drift_frames(&self) -> f64 {
        self.max_abs_drift_frames
    }

    /// Most recent drift measurement, if any.
    pub const fn last_measurement(&self) -> Option<&DriftMeasurement> {
        self.last_measurement.as_ref()
    }

    /// Observe an incoming LTC `actual_tc` after `samples_recorded` hardware audio samples.
    ///
    /// Uses exact `u128` rational arithmetic for `expected_frames` (zero float drift over 12h+ rolls)
    /// and unwrapped midnight-safe delta accumulation for `actual_frames`.
    pub fn observe(
        &mut self,
        samples_recorded: u64,
        actual_tc: Timecode,
    ) -> Result<DriftMeasurement> {
        actual_tc.validate(self.rate)?;

        let step = Timecode::signed_frame_delta(self.last_actual_tc, actual_tc, self.rate)?;
        self.unwrapped_actual_frames = self.unwrapped_actual_frames.saturating_add(step);
        self.last_actual_tc = actual_tc;

        let expected_frames = self
            .rate
            .exact_frames_for_samples_f64(samples_recorded, self.sample_rate)?;
        let expected_tc = self
            .take_start_tc
            .wrapping_add_frames(expected_frames.round() as i64, self.rate)?;

        let drift_frames = self.unwrapped_actual_frames as f64 - expected_frames;
        let abs_drift = drift_frames.abs();
        if abs_drift > self.max_abs_drift_frames {
            self.max_abs_drift_frames = abs_drift;
        }

        let elapsed_secs = samples_recorded as f64 / f64::from(self.sample_rate);
        let drift_fps = if elapsed_secs > 0.0 {
            drift_frames / elapsed_secs
        } else {
            0.0
        };

        let nominal_sr = f64::from(self.sample_rate);
        let measured_sr = if self.unwrapped_actual_frames > 0 && elapsed_secs > 0.0 {
            let ltc_secs = self.unwrapped_actual_frames as f64 / self.rate.exact_fps_f64();
            if ltc_secs > 0.0 {
                samples_recorded as f64 / ltc_secs
            } else {
                nominal_sr
            }
        } else {
            nominal_sr
        };

        let severity = if abs_drift >= DRIFT_AUTO_SPLIT_FRAMES && self.auto_split_enabled {
            DriftSeverity::AutoSplitRequired
        } else if abs_drift >= DRIFT_CRITICAL_FRAMES {
            DriftSeverity::Critical
        } else if abs_drift >= DRIFT_WARNING_FRAMES {
            DriftSeverity::Warning
        } else {
            DriftSeverity::Normal
        };

        let m = DriftMeasurement {
            take_start_tc: self.take_start_tc,
            expected_tc,
            actual_tc,
            drift_frames,
            elapsed_secs,
            drift_fps,
            nominal_sample_rate_hz: nominal_sr,
            measured_sample_rate_hz: measured_sr,
            severity,
        };
        self.last_measurement = Some(m);
        Ok(m)
    }
}

/// FPS Mismatch evaluation result (`DECISIONS_Q1_Q30.md` Q8: never silently switch project FPS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FpsMismatch {
    pub project_rate: FrameRate,
    pub detected_rate: FrameRate,
}

/// Compare project framerate against detected incoming LTC rate.
///
/// Returns `Some(FpsMismatch)` whenever the incoming rate disagrees with the project setting.
pub fn check_fps_mismatch(
    project_rate: FrameRate,
    detected_rate: Option<FrameRate>,
) -> Option<FpsMismatch> {
    let detected = detected_rate?;
    if detected != project_rate {
        Some(FpsMismatch {
            project_rate,
            detected_rate: detected,
        })
    } else {
        None
    }
}

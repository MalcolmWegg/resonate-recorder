//! Real-time zero-allocation SMPTE 12M biphase-mark LTC audio decoder with adaptive PLL.

use serde::{Deserialize, Serialize};

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
use crate::ltc_frame::{LtcFrame, LTC_SYNC_WORD, LTC_SYNC_WORD_INVERTED};
use crate::types::{TimecodeFrame, TimecodeSource};

/// Internal state of the LTC biphase-mark decoder (`docs/TIMECODE_AND_ROLL.md` §1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DecoderState {
    /// Waiting for valid bit-period transitions.
    Idle,
    /// Locking onto the 16-bit SMPTE 12M sync word (`0x3FFD` or complement `0xC002`).
    SyncSearch,
    /// Locked and accumulating the next 80-bit frame.
    BitRead,
    /// Validating BCD fields and drop-frame rules on a completed 80-bit frame.
    FrameValidate,
}

/// Decoded LTC frame with exact sample boundaries and PLL telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DecodedLtcFrame {
    /// Raw SMPTE 12M frame payload.
    pub frame: LtcFrame,
    /// Audio sample index where bit 0 of this LTC frame started.
    pub frame_start_sample: u64,
    /// Audio sample index where bit 79 of this LTC frame ended.
    pub frame_end_sample: u64,
    /// PLL-measured LTC framerate in frames per second.
    pub measured_fps: f64,
    /// Best-fit SMPTE framerate inferred from measured bit period + DF flag.
    pub detected_rate: Option<FrameRate>,
    /// True if bitwise-inverted sync (`0xC002`) was detected.
    pub bit_inverted: bool,
}

impl DecodedLtcFrame {
    /// Convert into a normalized [`TimecodeFrame`] using `detected_rate` or fallback `project_rate`.
    pub fn into_timecode_frame(self, project_rate: FrameRate) -> TimecodeFrame {
        TimecodeFrame {
            tc: self.frame.tc,
            rate: self.detected_rate.unwrap_or(project_rate),
            user_bits: self.frame.user_bits,
            source: TimecodeSource::Ltc,
            sample_position: Some(self.frame_start_sample),
            color_frame: self.frame.color_frame,
            clock_sync: self.frame.bgf1,
        }
    }
}

/// Zero-allocation, zero-lock streaming SMPTE 12M LTC decoder.
///
/// Uses sub-sample linear-interpolated zero-crossing detection with adaptive hysteresis,
/// a dual-mode acquisition/tracking PLL (~200 ms locked time constant), and a fixed-size
/// 80-bit circular shift buffer. Safe to invoke directly on a real-time audio thread.
#[derive(Debug, Clone)]
pub struct LtcDecoder {
    sample_rate: u32,
    expected_rate: FrameRate,
    state: DecoderState,
    sample_index: u64,
    prev_x: f32,
    dc_est: f32,
    env_peak: f32,
    schmitt_high: bool,
    pending_zero_cross: f64,
    has_pending_cross: bool,
    last_crossing: Option<f64>,
    bit_period_est: f64,
    min_bit_period: f64,
    max_bit_period: f64,
    expecting_second_half: bool,
    first_half_dt: f64,
    sync_shift: u16,
    bit_ring: [u8; 80],
    ring_head: usize,
    bits_buffered: u32,
    bits_since_sync: u32,
    bit_inverted: bool,
    frames_decoded: u64,
}

impl LtcDecoder {
    /// Create a new streaming LTC decoder tuned to `sample_rate` and nominal `expected_rate`.
    pub fn new(sample_rate: u32, expected_rate: FrameRate) -> Result<Self> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        let nominal_bit = expected_rate.ltc_bit_period_samples(sample_rate)?;
        // Acquisition range spans 23.976..30 fps with ±20% margin for ±5% drift & FPS mismatch.
        let min_bit = FrameRate::Fps30.ltc_bit_period_samples(sample_rate)? * 0.72;
        let max_bit = FrameRate::Fps23_976.ltc_bit_period_samples(sample_rate)? * 1.28;
        Ok(Self {
            sample_rate,
            expected_rate,
            state: DecoderState::Idle,
            sample_index: 0,
            prev_x: 0.0,
            dc_est: 0.0,
            env_peak: 0.0,
            schmitt_high: false,
            pending_zero_cross: 0.0,
            has_pending_cross: false,
            last_crossing: None,
            bit_period_est: nominal_bit,
            min_bit_period: min_bit,
            max_bit_period: max_bit,
            expecting_second_half: false,
            first_half_dt: 0.0,
            sync_shift: 0,
            bit_ring: [0u8; 80],
            ring_head: 0,
            bits_buffered: 0,
            bits_since_sync: 0,
            bit_inverted: false,
            frames_decoded: 0,
        })
    }

    /// Current decoder state machine phase.
    pub const fn state(&self) -> DecoderState {
        self.state
    }

    /// Total valid LTC frames decoded since initialization or reset.
    pub const fn frames_decoded(&self) -> u64 {
        self.frames_decoded
    }

    /// Current PLL estimate of the incoming LTC framerate in fps.
    pub fn measured_fps(&self) -> f64 {
        self.sample_rate as f64 / (80.0 * self.bit_period_est)
    }

    /// Reset sync and bit buffers (preserving `sample_index`).
    pub fn reset_sync(&mut self) {
        self.state = DecoderState::Idle;
        self.expecting_second_half = false;
        self.first_half_dt = 0.0;
        self.sync_shift = 0;
        self.bits_buffered = 0;
        self.bits_since_sync = 0;
        self.bit_inverted = false;
    }

    /// Feed a single mono `f32` audio sample into the decoder (zero-alloc, O(1)).
    ///
    /// Returns `Some(DecodedLtcFrame)` on the sample where bit 79 of a valid frame completes.
    #[inline]
    pub fn process_sample(&mut self, sample: f32) -> Option<DecodedLtcFrame> {
        let idx = self.sample_index;
        self.sample_index = idx.wrapping_add(1);

        // Gentle DC blocker + adaptive envelope for hysteresis threshold.
        self.dc_est += 0.001 * (sample - self.dc_est);
        let x = sample - self.dc_est;
        let abs_x = x.abs();
        if abs_x > self.env_peak {
            self.env_peak = self.env_peak * 0.75 + abs_x * 0.25;
        } else {
            self.env_peak *= 0.9995;
        }

        // Track exact sub-sample zero-crossing whenever sign flips.
        if (self.prev_x <= 0.0 && x > 0.0) || (self.prev_x >= 0.0 && x < 0.0) {
            let denom = x - self.prev_x;
            let frac = if denom.abs() > 1e-12 {
                (-self.prev_x / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            self.pending_zero_cross = idx.saturating_sub(1) as f64 + f64::from(frac);
            self.has_pending_cross = true;
        }
        self.prev_x = x;

        let hyst = (self.env_peak * 0.15).max(0.001);
        let edge = if !self.schmitt_high && x >= hyst {
            self.schmitt_high = true;
            true
        } else if self.schmitt_high && x <= -hyst {
            self.schmitt_high = false;
            true
        } else {
            false
        };

        if !edge {
            // Detect silence dropout (> 4 full bit cells without transition) -> Idle.
            if let Some(last) = self.last_crossing {
                if (idx as f64 - last) > self.bit_period_est * 4.0
                    && self.state != DecoderState::Idle
                {
                    self.reset_sync();
                }
            }
            return None;
        }

        let cross_t = if self.has_pending_cross {
            self.has_pending_cross = false;
            self.pending_zero_cross
        } else {
            idx as f64
        };

        self.handle_transition(cross_t)
    }

    /// Process a slice of mono `f32` audio samples with zero heap allocations.
    pub fn process_samples<F>(&mut self, samples: &[f32], mut on_frame: F)
    where
        F: FnMut(DecodedLtcFrame),
    {
        for &s in samples {
            if let Some(frame) = self.process_sample(s) {
                on_frame(frame);
            }
        }
    }

    /// Convenience helper that decodes all frames in `samples` into a `Vec`.
    pub fn decode_buffer(&mut self, samples: &[f32]) -> Vec<DecodedLtcFrame> {
        let mut out = Vec::new();
        self.process_samples(samples, |f| out.push(f));
        out
    }

    fn handle_transition(&mut self, cross_t: f64) -> Option<DecodedLtcFrame> {
        let Some(prev_t) = self.last_crossing else {
            self.last_crossing = Some(cross_t);
            return None;
        };
        self.last_crossing = Some(cross_t);

        let dt = cross_t - prev_t;
        if dt <= 0.0 || !dt.is_finite() {
            return None;
        }

        let t = self.bit_period_est;

        // Ignore ultra-short glitch spikes (< 25% of bit period).
        if dt < t * 0.25 {
            return None;
        }

        // Long gap (> 145% of bit period) means signal loss -> reset to Idle.
        if dt > t * 1.45 {
            self.reset_sync();
            return None;
        }

        // Transition from Idle -> SyncSearch once we see a plausible half- or full-bit cell.
        if self.state == DecoderState::Idle {
            self.state = DecoderState::SyncSearch;
        }

        // Decision boundary between half-bit (0.5T) and full-bit (1.0T) is 0.75T.
        if dt < t * 0.75 {
            if self.expecting_second_half {
                let measured_t = self.first_half_dt + dt;
                self.expecting_second_half = false;
                self.update_pll(measured_t);
                return self.push_bit(1, cross_t);
            }
            self.expecting_second_half = true;
            self.first_half_dt = dt;
            None
        } else {
            // Full bit cell -> logic 0 (also clears any orphaned half-bit immediately).
            self.expecting_second_half = false;
            self.update_pll(dt);
            self.push_bit(0, cross_t)
        }
    }

    #[inline]
    fn update_pll(&mut self, measured_t: f64) {
        if measured_t < self.min_bit_period || measured_t > self.max_bit_period {
            return;
        }
        // Fast acquisition during SyncSearch; ~200 ms time constant (~400 bits) once locked.
        let alpha = match self.state {
            DecoderState::Idle | DecoderState::SyncSearch => 0.10,
            DecoderState::BitRead | DecoderState::FrameValidate => 0.005,
        };
        self.bit_period_est = (self.bit_period_est + alpha * (measured_t - self.bit_period_est))
            .clamp(self.min_bit_period, self.max_bit_period);
    }

    fn push_bit(&mut self, bit: u8, cross_t: f64) -> Option<DecodedLtcFrame> {
        self.bit_ring[self.ring_head] = bit & 1;
        self.ring_head = (self.ring_head + 1) % 80;
        self.bits_buffered = self.bits_buffered.saturating_add(1).min(80);
        self.bits_since_sync = self.bits_since_sync.saturating_add(1);
        self.sync_shift = (self.sync_shift << 1) | u16::from(bit & 1);

        let sync_normal = self.sync_shift == LTC_SYNC_WORD;
        let sync_inverted = self.sync_shift == LTC_SYNC_WORD_INVERTED;

        if sync_normal || sync_inverted {
            let inverted = sync_inverted;
            let have_full_frame = self.bits_buffered >= 80
                && (self.state != DecoderState::BitRead || self.bits_since_sync == 80);

            self.bit_inverted = inverted;
            self.bits_since_sync = 0;

            if have_full_frame {
                self.state = DecoderState::FrameValidate;
                if let Some(decoded) = self.validate_buffered_frame(inverted, cross_t) {
                    self.state = DecoderState::BitRead;
                    self.frames_decoded = self.frames_decoded.saturating_add(1);
                    return Some(decoded);
                }
                self.state = DecoderState::SyncSearch;
            } else {
                // First sync anchor seen before 80 full bits arrived; next frame will be complete.
                self.state = DecoderState::BitRead;
            }
        } else if self.state == DecoderState::BitRead && self.bits_since_sync > 82 {
            // Missed expected sync word at bit 80 -> drop back to SyncSearch.
            self.state = DecoderState::SyncSearch;
        }

        None
    }

    fn validate_buffered_frame(&self, inverted: bool, end_t: f64) -> Option<DecodedLtcFrame> {
        let mut packed = [0u8; 10];
        for i in 0..80 {
            let raw = self.bit_ring[(self.ring_head + i) % 80];
            let bit = if inverted { raw ^ 1 } else { raw };
            if bit != 0 {
                packed[i / 8] |= 1 << (i % 8);
            }
        }

        let measured_fps = self.measured_fps();
        let df_flag = ((packed[1] >> 2) & 1) != 0;
        let detected_rate =
            FrameRate::detect_from_bit_period(self.bit_period_est, self.sample_rate, df_flag);

        let frame =
            LtcFrame::decode_bits(&packed, detected_rate.or(Some(self.expected_rate))).ok()?;

        let frame_samples = (80.0 * self.bit_period_est).round() as u64;
        let frame_end_sample = end_t.round().max(0.0) as u64;
        let frame_start_sample = frame_end_sample.saturating_sub(frame_samples);

        Some(DecodedLtcFrame {
            frame,
            frame_start_sample,
            frame_end_sample,
            measured_fps,
            detected_rate,
            bit_inverted: inverted,
        })
    }
}

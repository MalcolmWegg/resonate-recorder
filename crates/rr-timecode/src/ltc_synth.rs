//! Deterministic pure-Rust SMPTE 12M LTC audio waveform synthesizer.

use crate::error::{Result, TimecodeError};
use crate::framerate::FrameRate;
use crate::ltc_decode::LtcDecoder;
use crate::ltc_frame::{get_bit, LtcFrame};
use crate::types::{Timecode, UserBits};

/// Default finite slew transition length in samples (~40-60 us at 48 kHz).
pub const DEFAULT_SLEW_SAMPLES: usize = 3;

/// Deterministic biphase-mark LTC audio synthesizer supporting all 6 SMPTE framerates.
///
/// Maintains continuous phase polarity and fractional sample timing across consecutive
/// frames so multi-frame streams have zero cumulative drift and zero splice glitches.
#[derive(Debug, Clone)]
pub struct LtcSynth {
    sample_rate: u32,
    rate: FrameRate,
    slew_samples: usize,
    speed_ratio: f64,
    invert_polarity: bool,
    user_bits: UserBits,
    /// Current bipolar plateau sign (`+1.0` or `-1.0`).
    current_level: f32,
    /// Continuous fractional sample cursor relative to emitted sample count.
    frac_phase: f64,
}

impl LtcSynth {
    /// Create a new deterministic LTC synthesizer for `sample_rate` and `rate`.
    pub fn new(sample_rate: u32, rate: FrameRate) -> Result<Self> {
        if sample_rate == 0 {
            return Err(TimecodeError::InvalidSampleRate(sample_rate));
        }
        Ok(Self {
            sample_rate,
            rate,
            slew_samples: DEFAULT_SLEW_SAMPLES,
            speed_ratio: 1.0,
            invert_polarity: false,
            user_bits: UserBits::ZERO,
            current_level: -1.0,
            frac_phase: 0.0,
        })
    }

    /// Configure finite transition slew width in samples (clamped safely to quarter-bit cell).
    pub fn with_slew_samples(mut self, slew_samples: usize) -> Self {
        self.slew_samples = slew_samples.max(1);
        self
    }

    /// Configure playback speed multiplier (e.g., `1.05` = +5% fast, `0.95` = -5% slow).
    pub fn with_speed_ratio(mut self, speed_ratio: f64) -> Self {
        if speed_ratio.is_finite() && speed_ratio > 0.1 {
            self.speed_ratio = speed_ratio;
        }
        self
    }

    /// Configure waveform polarity inversion (multiplies rendered output by `-1.0`).
    pub fn with_invert_polarity(mut self, invert: bool) -> Self {
        self.invert_polarity = invert;
        self
    }

    /// Set default user bits embedded in subsequent [`Self::render_frame`] calls.
    pub fn with_user_bits(mut self, user_bits: UserBits) -> Self {
        self.user_bits = user_bits;
        self
    }

    /// Change the user bits without restarting the waveform.
    pub fn set_user_bits(&mut self, user_bits: UserBits) {
        self.user_bits = user_bits;
    }

    /// User bits embedded in rendered frames.
    pub const fn user_bits(&self) -> UserBits {
        self.user_bits
    }

    /// Change the speed multiplier without restarting the waveform.
    pub fn set_speed_ratio(&mut self, speed_ratio: f64) {
        if speed_ratio.is_finite() && speed_ratio > 0.1 {
            self.speed_ratio = speed_ratio;
        }
    }

    /// Configured audio sample rate in Hz.
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Configured SMPTE framerate.
    pub const fn rate(&self) -> FrameRate {
        self.rate
    }

    /// Maximum sample count a single rendered frame can occupy at the current settings.
    pub fn max_frame_samples(&self) -> Result<usize> {
        let nominal = self.rate.samples_per_frame_f64(self.sample_rate)? / self.speed_ratio;
        Ok(nominal.ceil() as usize + 2)
    }

    /// Render a single `Timecode` frame into a newly allocated `Vec<f32>`.
    pub fn render_frame(&mut self, tc: Timecode, amplitude: f32) -> Result<Vec<f32>> {
        let frame = LtcFrame::new(tc, self.rate, self.user_bits)?;
        let cap = self.max_frame_samples()?;
        let mut out = vec![0.0f32; cap];
        let written = self.render_ltc_frame_into(&frame, amplitude, &mut out)?;
        out.truncate(written);
        Ok(out)
    }

    /// Render a contiguous sequence of `count` frames starting at `start_tc`.
    pub fn render_sequence(
        &mut self,
        start_tc: Timecode,
        count: usize,
        amplitude: f32,
    ) -> Result<Vec<f32>> {
        let approx_per_frame = self.max_frame_samples()?;
        let mut out = Vec::with_capacity(approx_per_frame.saturating_mul(count));
        let mut tc = start_tc;
        let mut scratch = vec![0.0f32; approx_per_frame];
        for _ in 0..count {
            let frame = LtcFrame::new(tc, self.rate, self.user_bits)?;
            let n = self.render_ltc_frame_into(&frame, amplitude, &mut scratch)?;
            out.extend_from_slice(&scratch[..n]);
            tc = tc.next_frame(self.rate)?;
        }
        Ok(out)
    }

    /// Zero-allocation render of an [`LtcFrame`] directly into caller-provided `out`.
    ///
    /// Returns the exact number of samples written. Safe for real-time audio threads.
    pub fn render_ltc_frame_into(
        &mut self,
        frame: &LtcFrame,
        amplitude: f32,
        out: &mut [f32],
    ) -> Result<usize> {
        let bits = frame.encode_bits(self.rate)?;
        let bit_period = self.rate.ltc_bit_period_samples(self.sample_rate)? / self.speed_ratio;
        let frame_end = self.frac_phase + 80.0 * bit_period;
        let sample_count = frame_end.floor() as usize;
        if out.len() < sample_count {
            return Err(TimecodeError::BufferTooSmall {
                required: sample_count,
                available: out.len(),
            });
        }

        // Clamp slew to at most 40% of a half-bit cell so transitions cleanly cross zero
        // and reach full plateau even at 30 fps / 48 kHz (10 samples per half-bit).
        let max_slew = (bit_period * 0.2).max(1.0);
        let slew = (self.slew_samples as f64).min(max_slew);
        let amp = if self.invert_polarity {
            -amplitude
        } else {
            amplitude
        };

        // Precompute exact transition timestamps and target levels for all 80 bits
        // (at most 160 transitions per frame, strictly stack-allocated).
        let mut trans_t = [0.0f64; 160];
        let mut trans_from = [0.0f32; 160];
        let mut trans_to = [0.0f32; 160];
        let mut trans_len = 0usize;

        let mut cur_t = self.frac_phase;
        let mut lvl = self.current_level;
        for bit_idx in 0..80 {
            // Start-of-bit transition (always present in biphase-mark)
            let next_lvl = -lvl;
            trans_t[trans_len] = cur_t;
            trans_from[trans_len] = lvl;
            trans_to[trans_len] = next_lvl;
            trans_len += 1;
            lvl = next_lvl;

            // Midpoint transition (present iff bit == 1)
            if get_bit(&bits, bit_idx) != 0 {
                let mid_lvl = -lvl;
                trans_t[trans_len] = cur_t + 0.5 * bit_period;
                trans_from[trans_len] = lvl;
                trans_to[trans_len] = mid_lvl;
                trans_len += 1;
                lvl = mid_lvl;
            }
            cur_t += bit_period;
        }

        // Sample the exact continuous piecewise-linear waveform at each integer sample index.
        let mut ti = 0usize;
        let mut active_lvl = self.current_level;
        for (i, slot) in out.iter_mut().take(sample_count).enumerate() {
            let t = i as f64;
            while ti + 1 < trans_len && trans_t[ti + 1] <= t {
                active_lvl = trans_to[ti];
                ti += 1;
            }
            let val = if ti < trans_len && t >= trans_t[ti] {
                let dt = t - trans_t[ti];
                if dt < slew {
                    let frac = (dt / slew) as f32;
                    trans_from[ti] + (trans_to[ti] - trans_from[ti]) * frac
                } else {
                    trans_to[ti]
                }
            } else {
                active_lvl
            };
            *slot = val * amp;
        }

        self.current_level = lvl;
        self.frac_phase = frame_end - sample_count as f64;
        Ok(sample_count)
    }

    /// Built-in round-trip self-test (per `docs/TIMECODE_AND_ROLL.md` §5.3).
    pub fn selftest(sample_rate: u32, rate: FrameRate) -> Result<()> {
        let mut synth =
            Self::new(sample_rate, rate)?.with_user_bits(UserBits([0x12, 0x13, 0x26, 0x00]));
        let start = Timecode::validated(1, 2, 3, 4, rate)?;
        let audio = synth.render_sequence(start, 8, 0.5)?;
        let mut dec = LtcDecoder::new(sample_rate, rate)?;
        let decoded = dec.decode_buffer(&audio);
        if decoded.len() < 4 {
            return Err(TimecodeError::InvalidLtcFrame(
                "selftest decoded too few frames",
            ));
        }
        let mut expected = start;
        let first_tc = decoded[0].frame.tc;
        let mut matched_offset = false;
        for _ in 0..8 {
            if expected == first_tc {
                matched_offset = true;
                break;
            }
            expected = expected.next_frame(rate)?;
        }
        if !matched_offset {
            return Err(TimecodeError::InvalidLtcFrame("selftest timecode mismatch"));
        }
        for item in &decoded {
            if item.frame.tc != expected {
                return Err(TimecodeError::InvalidLtcFrame(
                    "selftest sequence discontinuity",
                ));
            }
            expected = expected.next_frame(rate)?;
        }
        Ok(())
    }
}

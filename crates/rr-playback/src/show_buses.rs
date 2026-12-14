//! Multi-bus output routing (`Bus A–E`: PA, Earwig, LTC, Video Village, Thumper) and
//! zero-allocation real-time SMPTE 12M LTC streamer (`docs/PLAYBACK_AND_TOOLKIT.md` §2 & §5).

use rr_timecode::{FrameRate, LtcFrame, LtcSynth, Timecode, UserBits};
use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};
use crate::varispeed::validate_varispeed;

/// Borrowed mutable slice bundle for all 5 logical Show Playback output buses.
pub struct ShowBusBuffers<'a> {
    /// Bus A — On-Set PA Speaker (Stereo L/R, clean music mix).
    pub pa_l: &'a mut [f32],
    pub pa_r: &'a mut [f32],
    /// Bus B — Actor Earwig / IFB (Stereo L/R, music + click/count-in).
    pub earwig_l: &'a mut [f32],
    pub earwig_r: &'a mut [f32],
    /// Bus C — Frame-Accurate SMPTE LTC Out (Mono, synced to timeline + offset + varispeed).
    pub ltc: &'a mut [f32],
    /// Bus D — Video Village / Headphone Monitor Reference (Stereo L/R).
    pub village_l: &'a mut [f32],
    pub village_r: &'a mut [f32],
    /// Bus E — Dedicated Thumper Sub-Bass Pulse Out (Mono, 50 Hz accented downbeat).
    pub thumper: &'a mut [f32],
}

impl<'a> ShowBusBuffers<'a> {
    /// Minimum common frame count across all 8 bus buffers.
    #[inline]
    pub fn frame_len(&self) -> usize {
        self.pa_l
            .len()
            .min(self.pa_r.len())
            .min(self.earwig_l.len())
            .min(self.earwig_r.len())
            .min(self.ltc.len())
            .min(self.village_l.len())
            .min(self.village_r.len())
            .min(self.thumper.len())
    }

    /// Zero all bus buffers over `frames`.
    #[inline]
    pub fn clear(&mut self, frames: usize) {
        for i in 0..frames {
            self.pa_l[i] = 0.0;
            self.pa_r[i] = 0.0;
            self.earwig_l[i] = 0.0;
            self.earwig_r[i] = 0.0;
            self.ltc[i] = 0.0;
            self.village_l[i] = 0.0;
            self.village_r[i] = 0.0;
            self.thumper[i] = 0.0;
        }
    }
}

/// Output patchbay mapping logical Show Playback buses (`Bus A–E`) to physical ASIO/WASAPI
/// output channel indices (`0..512`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowBusPatchbay {
    pub pa_left: Option<usize>,
    pub pa_right: Option<usize>,
    pub earwig_left: Option<usize>,
    pub earwig_right: Option<usize>,
    pub ltc_out: Option<usize>,
    pub village_left: Option<usize>,
    pub village_right: Option<usize>,
    pub thumper_out: Option<usize>,
}

impl Default for ShowBusPatchbay {
    fn default() -> Self {
        Self {
            pa_left: Some(0),
            pa_right: Some(1),
            earwig_left: Some(2),
            earwig_right: Some(3),
            ltc_out: Some(4),
            village_left: Some(5),
            village_right: Some(6),
            thumper_out: Some(7),
        }
    }
}

impl ShowBusPatchbay {
    /// Write a single frame of all 5 buses into an interleaved multi-channel output slice.
    /// Zero allocations and strictly bounds-checked.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn write_frame_interleaved(
        &self,
        out: &mut [f32],
        frame_idx: usize,
        out_channels: usize,
        pa_l: f32,
        pa_r: f32,
        earwig_l: f32,
        earwig_r: f32,
        ltc: f32,
        village_l: f32,
        village_r: f32,
        thumper: f32,
    ) {
        if out_channels == 0 {
            return;
        }
        let base = frame_idx * out_channels;
        if base + out_channels > out.len() {
            return;
        }
        let pairs = [
            (self.pa_left, pa_l),
            (self.pa_right, pa_r),
            (self.earwig_left, earwig_l),
            (self.earwig_right, earwig_r),
            (self.ltc_out, ltc),
            (self.village_left, village_l),
            (self.village_right, village_r),
            (self.thumper_out, thumper),
        ];
        for (slot, val) in pairs {
            if let Some(ch) = slot {
                if ch < out_channels {
                    out[base + ch] += val;
                }
            }
        }
    }
}

/// Zero-allocation streaming SMPTE 12M LTC generator locked to playback timeline position,
/// per-song LTC Start Offset (Q17), and varispeed rate (`25%–200%`).
#[derive(Debug, Clone)]
pub struct RealtimeLtcStreamer {
    sample_rate: u32,
    rate: FrameRate,
    start_offset: Timecode,
    speed_ratio: f64,
    amplitude: f32,
    synth: LtcSynth,
    current_tc: Timecode,
    scratch: Vec<f32>,
    scratch_len: usize,
    scratch_pos: usize,
}

impl RealtimeLtcStreamer {
    /// Allocate a new LTC streamer with pre-sized scratch buffer (sized for `0.25x` varispeed so
    /// runtime rendering performs zero heap allocations).
    pub fn new(
        sample_rate: u32,
        rate: FrameRate,
        start_offset: Timecode,
        amplitude: f32,
    ) -> Result<Self> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        let slow_synth = LtcSynth::new(sample_rate, rate)?.with_speed_ratio(0.25);
        let max_cap = slow_synth.max_frame_samples()?.saturating_add(64);
        let synth = LtcSynth::new(sample_rate, rate)?;
        Ok(Self {
            sample_rate,
            rate,
            start_offset,
            speed_ratio: 1.0,
            amplitude: amplitude.clamp(0.01, 0.95),
            synth,
            current_tc: start_offset,
            scratch: vec![0.0f32; max_cap],
            scratch_len: 0,
            scratch_pos: 0,
        })
    }

    /// Update per-song LTC Start Offset (Q17) and re-lock to `timeline_frame`.
    pub fn set_start_offset(&mut self, offset: Timecode, timeline_frame: u64) -> Result<()> {
        self.start_offset = offset;
        self.sync_to_timeline_frame(timeline_frame)
    }

    /// Update varispeed multiplier without allocating.
    pub fn set_speed_ratio(&mut self, ratio: f64) -> Result<()> {
        let ratio = validate_varispeed(ratio)?;
        self.speed_ratio = ratio;
        self.synth = LtcSynth::new(self.sample_rate, self.rate)?.with_speed_ratio(ratio);
        Ok(())
    }

    /// Re-synchronize LTC timecode generator to an exact playback `timeline_frame`
    /// (`TC = start_offset + timeline_frame`).
    pub fn sync_to_timeline_frame(&mut self, timeline_frame: u64) -> Result<()> {
        let base_samples = self
            .start_offset
            .to_time_reference(self.rate, self.sample_rate)?;
        let target_samples = base_samples.saturating_add(timeline_frame);
        self.current_tc =
            Timecode::from_time_reference(target_samples, self.rate, self.sample_rate)?;
        self.scratch_len = 0;
        self.scratch_pos = 0;
        Ok(())
    }

    /// Current timecode being synthesized on Bus C.
    #[inline]
    pub fn current_timecode(&self) -> Timecode {
        self.current_tc
    }

    /// Produce the next mono LTC sample for Bus C. Strictly zero heap allocations.
    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if self.scratch_pos >= self.scratch_len {
            let Ok(frame) = LtcFrame::new(self.current_tc, self.rate, UserBits::ZERO) else {
                return 0.0;
            };
            let Ok(written) =
                self.synth
                    .render_ltc_frame_into(&frame, self.amplitude, &mut self.scratch)
            else {
                return 0.0;
            };
            self.scratch_len = written;
            self.scratch_pos = 0;
            if let Ok(next) = self.current_tc.next_frame(self.rate) {
                self.current_tc = next;
            }
            if written == 0 {
                return 0.0;
            }
        }
        let s = self.scratch[self.scratch_pos];
        self.scratch_pos += 1;
        s
    }
}

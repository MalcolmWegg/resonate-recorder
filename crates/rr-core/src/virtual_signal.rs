//! Deterministic test signal generators and fault-injection modes for [`crate::VirtualAudioBackend`].

use std::f64::consts::TAU;

use rr_timecode::{FrameRate, LtcFrame, LtcSynth, Timecode, UserBits};
use serde::{Deserialize, Serialize};

/// Deterministic test signal per channel (`docs/AUDIO_PIPELINE.md` §4).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum VirtualSignal {
    Silence,
    Sine {
        freq_hz: f32,
        amplitude: f32,
    },
    PinkNoise {
        seed: u64,
        amplitude: f32,
    },
    Ltc {
        fps: FrameRate,
        start_tc: Timecode,
    },
    Sweep {
        start_hz: f32,
        end_hz: f32,
        duration_secs: f32,
        amplitude: f32,
    },
    /// Constant non-zero DC level (useful for deterministic continuity & wedge tests).
    Constant {
        value: f32,
    },
}

/// Fault-injection mode for CT-111-D DPC jitter & wedged-driver recovery testing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum VirtualFaultMode {
    #[default]
    None,
    /// Inject an artificial delay (in microseconds) on specific callback indices.
    JitterSpikesUs { spikes: Vec<(u64, u64)> },
    /// Repeat bit-identical non-zero payload starting at `from_callback` (stuck DMA wedge test).
    StuckDma { from_callback: u64 },
    /// Simulate hard callback stall (sleep `stall_ms`) at `at_callback`.
    CallbackStall { at_callback: u64, stall_ms: u64 },
}

/// Pacing mode for the virtual driver thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VirtualPacing {
    /// Sleep to approximate real-time callback cadence.
    #[default]
    RealTime,
    /// Run callbacks as fast as possible for accelerated headless stress/soak tests.
    Accelerated,
}

/// Configuration for [`crate::VirtualAudioBackend`].
#[derive(Debug, Clone)]
pub struct VirtualBackendConfig {
    pub default_signal: VirtualSignal,
    /// Optional per-channel signal overrides `(channel_index, signal)`.
    pub channel_overrides: Vec<(usize, VirtualSignal)>,
    pub pacing: VirtualPacing,
    pub fault_mode: VirtualFaultMode,
    /// Optional maximum number of callbacks before stopping automatically (`None` = infinite).
    pub max_callbacks: Option<u64>,
}

impl Default for VirtualBackendConfig {
    fn default() -> Self {
        Self {
            default_signal: VirtualSignal::Sine {
                freq_hz: 1_000.0,
                amplitude: 0.1,
            },
            channel_overrides: Vec::new(),
            pacing: VirtualPacing::RealTime,
            fault_mode: VirtualFaultMode::None,
            max_callbacks: None,
        }
    }
}

struct LtcChannelState {
    synth: LtcSynth,
    fps: FrameRate,
    next_tc: Timecode,
    buf: Vec<f32>,
    valid_len: usize,
    pos: usize,
}

impl LtcChannelState {
    fn new(sample_rate: u32, fps: FrameRate, start_tc: Timecode) -> Option<Self> {
        let synth = LtcSynth::new(sample_rate, fps).ok()?;
        let cap = synth.max_frame_samples().ok()?.max(256);
        let mut st = Self {
            synth,
            fps,
            next_tc: start_tc,
            buf: vec![0.0; cap],
            valid_len: 0,
            pos: 0,
        };
        st.refill();
        Some(st)
    }

    fn refill(&mut self) {
        if let Ok(frame) = LtcFrame::new(self.next_tc, self.fps, UserBits::ZERO) {
            if let Ok(n) = self.synth.render_ltc_frame_into(&frame, 0.5, &mut self.buf) {
                self.valid_len = n;
                self.pos = 0;
                if let Ok(next) = self.next_tc.next_frame(self.fps) {
                    self.next_tc = next;
                }
            }
        }
    }

    #[inline]
    fn next_sample(&mut self) -> f32 {
        if self.pos >= self.valid_len {
            self.refill();
        }
        let s = self.buf.get(self.pos).copied().unwrap_or(0.0);
        self.pos += 1;
        s
    }
}

pub(crate) struct ChannelGenerator {
    signal: VirtualSignal,
    phase: f64,
    rng: u64,
    pink_b: [f32; 3],
    ltc: Option<LtcChannelState>,
    sample_index: u64,
}

impl ChannelGenerator {
    pub(crate) fn new(signal: VirtualSignal, sample_rate: u32) -> Self {
        let ltc = match signal {
            VirtualSignal::Ltc { fps, start_tc } => {
                LtcChannelState::new(sample_rate, fps, start_tc)
            }
            _ => None,
        };
        let seed = match signal {
            VirtualSignal::PinkNoise { seed, .. } => seed.max(1),
            _ => 0x9E37_79B9_7F4A_7C15,
        };
        Self {
            signal,
            phase: 0.0,
            rng: seed,
            pink_b: [0.0; 3],
            ltc,
            sample_index: 0,
        }
    }

    #[inline]
    pub(crate) fn next_sample(&mut self, sample_rate: f64) -> f32 {
        match self.signal {
            VirtualSignal::Silence => 0.0,
            VirtualSignal::Constant { value } => value,
            VirtualSignal::Sine { freq_hz, amplitude } => {
                let s = (self.phase.sin() as f32) * amplitude;
                self.phase += TAU * (freq_hz as f64) / sample_rate;
                if self.phase >= TAU {
                    self.phase -= TAU;
                }
                s
            }
            VirtualSignal::PinkNoise { amplitude, .. } => {
                let w = self.next_white();
                self.pink_b[0] = 0.997_65 * self.pink_b[0] + w * 0.099_046;
                self.pink_b[1] = 0.963_00 * self.pink_b[1] + w * 0.296_516_4;
                self.pink_b[2] = 0.570_00 * self.pink_b[2] + w * 1.052_691_3;
                ((self.pink_b[0] + self.pink_b[1] + self.pink_b[2] + w * 0.1848) * 0.2 * amplitude)
                    .clamp(-1.0, 1.0)
            }
            VirtualSignal::Sweep {
                start_hz,
                end_hz,
                duration_secs,
                amplitude,
            } => {
                let dur = (duration_secs.max(0.1)) as f64;
                let t = ((self.sample_index as f64) / sample_rate) % dur;
                let ratio = (end_hz.max(1.0) as f64) / (start_hz.max(1.0) as f64);
                let freq = (start_hz.max(1.0) as f64) * ratio.powf(t / dur);
                let s = (self.phase.sin() as f32) * amplitude;
                self.phase += TAU * freq / sample_rate;
                if self.phase >= TAU {
                    self.phase -= TAU;
                }
                self.sample_index += 1;
                s
            }
            VirtualSignal::Ltc { .. } => {
                self.ltc.as_mut().map_or(0.0, LtcChannelState::next_sample)
            }
        }
    }

    #[inline]
    fn next_white(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        let norm = (x >> 40) as f32 / ((1u32 << 24) as f32);
        norm * 2.0 - 1.0
    }
}

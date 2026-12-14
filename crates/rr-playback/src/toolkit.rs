//! WildTrax-parity Audio Toolkit Generators & Cart Utilities (`docs/PLAYBACK_AND_TOOLKIT.md` §4):
//! - Zero-alloc Signal / LTC Generator (`1 kHz -20 dBFS` tone, logarithmic sine sweep,
//!   Voss-McCartney pink noise, and live SMPTE LTC)
//! - PIN-Locked Guest Mode guard (locks config edits while allowing 2nd operator/A2 to roll)
//! - Re-exports of WildTrax-parity Batch Metadata/Note Banks, Snapshots+Recall Safe,
//!   Place-by-Timecode Conform, and BLE Timecode interfaces.

use std::f64::consts::TAU;

use rr_core::{dbfs_to_linear, DEFAULT_TONE_DBFS, DEFAULT_TONE_FREQ_HZ};
use rr_timecode::{FrameRate, Timecode};
use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};
use crate::show_buses::RealtimeLtcStreamer;

pub use rr_storage::{
    batch_retag_takes, place_by_timecode_merge, recall_snapshot, split_poly_to_mono,
    stitch_auto_split_parts, ConformMergeReport, NoteBank, RecallSafeMask, SessionSnapshot,
};
pub use rr_timecode::{
    encode_ble_timecode_payload, parse_ble_timecode_payload, BleDeviceKind, BleTimecodeDevice,
    BleTimecodeEvent, BleTimecodeProvider, MockBleTimecodeProvider,
};

/// Selectable test waveform for [`ToolkitSignalGenerator`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ToolkitSignalMode {
    Off,
    /// Calibration reference sine wave (default `1 kHz @ -20 dBFS`).
    SineTone {
        freq_hz: f64,
    },
    /// Continuous logarithmic sine sweep (`start_hz -> end_hz` over `duration_secs`).
    LogSineSweep {
        start_hz: f64,
        end_hz: f64,
        duration_secs: f64,
    },
    /// Voss-McCartney 7-octave pink noise (`-3 dB/octave`).
    PinkNoise,
    /// Real-time SMPTE 12M LTC signal.
    SmpteLtc {
        rate: FrameRate,
    },
}

impl Default for ToolkitSignalMode {
    fn default() -> Self {
        Self::SineTone {
            freq_hz: DEFAULT_TONE_FREQ_HZ,
        }
    }
}

/// Zero-allocation (post-init) Audio Toolkit Signal & LTC Generator.
pub struct ToolkitSignalGenerator {
    sample_rate: u32,
    mode: ToolkitSignalMode,
    level_dbfs: f32,
    amp: f32,
    phase: f64,
    sweep_sample: u64,
    rng_state: u64,
    pink_b: [f32; 7],
    ltc: RealtimeLtcStreamer,
}

impl ToolkitSignalGenerator {
    /// Create a new toolkit signal generator (`1 kHz @ -20 dBFS` default).
    pub fn new(sample_rate: u32, rate: FrameRate) -> Result<Self> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        let start_tc = Timecode::new(1, 0, 0, 0);
        let ltc = RealtimeLtcStreamer::new(sample_rate, rate, start_tc, 0.35)?;
        Ok(Self {
            sample_rate,
            mode: ToolkitSignalMode::default(),
            level_dbfs: DEFAULT_TONE_DBFS,
            amp: dbfs_to_linear(DEFAULT_TONE_DBFS),
            phase: 0.0,
            sweep_sample: 0,
            rng_state: 0x5EED_CAFE_1234_5678,
            pink_b: [0.0; 7],
            ltc,
        })
    }

    /// Switch active generator mode cleanly.
    pub fn set_mode(&mut self, mode: ToolkitSignalMode) -> Result<()> {
        if let ToolkitSignalMode::SmpteLtc { rate } = mode {
            let tc = self.ltc.current_timecode();
            self.ltc = RealtimeLtcStreamer::new(self.sample_rate, rate, tc, self.amp.max(0.05))?;
        }
        self.mode = mode;
        self.sweep_sample = 0;
        Ok(())
    }

    /// Update output level in dBFS (`-60.0..=0.0`).
    #[inline]
    pub fn set_level_dbfs(&mut self, dbfs: f32) {
        self.level_dbfs = dbfs.clamp(-60.0, 0.0);
        self.amp = dbfs_to_linear(self.level_dbfs);
    }

    /// Active signal mode.
    #[inline]
    pub fn mode(&self) -> ToolkitSignalMode {
        self.mode
    }

    /// Generate the next mono sample. Strictly zero heap allocations.
    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        match self.mode {
            ToolkitSignalMode::Off => 0.0,
            ToolkitSignalMode::SineTone { freq_hz } => {
                let s = (self.phase.sin() as f32) * self.amp;
                self.phase += TAU * freq_hz.max(1.0) / (self.sample_rate as f64);
                if self.phase >= TAU {
                    self.phase -= TAU;
                }
                s
            }
            ToolkitSignalMode::LogSineSweep {
                start_hz,
                end_hz,
                duration_secs,
            } => {
                let f0 = start_hz.max(10.0);
                let f1 = end_hz.max(f0 + 1.0);
                let dur = duration_secs.max(0.1);
                let total_samples = (dur * self.sample_rate as f64).round().max(1.0) as u64;
                let t = (self.sweep_sample as f64) / (self.sample_rate as f64);
                let ratio = f1 / f0;
                let inst_freq = f0 * ratio.powf((t / dur).clamp(0.0, 1.0));
                let s = (self.phase.sin() as f32) * self.amp;
                self.phase += TAU * inst_freq / (self.sample_rate as f64);
                if self.phase >= TAU {
                    self.phase -= TAU;
                }
                self.sweep_sample = (self.sweep_sample + 1) % total_samples;
                s
            }
            ToolkitSignalMode::PinkNoise => {
                let white = self.next_white_noise();
                // Paul Kellet's economical 7-state pink noise filter (~+/-0.05 dB 20Hz-20kHz).
                self.pink_b[0] = 0.99886 * self.pink_b[0] + white * 0.0555179;
                self.pink_b[1] = 0.99332 * self.pink_b[1] + white * 0.0750759;
                self.pink_b[2] = 0.96900 * self.pink_b[2] + white * 0.153_852;
                self.pink_b[3] = 0.86650 * self.pink_b[3] + white * 0.3104856;
                self.pink_b[4] = 0.55000 * self.pink_b[4] + white * 0.5329522;
                self.pink_b[5] = -0.7616 * self.pink_b[5] - white * 0.0168980;
                let pink = self.pink_b[0]
                    + self.pink_b[1]
                    + self.pink_b[2]
                    + self.pink_b[3]
                    + self.pink_b[4]
                    + self.pink_b[5]
                    + self.pink_b[6]
                    + white * 0.5362;
                self.pink_b[6] = white * 0.115926;
                (pink * 0.11 * self.amp).clamp(-1.0, 1.0)
            }
            ToolkitSignalMode::SmpteLtc { .. } => self.ltc.next_sample(),
        }
    }

    #[inline]
    fn next_white_noise(&mut self) -> f32 {
        // SplitMix64 deterministic zero-alloc PRNG.
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let unit = ((z >> 40) as f32) / ((1u32 << 24) as f32);
        unit * 2.0 - 1.0
    }
}

/// Action classes checked against [`GuestModeGuard`] (`docs/PLAYBACK_AND_TOOLKIT.md` §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CartAction {
    /// Allowed even when Guest Mode is locked (2nd operator / A2 rolling transport).
    TransportRollStop,
    /// Allowed in Guest Mode (headphone solo/monitor).
    HeadphoneMonitor,
    /// Allowed in Guest Mode (adding take notes / flagging).
    TakeNotes,
    /// Blocked in Guest Mode (routing, sample rate, storage drives, format, snapshot overwrite).
    ModifyConfiguration,
}

/// PIN-Locked Guest Mode guard preventing accidental config edits by 2nd operators/A2s while
/// permitting live transport rolling (`docs/PLAYBACK_AND_TOOLKIT.md` §4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestModeGuard {
    locked: bool,
    pin: String,
}

impl GuestModeGuard {
    /// Create a new unlocked Guest Mode guard with the given numeric PIN (`>= 4` chars).
    pub fn new(pin: impl Into<String>) -> Result<Self> {
        let pin = pin.into();
        if pin.len() < 4 {
            return Err(PlaybackError::InvalidConfig(
                "guest mode PIN must be at least 4 characters",
            ));
        }
        Ok(Self { locked: false, pin })
    }

    /// Engage Guest Mode lock.
    pub fn lock(&mut self) {
        self.locked = true;
    }

    /// Attempt to unlock Guest Mode using `candidate_pin`.
    pub fn unlock(&mut self, candidate_pin: &str) -> bool {
        if constant_time_eq(self.pin.as_bytes(), candidate_pin.as_bytes()) {
            self.locked = false;
            true
        } else {
            false
        }
    }

    /// Returns `true` when Guest Mode is currently locked.
    #[inline]
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// Check whether `action` is permitted under the current lock state.
    #[inline]
    pub fn is_action_allowed(&self, action: CartAction) -> bool {
        if !self.locked {
            return true;
        }
        !matches!(action, CartAction::ModifyConfiguration)
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

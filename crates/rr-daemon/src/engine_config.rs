//! Configuration and RT-safe audio callback for [`crate::DaemonEngine`].

use std::path::PathBuf;

use rr_bwf::SampleFormat;
use rr_core::{AudioCallback, AudioRingProducer, MeterBank};
use rr_diagnostics::JitterProbe;
use rr_storage::{AutoSplitMode, DriveFaultInjection, DEFAULT_QUEUE_BYTES};
use rr_timecode::FrameRate;

/// Configuration for running a headless or live [`crate::DaemonEngine`] session.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub session_id: String,
    pub project: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub channels: usize,
    pub sample_rate: u32,
    pub sample_format: SampleFormat,
    pub buffer_frames: usize,
    pub pre_roll_secs: u32,
    pub frame_rate: FrameRate,
    pub primary_root: PathBuf,
    pub backup_root: Option<PathBuf>,
    pub queue_capacity_bytes: usize,
    pub auto_split: AutoSplitMode,
    pub flush_interval_secs: u64,
    pub primary_fault: DriveFaultInjection,
    pub backup_fault: DriveFaultInjection,
}

impl EngineConfig {
    /// Film-standard 64-channel 48 kHz 24-bit cart configuration.
    pub fn default_64ch(primary_root: PathBuf, backup_root: Option<PathBuf>) -> Self {
        Self {
            session_id: "default".into(),
            project: "ResonateSession".into(),
            roll: "S001".into(),
            scene: "1".into(),
            take: 1,
            channels: 64,
            sample_rate: 48_000,
            sample_format: SampleFormat::Pcm24,
            buffer_frames: 256,
            pre_roll_secs: 3,
            frame_rate: FrameRate::Fps23_976,
            primary_root,
            backup_root,
            queue_capacity_bytes: DEFAULT_QUEUE_BYTES,
            auto_split: AutoSplitMode::Off,
            flush_interval_secs: 5,
            primary_fault: DriveFaultInjection::None,
            backup_fault: DriveFaultInjection::None,
        }
    }
}

/// Zero-alloc, zero-lock RT audio callback pushing directly into `rtrb`, `MeterBank`,
/// and `JitterProbe` (`docs/AUDIO_PIPELINE.md` §3).
pub(crate) struct EngineRtCallback {
    pub ring: AudioRingProducer,
    pub meters: MeterBank,
    pub jitter: JitterProbe,
    pub use_wall_clock_jitter: bool,
    pub synthetic_ts_us: u64,
    pub period_us: u64,
}

impl AudioCallback for EngineRtCallback {
    fn process(&mut self, input: &[f32], _output: &mut [f32], frames: usize) {
        if self.use_wall_clock_jitter {
            let _ = self.jitter.on_callback_now();
        } else {
            self.synthetic_ts_us = self.synthetic_ts_us.saturating_add(self.period_us);
            let _ = self.jitter.on_callback_at_us(self.synthetic_ts_us);
        }
        self.meters.process_interleaved(input, frames);
        self.ring.push_interleaved(input);
    }
}

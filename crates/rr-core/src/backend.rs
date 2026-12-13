//! Unified audio backend, stream, and zero-alloc real-time callback abstractions.

use serde::{Deserialize, Serialize};

use crate::bitset::MAX_TRACKS;
use crate::error::{CoreError, Result};

/// Supported professional sample rates (`SPEC.md` §3.4).
pub const SUPPORTED_SAMPLE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// Returns `true` if `sample_rate` is a supported broadcast/production sample rate.
#[inline]
pub fn is_supported_sample_rate(sample_rate: u32) -> bool {
    SUPPORTED_SAMPLE_RATES.contains(&sample_rate)
}

/// Identifies the underlying audio driver family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendKind {
    /// Windows WASAPI (shared or exclusive mode).
    Wasapi,
    /// Windows ASIO (MIT-clean COM registry loader / dual-ASIO worker).
    Asio,
    /// Headless deterministic virtual test signal backend.
    Virtual,
}

/// Supported directions for an enumerated device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceDirection {
    Input,
    Output,
    Duplex,
}

/// Metadata describing an available audio device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub backend: BackendKind,
    pub direction: DeviceDirection,
    pub max_input_channels: u16,
    pub max_output_channels: u16,
    pub supported_sample_rates: Vec<u32>,
    pub default_sample_rate: u32,
    pub is_default: bool,
}

/// Configuration for opening an audio stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamConfig {
    pub device_id: String,
    pub sample_rate: u32,
    pub input_channels: usize,
    pub output_channels: usize,
    pub buffer_frames: usize,
    pub exclusive_mode: bool,
}

impl StreamConfig {
    /// Default 64-channel 48 kHz film cart stream configuration.
    pub fn default_cart(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            sample_rate: 48_000,
            input_channels: 64,
            output_channels: 2,
            buffer_frames: 256,
            exclusive_mode: false,
        }
    }

    /// Validate sample rate, channel counts, and buffer size.
    pub fn validate(&self) -> Result<()> {
        if !is_supported_sample_rate(self.sample_rate) {
            return Err(CoreError::UnsupportedSampleRate(self.sample_rate));
        }
        if self.input_channels == 0 || self.input_channels > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels: self.input_channels,
                max: MAX_TRACKS,
            });
        }
        if self.output_channels > MAX_TRACKS {
            return Err(CoreError::InvalidChannelCount {
                channels: self.output_channels,
                max: MAX_TRACKS,
            });
        }
        if self.buffer_frames == 0 || self.buffer_frames > 16_384 {
            return Err(CoreError::InvalidBufferFrames(self.buffer_frames));
        }
        Ok(())
    }

    /// Nominal callback period in microseconds.
    #[inline]
    pub fn period_us(&self) -> f64 {
        (self.buffer_frames as f64 / self.sample_rate as f64) * 1_000_000.0
    }
}

/// Q10 Sample-Rate Mismatch check (`docs/DECISIONS_Q1_Q30.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampleRateMismatch {
    pub project_hz: u32,
    pub interface_hz: u32,
}

/// Check whether an externally locked interface sample rate differs from project SR.
#[inline]
pub fn check_sample_rate_mismatch(
    project_hz: u32,
    interface_hz: u32,
) -> Option<SampleRateMismatch> {
    if project_hz != interface_hz {
        Some(SampleRateMismatch {
            project_hz,
            interface_hz,
        })
    } else {
        None
    }
}

/// Real-time audio callback contract (`docs/AUDIO_PIPELINE.md` §3).
///
/// Implementations MUST NOT allocate heap memory, acquire locks, perform I/O, or panic.
pub trait AudioCallback: Send {
    /// Process one interleaved audio block (`input.len() == frames * in_ch`,
    /// `output.len() == frames * out_ch`).
    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize);

    /// Optional notification invoked when the backend signals a driver error or reset request.
    fn on_backend_error(&mut self, _code: i32) {}
}

/// Active running or paused audio stream handle.
pub trait AudioStream: Send {
    /// Start audio streaming.
    fn start(&mut self) -> Result<()>;

    /// Stop audio streaming cleanly.
    fn stop(&mut self) -> Result<()>;

    /// Returns `true` if the stream is currently running.
    fn is_running(&self) -> bool;

    /// Total frames delivered by this stream so far.
    fn frames_processed(&self) -> u64;
}

/// Unified audio backend abstraction (`docs/AUDIO_PIPELINE.md` §4).
pub trait AudioBackend: Send {
    /// Human-readable backend name (e.g., `"WASAPI"`, `"ASIO"`, `"Virtual"`).
    fn name(&self) -> &'static str;

    /// Backend family identifier.
    fn kind(&self) -> BackendKind;

    /// Enumerate available input/output devices.
    fn enumerate_devices(&self) -> Result<Vec<DeviceInfo>>;

    /// Open a stream with the given configuration and real-time callback.
    fn open_stream(
        &self,
        config: &StreamConfig,
        callback: Box<dyn AudioCallback>,
    ) -> Result<Box<dyn AudioStream>>;

    /// Current input latency in frames.
    fn input_latency_frames(&self) -> u32;

    /// Current output latency in frames.
    fn output_latency_frames(&self) -> u32;

    /// Sample-accurate transport position, if supported by the backend.
    fn transport_position(&self) -> Option<u64>;
}

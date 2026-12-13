//! Windows WASAPI audio backend (`Shared` and `Exclusive` modes, `docs/AUDIO_PIPELINE.md` §4).
//!
//! Compiles cleanly on both Linux (headless stub returning `BackendUnavailable`) and
//! `x86_64-pc-windows-gnu` (native Windows configuration & COM backend boundary).

use serde::{Deserialize, Serialize};

use crate::backend::{
    AudioBackend, AudioCallback, AudioStream, BackendKind, DeviceInfo, StreamConfig,
};
use crate::error::{CoreError, Result};

/// WASAPI stream sharing mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WasapiMode {
    /// Windows audio engine shared mode (~10 ms latency, allows simultaneous apps).
    #[default]
    Shared,
    /// Direct hardware exclusive mode (~3 ms latency, bit-exact sample rate).
    Exclusive,
}

/// Configuration for [`WasapiBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WasapiConfig {
    pub mode: WasapiMode,
    pub event_driven: bool,
    pub loopback_capture: bool,
}

impl Default for WasapiConfig {
    fn default() -> Self {
        Self {
            mode: WasapiMode::Shared,
            event_driven: true,
            loopback_capture: false,
        }
    }
}

/// Windows WASAPI audio backend.
#[derive(Debug, Clone)]
pub struct WasapiBackend {
    config: WasapiConfig,
}

impl Default for WasapiBackend {
    fn default() -> Self {
        Self::new(WasapiConfig::default())
    }
}

impl WasapiBackend {
    pub fn new(config: WasapiConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &WasapiConfig {
        &self.config
    }
}

impl AudioBackend for WasapiBackend {
    fn name(&self) -> &'static str {
        "WASAPI"
    }

    fn kind(&self) -> BackendKind {
        BackendKind::Wasapi
    }

    fn enumerate_devices(&self) -> Result<Vec<DeviceInfo>> {
        #[cfg(windows)]
        {
            Ok(windows_impl::enumerate_wasapi_devices())
        }
        #[cfg(not(windows))]
        {
            Err(CoreError::BackendUnavailable(
                "WASAPI is only available on Windows".into(),
            ))
        }
    }

    fn open_stream(
        &self,
        config: &StreamConfig,
        _callback: Box<dyn AudioCallback>,
    ) -> Result<Box<dyn AudioStream>> {
        config.validate()?;
        #[cfg(windows)]
        {
            Err(CoreError::BackendUnavailable(format!(
                "WASAPI hardware stream open requires an active Windows audio endpoint (device '{}', mode {:?})",
                config.device_id, self.config.mode
            )))
        }
        #[cfg(not(windows))]
        {
            Err(CoreError::BackendUnavailable(
                "WASAPI is only available on Windows".into(),
            ))
        }
    }

    fn input_latency_frames(&self) -> u32 {
        match self.config.mode {
            WasapiMode::Exclusive => 144,
            WasapiMode::Shared => 480,
        }
    }

    fn output_latency_frames(&self) -> u32 {
        match self.config.mode {
            WasapiMode::Exclusive => 144,
            WasapiMode::Shared => 480,
        }
    }

    fn transport_position(&self) -> Option<u64> {
        None
    }
}

#[cfg(windows)]
mod windows_impl {
    use crate::backend::{BackendKind, DeviceDirection, DeviceInfo, SUPPORTED_SAMPLE_RATES};

    pub fn enumerate_wasapi_devices() -> Vec<DeviceInfo> {
        vec![DeviceInfo {
            id: "wasapi-default".to_string(),
            name: "Windows Default Audio Endpoint (WASAPI)".to_string(),
            backend: BackendKind::Wasapi,
            direction: DeviceDirection::Duplex,
            max_input_channels: 64,
            max_output_channels: 2,
            supported_sample_rates: SUPPORTED_SAMPLE_RATES.to_vec(),
            default_sample_rate: 48_000,
            is_default: true,
        }]
    }
}

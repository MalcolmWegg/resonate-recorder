//! `rr-core` — Zero-allocation real-time audio engine, 512-channel bitsets, WASAPI/ASIO/Virtual
//! backends, `rtrb` pre-roll ring buffer, 60fps metering, Dugan automixer, Mix-bus conditioning,
//! 3-mode Headphone Monitor Matrix with hard-blocked `PL` comms, Patchbay, ASRC, and Tone Gen.

pub mod asio;
pub mod asrc;
pub mod backend;
pub mod bitset;
pub mod dugan;
pub mod error;
pub mod metering;
pub mod mix_dsp;
pub mod monitor_matrix;
pub mod monitor_types;
pub mod patchbay;
pub mod ring_buffer;
pub mod tone_gen;
pub mod virtual_backend;
pub mod virtual_signal;
pub mod wasapi;

pub use asio::{
    AsioBackend, AsioDriverDescriptor, AsioDriverEvent, AsioSharedRingHeader, ASIO_SHM_MAGIC,
    ASIO_SHM_VERSION,
};
pub use asrc::{AsrcResampler, ClockSyncState};
pub use backend::{
    check_sample_rate_mismatch, is_supported_sample_rate, AudioBackend, AudioCallback, AudioStream,
    BackendKind, DeviceDirection, DeviceInfo, SampleRateMismatch, StreamConfig,
    SUPPORTED_SAMPLE_RATES,
};
pub use bitset::{AtomicChannelBitset, ChannelBitset, BITSET_WORDS, MAX_TRACKS};
pub use dugan::{DuganAutomixer, DuganMode, MAX_WEIGHT_DB, MIN_WEIGHT_DB};
pub use error::{CoreError, Result};
pub use metering::{
    broadcast_scale_norm, linear_to_dbfs, meter_zone, ChannelMeterSnapshot, MeterBank, MeterTap,
    MeterZone, CLIP_THRESHOLD_DBFS, REFERENCE_LEVEL_DBFS,
};
pub use mix_dsp::{
    ChannelConditioning, MixConditioningBank, MixSafetyLimiter, DEFAULT_HPF_HZ,
    DEFAULT_LIMITER_CEILING_DBFS, MAX_DELAY_MS,
};
pub use monitor_matrix::{
    CommsState, HeadphoneOutputMode, MonitorFrameOut, MonitorMatrix, MonitorSource, SoloMode,
    DIM_GAIN_LINEAR,
};
pub use patchbay::{
    AggregateDeviceSlot, ArmedLayout, ArmedTrackEntry, Patchbay, TrackColorGroup, TrackRole,
    TrackSlot,
};
pub use ring_buffer::{
    create_audio_ring, AudioRingConsumer, AudioRingProducer, PreRollConfig, RingStats,
    DEFAULT_PRE_ROLL_SECS, MAX_PRE_ROLL_SECS, MIN_PRE_ROLL_SECS,
};
pub use tone_gen::{
    dbfs_to_linear, ToneConfig, ToneGenerator, DEFAULT_TONE_DBFS, DEFAULT_TONE_FREQ_HZ,
};
pub use virtual_backend::{
    VirtualAudioBackend, VirtualBackendConfig, VirtualFaultMode, VirtualPacing, VirtualSignal,
};
pub use wasapi::{WasapiBackend, WasapiConfig, WasapiMode};

/// Return the canonical crate identifier.
pub fn crate_name() -> &'static str {
    "rr-core"
}

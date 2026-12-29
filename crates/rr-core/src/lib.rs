//! `rr-core`: the sums the app does on sound: Dugan automixer, polarity, low cut, delay and limiter
//! of the mix, test tone, and levels in dBFS. Devices, buffers and routing live in the app.

pub mod dugan;
pub mod error;
pub mod metering;
pub mod mix_dsp;
pub mod tone_gen;

/// The most channels the engine is made for.
pub const MAX_TRACKS: usize = 512;
/// DIM: 20 dB less.
pub const DIM_GAIN_LINEAR: f32 = 0.1;

pub use dugan::{DuganAutomixer, DuganMode, MAX_WEIGHT_DB, MIN_WEIGHT_DB};
pub use error::{CoreError, Result};
pub use metering::{linear_to_dbfs, CLIP_THRESHOLD_DBFS, FLOOR_DBFS};
pub use mix_dsp::{
    ChannelConditioning, MixConditioningBank, MixSafetyLimiter, DEFAULT_HPF_HZ,
    DEFAULT_LIMITER_CEILING_DBFS, MAX_DELAY_MS,
};
pub use tone_gen::{
    dbfs_to_linear, ToneConfig, ToneGenerator, DEFAULT_TONE_DBFS, DEFAULT_TONE_FREQ_HZ,
};

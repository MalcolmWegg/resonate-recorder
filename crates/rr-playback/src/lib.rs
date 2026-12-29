//! `rr-playback`: tempo detection for a loaded song, the check of a recorded take and the FFT spectrum analyzer.

pub mod bpm_analysis;
mod clip_scan;
mod drop_watch;
pub mod error;
mod low_watch;
mod polarity;
pub mod spectrum;
pub mod take_check;

pub use bpm_analysis::{detect_bpm, BpmEstimate, DEFAULT_BPM, MAX_BPM, MIN_BPM};
pub use error::{PlaybackError, Result};
pub use spectrum::{
    PeakFrequency, SpectrumAnalyzer, MAX_FFT_SIZE, MIN_FFT_SIZE, SPECTRUM_FLOOR_DBFS,
};
pub use take_check::{Found, TakeCheck, Trouble};

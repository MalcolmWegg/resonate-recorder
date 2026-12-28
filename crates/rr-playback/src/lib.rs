//! `rr-playback`: tempo detection for a loaded song and the FFT spectrum analyzer.

pub mod bpm_analysis;
pub mod error;
pub mod spectrum;

pub use bpm_analysis::{detect_bpm, BpmEstimate, DEFAULT_BPM, MAX_BPM, MIN_BPM};
pub use error::{PlaybackError, Result};
pub use spectrum::{
    PeakFrequency, SpectrumAnalyzer, MAX_FFT_SIZE, MIN_FFT_SIZE, SPECTRUM_FLOOR_DBFS,
};

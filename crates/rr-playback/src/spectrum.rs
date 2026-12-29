//! Real-Time Pure-Rust FFT Spectrum Analyzer & Waterfall Spectrogram
//! (`docs/PLAYBACK_AND_TOOLKIT.md`).
//!
//! Uses precomputed Hann window, bit-reversal permutation, and radix-2 twiddle tables so
//! `analyze_window()` performs **zero heap allocations**.

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};

/// Minimum allowed FFT window size.
pub const MIN_FFT_SIZE: usize = 64;
/// Maximum allowed FFT window size.
pub const MAX_FFT_SIZE: usize = 8192;
/// Floor magnitude in dBFS.
pub const SPECTRUM_FLOOR_DBFS: f32 = -120.0;

/// Single analyzed FFT bin with frequency and magnitude in dBFS.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PeakFrequency {
    pub bin: usize,
    pub freq_hz: f32,
    pub magnitude_dbfs: f32,
}

/// Zero-allocation (post-init) Radix-2 Cooley-Tukey FFT Spectrum Analyzer with peak hold and
/// rolling Waterfall Spectrogram history.
pub struct SpectrumAnalyzer {
    fft_size: usize,
    sample_rate: u32,
    window: Vec<f32>,
    window_norm: f32,
    bit_rev: Vec<usize>,
    twiddle_re: Vec<f32>,
    twiddle_im: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    magnitudes_dbfs: Vec<f32>,
    peak_hold_dbfs: Vec<f32>,
    peak_decay_db_per_frame: f32,
    waterfall_ring: Vec<f32>,
    waterfall_depth: usize,
    waterfall_head: usize,
    waterfall_filled: usize,
}

impl SpectrumAnalyzer {
    /// Allocate a Spectrum Analyzer + Waterfall Spectrogram ring (`fft_size` must be a power of
    /// two in `64..=8192`, e.g., `1024` or `2048`).
    pub fn new(fft_size: usize, sample_rate: u32, waterfall_depth: usize) -> Result<Self> {
        if sample_rate == 0 {
            return Err(PlaybackError::InvalidSampleRate(sample_rate));
        }
        if !fft_size.is_power_of_two() || !(MIN_FFT_SIZE..=MAX_FFT_SIZE).contains(&fft_size) {
            return Err(PlaybackError::InvalidFftSize(fft_size));
        }
        let bins = fft_size / 2 + 1;
        let bits = fft_size.trailing_zeros();

        let mut window = Vec::with_capacity(fft_size);
        let mut window_sum = 0.0f32;
        for i in 0..fft_size {
            let w = 0.5 * (1.0 - (TAU * (i as f32) / (fft_size as f32)).cos());
            window.push(w);
            window_sum += w;
        }
        // Coherent gain normalization so a 0 dBFS full-scale sine reads ~0.0 dBFS.
        let window_norm = if window_sum > 0.0 {
            2.0 / window_sum
        } else {
            1.0
        };

        let mut bit_rev = Vec::with_capacity(fft_size);
        for i in 0..fft_size {
            let rev = i.reverse_bits() >> (usize::BITS - bits);
            bit_rev.push(rev);
        }

        let half = fft_size / 2;
        let mut twiddle_re = Vec::with_capacity(half);
        let mut twiddle_im = Vec::with_capacity(half);
        for k in 0..half {
            let angle = -TAU * (k as f32) / (fft_size as f32);
            twiddle_re.push(angle.cos());
            twiddle_im.push(angle.sin());
        }

        let depth = waterfall_depth.max(1);
        let waterfall_ring = vec![SPECTRUM_FLOOR_DBFS; depth.saturating_mul(bins)];

        Ok(Self {
            fft_size,
            sample_rate,
            window,
            window_norm,
            bit_rev,
            twiddle_re,
            twiddle_im,
            re: vec![0.0; fft_size],
            im: vec![0.0; fft_size],
            magnitudes_dbfs: vec![SPECTRUM_FLOOR_DBFS; bins],
            peak_hold_dbfs: vec![SPECTRUM_FLOOR_DBFS; bins],
            peak_decay_db_per_frame: 0.4,
            waterfall_ring,
            waterfall_depth: depth,
            waterfall_head: 0,
            waterfall_filled: 0,
        })
    }

    /// Configured FFT window size.
    #[inline]
    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    /// Number of unique real-FFT magnitude bins (`fft_size / 2 + 1`).
    #[inline]
    pub fn bin_count(&self) -> usize {
        self.magnitudes_dbfs.len()
    }

    /// Center frequency in Hz of bin `k`.
    #[inline]
    pub fn bin_frequency_hz(&self, bin: usize) -> f32 {
        (bin as f32) * (self.sample_rate as f32) / (self.fft_size as f32)
    }

    /// Configure peak-hold decay rate in dB per analyzed frame.
    #[inline]
    pub fn set_peak_decay_db(&mut self, db_per_frame: f32) {
        self.peak_decay_db_per_frame = db_per_frame.clamp(0.0, 20.0);
    }

    /// Reset peak-hold latches immediately.
    #[inline]
    pub fn clear_peaks(&mut self) {
        self.peak_hold_dbfs.fill(SPECTRUM_FLOOR_DBFS);
    }

    /// Analyze a mono sample slice (at least `fft_size` samples; zero-padded if shorter) into
    /// dBFS magnitudes, peak hold, and the Waterfall Spectrogram ring. Zero heap allocations.
    pub fn analyze_window(&mut self, samples: &[f32]) {
        let n = self.fft_size;
        for i in 0..n {
            let raw = samples.get(i).copied().unwrap_or(0.0);
            let s = if raw.is_finite() { raw } else { 0.0 };
            let rev = self.bit_rev[i];
            self.re[rev] = s * self.window[i];
            self.im[rev] = 0.0;
        }

        // Iterative in-place Cooley-Tukey Radix-2 DIT FFT.
        let mut size = 2usize;
        while size <= n {
            let half = size / 2;
            let stride = n / size;
            let mut start = 0usize;
            while start < n {
                for j in 0..half {
                    let tw_idx = j * stride;
                    let wr = self.twiddle_re[tw_idx];
                    let wi = self.twiddle_im[tw_idx];
                    let a = start + j;
                    let b = a + half;
                    let tr = wr * self.re[b] - wi * self.im[b];
                    let ti = wr * self.im[b] + wi * self.re[b];
                    let ur = self.re[a];
                    let ui = self.im[a];
                    self.re[a] = ur + tr;
                    self.im[a] = ui + ti;
                    self.re[b] = ur - tr;
                    self.im[b] = ui - ti;
                }
                start += size;
            }
            size <<= 1;
        }

        let bins = self.magnitudes_dbfs.len();
        let norm = self.window_norm;
        let decay = self.peak_decay_db_per_frame;
        let norm_sq = norm * norm;
        let edge_norm_sq = norm_sq * 0.25;
        for k in 0..bins {
            let scale_sq = if k == 0 || k == bins - 1 {
                edge_norm_sq
            } else {
                norm_sq
            };
            let power = (self.re[k] * self.re[k] + self.im[k] * self.im[k]) * scale_sq;
            let db = if !power.is_finite() || power <= 1e-12 {
                SPECTRUM_FLOOR_DBFS
            } else {
                (10.0 * power.log10()).clamp(SPECTRUM_FLOOR_DBFS, 0.0)
            };
            self.magnitudes_dbfs[k] = db;
            let decayed = (self.peak_hold_dbfs[k] - decay).max(SPECTRUM_FLOOR_DBFS);
            self.peak_hold_dbfs[k] = decayed.max(db);
        }

        // Push row into contiguous pre-allocated Waterfall Spectrogram ring buffer.
        let start = self.waterfall_head * bins;
        if let Some(row) = self.waterfall_ring.get_mut(start..start + bins) {
            row.copy_from_slice(&self.magnitudes_dbfs);
        }
        self.waterfall_head = (self.waterfall_head + 1) % self.waterfall_depth;
        self.waterfall_filled = (self.waterfall_filled + 1).min(self.waterfall_depth);
    }

    /// Borrow latest magnitude spectrum in dBFS (`0..=fft_size/2`).
    #[inline]
    pub fn magnitudes_dbfs(&self) -> &[f32] {
        &self.magnitudes_dbfs
    }

    /// Borrow current peak-hold spectrum in dBFS.
    #[inline]
    pub fn peak_hold_dbfs(&self) -> &[f32] {
        &self.peak_hold_dbfs
    }

    /// Find the dominant non-DC peak frequency (ideal for spotting 60 Hz hum / RF whine).
    pub fn dominant_frequency(&self) -> PeakFrequency {
        let mut best_bin = 1usize.min(self.magnitudes_dbfs.len().saturating_sub(1));
        let mut best_db = SPECTRUM_FLOOR_DBFS;
        for (k, &db) in self.magnitudes_dbfs.iter().enumerate().skip(1) {
            if db > best_db {
                best_db = db;
                best_bin = k;
            }
        }
        PeakFrequency {
            bin: best_bin,
            freq_hz: self.bin_frequency_hz(best_bin),
            magnitude_dbfs: best_db,
        }
    }

    /// Number of populated waterfall frames (`<= waterfall_depth`).
    #[inline]
    pub fn waterfall_len(&self) -> usize {
        self.waterfall_filled
    }

    /// Retrieve waterfall frame by chronological age (`0` = newest, `waterfall_len()-1` = oldest).
    pub fn waterfall_row(&self, age: usize) -> Option<&[f32]> {
        if age >= self.waterfall_filled || self.waterfall_depth == 0 {
            return None;
        }
        let bins = self.magnitudes_dbfs.len();
        let idx = (self.waterfall_head + self.waterfall_depth - 1 - age) % self.waterfall_depth;
        let start = idx * bins;
        self.waterfall_ring.get(start..start + bins)
    }
}

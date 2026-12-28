//! Offline Auto-BPM tempo and downbeat phase detection
//! (`docs/PLAYBACK_AND_TOOLKIT.md`). Never runs on the RT audio thread.

use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};

/// Minimum allowed tempo (BPM).
pub const MIN_BPM: f64 = 40.0;
/// Maximum allowed tempo (BPM).
pub const MAX_BPM: f64 = 240.0;
/// The tempo in an answer that found none (BPM).
pub const DEFAULT_BPM: f64 = 120.0;

/// Result of offline Auto-BPM & downbeat phase analysis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BpmEstimate {
    pub bpm: f64,
    pub downbeat_offset_secs: f64,
    pub confidence: f32,
}

/// Mean positive RMS rise per hop relative to mean RMS below which there is no beat to track.
const MIN_ONSET_STRENGTH: f64 = 0.02;

/// Automatically detect tempo (BPM) and downbeat phase from an interleaved audio buffer.
pub fn detect_bpm(interleaved: &[f32], channels: usize, sample_rate: u32) -> Result<BpmEstimate> {
    if sample_rate == 0 {
        return Err(PlaybackError::InvalidSampleRate(sample_rate));
    }
    if channels == 0 {
        return Err(PlaybackError::InvalidChannelCount(channels));
    }
    let total_frames = interleaved.len() / channels;
    let hop = ((sample_rate as usize) / 100).max(1); // 10 ms analysis hop
    let num_hops = total_frames / hop;
    if num_hops < 20 {
        return Ok(BpmEstimate {
            bpm: DEFAULT_BPM,
            downbeat_offset_secs: 0.0,
            confidence: 0.0,
        });
    }

    let mut env = vec![0.0f64; num_hops];
    for (h, slot) in env.iter_mut().enumerate() {
        let start = h * hop;
        *slot = mono_rms_slice(interleaved, channels, start, start + hop);
    }

    let mut flux = vec![0.0f64; num_hops];
    for i in 1..num_hops {
        flux[i] = (env[i] - env[i - 1]).max(0.0);
    }

    let hop_rate = sample_rate as f64 / hop as f64;
    let min_lag = ((hop_rate * 60.0 / 200.0).floor() as usize).max(1);
    let max_lag = ((hop_rate * 60.0 / 60.0).ceil() as usize).min(num_hops / 2);
    if min_lag >= max_lag {
        return Ok(BpmEstimate {
            bpm: DEFAULT_BPM,
            downbeat_offset_secs: 0.0,
            confidence: 0.0,
        });
    }

    // A steady tone / drone has no onsets: its tiny frame-to-frame RMS ripple autocorrelates
    // "perfectly" and used to come out as a confident (fake) tempo.
    let mean_env = env.iter().sum::<f64>() / num_hops as f64;
    let mean_flux = flux.iter().sum::<f64>() / num_hops as f64;
    let zero_lag: f64 = flux.iter().map(|&v| v * v).sum();
    if zero_lag <= 1e-12 || mean_env <= 1e-9 || mean_flux / mean_env < MIN_ONSET_STRENGTH {
        return Ok(BpmEstimate {
            bpm: DEFAULT_BPM,
            downbeat_offset_secs: 0.0,
            confidence: 0.0,
        });
    }

    let mut best_lag = min_lag;
    let mut best_score = -1.0f64;
    let mut best_raw_corr = 0.0f64;
    for lag in min_lag..=max_lag {
        let mut corr = 0.0f64;
        for i in 0..(num_hops - lag) {
            corr += flux[i] * flux[i + lag];
        }
        let norm = corr / zero_lag;
        let cand_bpm = 60.0 * hop_rate / (lag as f64);
        let octave_prior = if (80.0..=160.0).contains(&cand_bpm) {
            1.08
        } else {
            1.0
        };
        let score = norm * octave_prior;
        if score > best_score {
            best_score = score;
            best_lag = lag;
            best_raw_corr = norm;
        }
    }

    let bpm = (60.0 * hop_rate / (best_lag as f64)).clamp(MIN_BPM, MAX_BPM);
    let mut best_phase = 0usize;
    let mut best_phase_sum = -1.0f64;
    for phase in 0..best_lag {
        let mut sum = 0.0f64;
        let mut idx = phase;
        while idx < num_hops {
            sum += flux[idx];
            idx += best_lag;
        }
        if sum > best_phase_sum {
            best_phase_sum = sum;
            best_phase = phase;
        }
    }

    Ok(BpmEstimate {
        bpm,
        downbeat_offset_secs: (best_phase as f64) / hop_rate,
        confidence: (best_raw_corr.clamp(0.0, 1.0)) as f32,
    })
}

fn mono_rms_slice(
    interleaved: &[f32],
    channels: usize,
    start_frame: usize,
    end_frame: usize,
) -> f64 {
    let len = end_frame.saturating_sub(start_frame);
    if len == 0 || channels == 0 {
        return 0.0;
    }
    let inv_ch = 1.0 / (channels as f64);
    let mut sum_sq = 0.0f64;
    for f in start_frame..end_frame {
        let base = f * channels;
        let mut mono = 0.0f64;
        for ch in 0..channels {
            mono += interleaved.get(base + ch).copied().unwrap_or(0.0) as f64;
        }
        mono *= inv_ch;
        sum_sq += mono * mono;
    }
    (sum_sq / len as f64).sqrt()
}

//! Offline Auto-BPM tempo/downbeat phase detection and automatic song-structure marker
//! suggestions (`docs/PLAYBACK_AND_TOOLKIT.md` §5). Never runs on the RT audio thread.

use serde::{Deserialize, Serialize};

use crate::bpm::{BeatGrid, DEFAULT_BPM, MAX_BPM, MIN_BPM};
use crate::error::{PlaybackError, Result};
use crate::markers::CueMarker;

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

/// Automatically suggest song-structure markers (`Intro`, `Verse`, `Chorus`, `Bridge`, etc.)
/// snapped to [`BeatGrid`] bar boundaries based on bar-level RMS energy shifts.
pub fn detect_song_sections(
    interleaved: &[f32],
    channels: usize,
    grid: &BeatGrid,
) -> Vec<CueMarker> {
    if channels == 0 || interleaved.is_empty() {
        return Vec::new();
    }
    let total_frames = interleaved.len() / channels;
    let bar_frames = grid.frames_per_bar().max(1.0);
    let offset = grid.downbeat_offset_frames();
    let num_bars = (((total_frames as f64 - offset).max(0.0)) / bar_frames).floor() as usize;
    if num_bars == 0 {
        return Vec::new();
    }

    let mut bar_rms = Vec::with_capacity(num_bars);
    for b in 0..num_bars {
        let f0 = (offset + (b as f64) * bar_frames).round() as usize;
        let f1 = ((offset + ((b + 1) as f64) * bar_frames).round() as usize).min(total_frames);
        bar_rms.push(mono_rms_slice(interleaved, channels, f0, f1));
    }

    let mut markers = vec![CueMarker {
        id: "auto-sec-1".to_string(),
        name: "Intro".to_string(),
        frame: grid.frame_for_bar_beat(1, 1),
        color: "#38BDF8".to_string(),
        hotkey: None,
        auto_detected: true,
    }];

    let mean_rms = bar_rms.iter().sum::<f64>() / (bar_rms.len() as f64);
    let labels = ["Verse", "Chorus", "Bridge", "Chorus 2", "Outro"];
    let mut label_idx = 0usize;
    let mut last_section_bar = 0usize;

    for b in 2..num_bars {
        if b - last_section_bar < 2 {
            continue;
        }
        let prev = bar_rms[b - 1].max(1e-6);
        let curr = bar_rms[b];
        let rel_change = (curr - prev).abs() / prev.max(mean_rms * 0.25);
        if rel_change >= 0.45 {
            let name = if label_idx < labels.len() {
                labels[label_idx].to_string()
            } else {
                format!("Section {}", label_idx + 2)
            };
            label_idx += 1;
            last_section_bar = b;
            markers.push(CueMarker {
                id: format!("auto-sec-{}", markers.len() + 1),
                name,
                frame: grid.frame_for_bar_beat((b + 1) as u32, 1),
                color: "#F59E0B".to_string(),
                hotkey: None,
                auto_detected: true,
            });
        }
    }

    markers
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

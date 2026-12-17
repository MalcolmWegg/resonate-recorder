//! Real-Time Mix Guardian (On-Set Audio QC Radar — `SIGNATURE_FEATURES.md` §2).
//!
//! Strictly non-RT DSP observer analyzing ring-tap audio buffers from armed Mix & ISO
//! channels without touching the audio callback thread. Detects:
//! - **RF / Wireless Dropouts & Squelch Hits** (abrupt mid-speech collapse to digital silence
//!   or extreme impulsive squelch burst)
//! - **Wind Rumble (~25 Hz)** and **60 Hz / 120 Hz HVAC Hum Spikes** (narrowband Goertzel ratios)
//! - **Boom-vs-Lav Phase Cancellation (`Ø PHASE`)** (normalized cross-correlation & comb lag)

use crate::mix_guardian_dsp::{block_stats, goertzel_power, linear_to_dbfs, min_cross_correlation};
use serde::{Deserialize, Serialize};

/// Category of on-set audio anomaly flagged by Mix Guardian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QcIssueKind {
    RfDropout,
    RfSquelchHit,
    WindRumble,
    Hum60Hz,
    Hum120Hz,
    PhaseCancellation,
}

impl QcIssueKind {
    /// Short broadcast badge label for track strips and take rows.
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::RfDropout | Self::RfSquelchHit => "RF HIT",
            Self::WindRumble => "WIND",
            Self::Hum60Hz => "60Hz HUM",
            Self::Hum120Hz => "120Hz HUM",
            Self::PhaseCancellation => "Ø PHASE",
        }
    }
}

/// Alert severity for a Mix Guardian QC marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QcSeverity {
    Warn,
    Critical,
}

/// Non-destructive QC marker attached to the active take log with exact TC & channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QcMarker {
    pub id: String,
    pub timecode: String,
    pub offset_sec: f64,
    pub channel_index: usize,
    pub channel_name: String,
    pub kind: QcIssueKind,
    pub severity: QcSeverity,
    pub detail: String,
}

/// Configuration for `MixGuardianAnalyzer`.
#[derive(Debug, Clone)]
pub struct MixGuardianConfig {
    pub sample_rate: u32,
    pub channel_count: usize,
    pub channel_names: Vec<String>,
    /// Boom channel indices monitored against Lav channels for phase cancellation.
    pub boom_channels: Vec<usize>,
    /// Lav channel indices monitored for RF hits and Boom-vs-Lav phase cancellation.
    pub lav_channels: Vec<usize>,
    /// Cooldown seconds between repeated identical markers on the same channel.
    pub cooldown_secs: f64,
}

impl MixGuardianConfig {
    pub fn new(sample_rate: u32, channel_names: Vec<String>) -> Self {
        let channel_count = channel_names.len();
        Self {
            sample_rate: sample_rate.max(8_000),
            channel_count,
            channel_names,
            boom_channels: Vec::new(),
            lav_channels: Vec::new(),
            cooldown_secs: 2.0,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ChannelState {
    prev_rms_dbfs: f32,
    last_rf_sec: f64,
    last_wind_sec: f64,
    last_hum60_sec: f64,
    last_hum120_sec: f64,
    last_phase_sec: f64,
}

/// Non-RT DSP observer analyzing ring-tap audio blocks for on-set QC issues.
pub struct MixGuardianAnalyzer {
    cfg: MixGuardianConfig,
    ch_state: Vec<ChannelState>,
    scratch_mono: Vec<f32>,
    scratch_boom: Vec<f32>,
    scratch_lav: Vec<f32>,
    marker_seq: u64,
}

impl MixGuardianAnalyzer {
    /// Pre-allocate analysis scratch buffers so `analyze_block` performs zero audio-path heap churn.
    pub fn new(cfg: MixGuardianConfig, max_block_frames: usize) -> Self {
        let cap = max_block_frames.max(256);
        let ch_count = cfg.channel_count;
        Self {
            cfg,
            ch_state: vec![
                ChannelState {
                    prev_rms_dbfs: -96.0,
                    last_rf_sec: -100.0,
                    last_wind_sec: -100.0,
                    last_hum60_sec: -100.0,
                    last_hum120_sec: -100.0,
                    last_phase_sec: -100.0,
                };
                ch_count
            ],
            scratch_mono: vec![0.0; cap],
            scratch_boom: vec![0.0; cap],
            scratch_lav: vec![0.0; cap],
            marker_seq: 0,
        }
    }

    /// Analyze one interleaved `f32` ring-tap block and append any newly triggered QC markers to `out`.
    pub fn analyze_block(
        &mut self,
        interleaved: &[f32],
        offset_sec: f64,
        timecode: &str,
        out: &mut Vec<QcMarker>,
    ) {
        let ch_count = self.cfg.channel_count;
        if ch_count == 0 || interleaved.len() < ch_count {
            return;
        }
        let frames = (interleaved.len() / ch_count).min(self.scratch_mono.len());
        if frames < 64 {
            return;
        }
        let sr = self.cfg.sample_rate as f32;

        for ch in 0..ch_count {
            for f in 0..frames {
                self.scratch_mono[f] = interleaved[f * ch_count + ch];
            }
            let (rms, peak, zcr, p25, p60, p120, p1000) = {
                let buf = &self.scratch_mono[..frames];
                let (rms, peak, zcr) = block_stats(buf);
                let p25 = goertzel_power(buf, sr, 25.0);
                let p60 = goertzel_power(buf, sr, 60.0);
                let p120 = goertzel_power(buf, sr, 120.0);
                let p1000 = goertzel_power(buf, sr, 1000.0);
                (rms, peak, zcr, p25, p60, p120, p1000)
            };
            let rms_db = linear_to_dbfs(rms);
            let peak_db = linear_to_dbfs(peak);
            let crest_db = peak_db - rms_db;

            // 1. RF / Wireless Dropout & Squelch Hit detection.
            let prev_db = self.ch_state[ch].prev_rms_dbfs;
            let is_lav = self.cfg.lav_channels.is_empty() || self.cfg.lav_channels.contains(&ch);
            if is_lav && offset_sec - self.ch_state[ch].last_rf_sec >= self.cfg.cooldown_secs {
                if prev_db > -36.0 && rms_db < -72.0 {
                    self.ch_state[ch].last_rf_sec = offset_sec;
                    self.push_marker(
                        out,
                        timecode,
                        offset_sec,
                        ch,
                        QcIssueKind::RfDropout,
                        QcSeverity::Critical,
                        format!("RF dropout ({prev_db:.1} -> {rms_db:.1} dBFS)"),
                    );
                } else if crest_db > 17.5 && peak_db > -3.0 && zcr > 0.25 {
                    self.ch_state[ch].last_rf_sec = offset_sec;
                    self.push_marker(
                        out,
                        timecode,
                        offset_sec,
                        ch,
                        QcIssueKind::RfSquelchHit,
                        QcSeverity::Critical,
                        format!(
                            "RF squelch burst (peak {peak_db:.1} dBFS, crest {crest_db:.1} dB)"
                        ),
                    );
                }
            }
            self.ch_state[ch].prev_rms_dbfs = rms_db;

            if rms_db < -58.0 {
                continue;
            }

            // 2. Narrowband Goertzel checks: 25 Hz Wind Rumble, 60 Hz & 120 Hz HVAC Hum.
            let total_power = (rms * rms).max(1e-12);

            if p25 / total_power > 0.42
                && p25 > p1000 * 4.0
                && offset_sec - self.ch_state[ch].last_wind_sec >= self.cfg.cooldown_secs
            {
                self.ch_state[ch].last_wind_sec = offset_sec;
                self.push_marker(
                    out,
                    timecode,
                    offset_sec,
                    ch,
                    QcIssueKind::WindRumble,
                    QcSeverity::Warn,
                    format!(
                        "Low-frequency wind rumble (~25 Hz, {:.0}% energy)",
                        (p25 / total_power * 100.0).min(100.0)
                    ),
                );
            } else if p60 / total_power > 0.38
                && p60 > p1000 * 4.0
                && offset_sec - self.ch_state[ch].last_hum60_sec >= self.cfg.cooldown_secs
            {
                self.ch_state[ch].last_hum60_sec = offset_sec;
                self.push_marker(
                    out,
                    timecode,
                    offset_sec,
                    ch,
                    QcIssueKind::Hum60Hz,
                    QcSeverity::Warn,
                    format!("60 Hz HVAC/mains hum ({rms_db:.1} dBFS)"),
                );
            } else if p120 / total_power > 0.38
                && p120 > p1000 * 4.0
                && offset_sec - self.ch_state[ch].last_hum120_sec >= self.cfg.cooldown_secs
            {
                self.ch_state[ch].last_hum120_sec = offset_sec;
                self.push_marker(
                    out,
                    timecode,
                    offset_sec,
                    ch,
                    QcIssueKind::Hum120Hz,
                    QcSeverity::Warn,
                    format!("120 Hz HVAC/ballast hum ({rms_db:.1} dBFS)"),
                );
            }
        }

        // 3. Boom-vs-Lav Phase Cancellation (`Ø PHASE`) check.
        self.check_boom_lav_phase(interleaved, frames, offset_sec, timecode, out);
    }

    fn check_boom_lav_phase(
        &mut self,
        interleaved: &[f32],
        frames: usize,
        offset_sec: f64,
        timecode: &str,
        out: &mut Vec<QcMarker>,
    ) {
        let ch_count = self.cfg.channel_count;
        let max_lag = ((self.cfg.sample_rate as usize * 3) / 1000).min(frames / 4);
        let boom_len = self.cfg.boom_channels.len();
        let lav_len = self.cfg.lav_channels.len();

        for b_idx in 0..boom_len {
            let boom_ch = self.cfg.boom_channels[b_idx];
            if boom_ch >= ch_count {
                continue;
            }
            for f in 0..frames {
                self.scratch_boom[f] = interleaved[f * ch_count + boom_ch];
            }
            let boom_rms = block_stats(&self.scratch_boom[..frames]).0;
            if linear_to_dbfs(boom_rms) < -42.0 {
                continue;
            }
            for l_idx in 0..lav_len {
                let lav_ch = self.cfg.lav_channels[l_idx];
                if lav_ch >= ch_count || lav_ch == boom_ch {
                    continue;
                }
                if offset_sec - self.ch_state[lav_ch].last_phase_sec < self.cfg.cooldown_secs {
                    continue;
                }
                for f in 0..frames {
                    self.scratch_lav[f] = interleaved[f * ch_count + lav_ch];
                }
                let lav_rms = block_stats(&self.scratch_lav[..frames]).0;
                if linear_to_dbfs(lav_rms) < -42.0 {
                    continue;
                }
                let (min_corr, best_lag) = min_cross_correlation(
                    &self.scratch_boom[..frames],
                    &self.scratch_lav[..frames],
                    max_lag,
                );
                if min_corr <= -0.55 {
                    self.ch_state[lav_ch].last_phase_sec = offset_sec;
                    let boom_name = self.channel_label(boom_ch);
                    let lav_name = self.channel_label(lav_ch);
                    let lag_ms = (best_lag as f32 / self.cfg.sample_rate as f32) * 1000.0;
                    self.push_marker(
                        out,
                        timecode,
                        offset_sec,
                        lav_ch,
                        QcIssueKind::PhaseCancellation,
                        QcSeverity::Warn,
                        format!(
                            "Ø PHASE {boom_name} vs {lav_name} (r={min_corr:.2} @ {lag_ms:+.2}ms)"
                        ),
                    );
                }
            }
        }
    }

    fn channel_label(&self, ch: usize) -> String {
        self.cfg
            .channel_names
            .get(ch)
            .cloned()
            .unwrap_or_else(|| format!("CH {:02}", ch + 1))
    }

    #[allow(clippy::too_many_arguments)]
    fn push_marker(
        &mut self,
        out: &mut Vec<QcMarker>,
        timecode: &str,
        offset_sec: f64,
        ch: usize,
        kind: QcIssueKind,
        severity: QcSeverity,
        detail: String,
    ) {
        self.marker_seq += 1;
        out.push(QcMarker {
            id: format!("qc-{:05}", self.marker_seq),
            timecode: timecode.to_owned(),
            offset_sec,
            channel_index: ch,
            channel_name: self.channel_label(ch),
            kind,
            severity,
            detail,
        });
    }
}

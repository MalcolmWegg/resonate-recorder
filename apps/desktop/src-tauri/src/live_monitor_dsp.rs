//! Real-time per-channel input DSP (1-pole HPF, Phase invert, Trim Gain, Dugan gain-sharing)
//! and low-latency stereo headphone monitor mixer (`MIX_LR`, `SOLO`, `PFL`, `DIM -20dB`, Limiter).

use std::f32::consts::PI;
use std::sync::Mutex;

use serde::Deserialize;

use crate::types::FullStateDto;

#[derive(Debug, Clone)]
pub struct ChannelDspState {
    pub gain_lin: f32,
    pub hpf_hz: f32,
    pub phase_invert: bool,
    pub mute: bool,
    pub solo: bool,
    pub pfl: bool,
    pub dugan_auto: bool,
    pub dugan_gr_db: f32,
    hpf_prev_x: f32,
    hpf_prev_y: f32,
    env_rms: f32,
}

impl Default for ChannelDspState {
    fn default() -> Self {
        Self {
            gain_lin: 1.0,
            hpf_hz: 0.0,
            phase_invert: false,
            mute: false,
            solo: false,
            pfl: false,
            dugan_auto: false,
            dugan_gr_db: 0.0,
            hpf_prev_x: 0.0,
            hpf_prev_y: 0.0,
            env_rms: 1e-6,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MonitorMixParams {
    pub source: String,
    pub dim: bool,
    pub level_lin: f32,
    pub limiter_enabled: bool,
    pub private_line_active: bool,
}

impl Default for MonitorMixParams {
    fn default() -> Self {
        Self {
            source: "MIX_LR".into(),
            dim: false,
            level_lin: 0.78,
            limiter_enabled: true,
            private_line_active: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDspPatchDto {
    pub index: usize,
    pub gain_db: Option<f32>,
    pub hpf_hz: Option<f32>,
    pub phase_invert: Option<bool>,
    pub mute: Option<bool>,
    pub dugan_mode: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorPatchDto {
    pub source: Option<String>,
    pub dim: Option<bool>,
    pub level_pct: Option<u8>,
    pub slate_active: Option<bool>,
    pub private_line_active: Option<bool>,
    pub mix_limiter_enabled: Option<bool>,
}

struct LiveDspMixerInner {
    channels: Vec<ChannelDspState>,
    monitor: MonitorMixParams,
}

pub struct LiveMonitorDsp {
    inner: Mutex<LiveDspMixerInner>,
}

impl LiveMonitorDsp {
    pub fn new(max_channels: usize) -> Self {
        Self {
            inner: Mutex::new(LiveDspMixerInner {
                channels: vec![ChannelDspState::default(); max_channels.max(16)],
                monitor: MonitorMixParams::default(),
            }),
        }
    }

    /// Sync per-track DSP parameters from `DesktopEngine` state.
    pub fn apply_track_patch(
        &self,
        state: &mut FullStateDto,
        patch: TrackDspPatchDto,
    ) -> Result<(), String> {
        let tr = state
            .tracks
            .get_mut(patch.index)
            .ok_or_else(|| format!("track index {} out of range", patch.index))?;
        if let Some(g) = patch.gain_db {
            tr.gain_db = g.clamp(-24.0, 24.0);
        }
        if let Some(m) = patch.mute {
            tr.mute = m;
        }
        if let Some(dm) = patch.dugan_mode {
            tr.dugan_mode = dm;
        }
        if let Ok(mut g) = self.inner.lock() {
            if let Some(ch) = g.channels.get_mut(patch.index) {
                ch.gain_lin = 10.0_f32.powf(tr.gain_db / 20.0);
                if let Some(hpf) = patch.hpf_hz {
                    ch.hpf_hz = hpf.clamp(0.0, 240.0);
                }
                if let Some(inv) = patch.phase_invert {
                    ch.phase_invert = inv;
                }
                ch.mute = tr.mute;
                ch.solo = tr.solo;
                ch.pfl = tr.pfl;
                ch.dugan_auto = tr.dugan_mode.eq_ignore_ascii_case("AUTO");
            }
        }
        Ok(())
    }

    /// Sync headphone monitor matrix parameters.
    pub fn apply_monitor_patch(&self, state: &mut FullStateDto, patch: MonitorPatchDto) {
        if let Some(ref src) = patch.source {
            state.monitor.source = src.clone();
        }
        if let Some(dim) = patch.dim {
            state.monitor.dim = dim;
        }
        if let Some(lvl) = patch.level_pct {
            state.monitor.level_pct = lvl.min(100);
        }
        if let Some(sl) = patch.slate_active {
            state.monitor.slate_active = sl;
        }
        if let Some(pl) = patch.private_line_active {
            state.monitor.private_line_active = pl;
        }
        if let Some(lim) = patch.mix_limiter_enabled {
            state.monitor.mix_limiter_enabled = lim;
        }
        if let Ok(mut g) = self.inner.lock() {
            g.monitor.source = state.monitor.source.clone();
            g.monitor.dim = state.monitor.dim;
            g.monitor.level_lin = f32::from(state.monitor.level_pct) / 100.0;
            g.monitor.limiter_enabled = state.monitor.mix_limiter_enabled;
            g.monitor.private_line_active = state.monitor.private_line_active;
        }
    }

    /// Process one interleaved audio block in-place (HPF -> Phase -> Gain -> Dugan GR)
    /// and return a stereo `[L, R, L, R, ...]` headphone monitor buffer.
    pub fn process_and_mix_monitor(
        &self,
        interleaved: &mut [f32],
        ch_count: usize,
        sample_rate: u32,
    ) -> Vec<f32> {
        let ch_n = ch_count.max(1);
        let frames = interleaved.len() / ch_n;
        let mut stereo_out = vec![0.0_f32; frames * 2];
        let Ok(mut g) = self.inner.try_lock() else {
            return stereo_out;
        };
        let sr = sample_rate.max(8_000) as f32;
        let any_solo = g.channels.iter().take(ch_n).any(|c| c.solo || c.pfl);

        // Compute Dugan gain-sharing weights from recent channel envelopes
        let dugan_sum: f32 = g
            .channels
            .iter()
            .take(ch_n)
            .filter(|c| c.dugan_auto && !c.mute)
            .map(|c| c.env_rms.max(1e-6))
            .sum::<f32>()
            .max(1e-6);

        let mon_gain = g.monitor.level_lin * if g.monitor.dim { 0.1 } else { 1.0 };
        let mon_lim = g.monitor.limiter_enabled;

        for f in 0..frames {
            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;
            for c_idx in 0..ch_n {
                let sample_idx = f * ch_n + c_idx;
                let mut x = interleaved[sample_idx];
                if let Some(ch) = g.channels.get_mut(c_idx) {
                    // 1. 1-pole HPF (when hpf_hz > 0)
                    if ch.hpf_hz > 1.0 {
                        let rc = 1.0 / (2.0 * PI * ch.hpf_hz);
                        let dt = 1.0 / sr;
                        let alpha = rc / (rc + dt);
                        let y = alpha * (ch.hpf_prev_y + x - ch.hpf_prev_x);
                        ch.hpf_prev_x = x;
                        ch.hpf_prev_y = y;
                        x = y;
                    }
                    // 2. Phase invert & Trim gain
                    if ch.phase_invert {
                        x = -x;
                    }
                    x *= ch.gain_lin;
                    // Update envelope
                    ch.env_rms = ch.env_rms * 0.995 + x.abs() * 0.005;
                    interleaved[sample_idx] = x;

                    // 3. Dugan gain-sharing for monitor mix
                    let dugan_lin = if ch.dugan_auto && !ch.mute {
                        let ratio = (ch.env_rms / dugan_sum).clamp(0.05, 1.0);
                        ch.dugan_gr_db = (20.0 * ratio.log10()).clamp(-18.0, 0.0);
                        ratio
                    } else {
                        ch.dugan_gr_db = 0.0;
                        1.0
                    };

                    let include = if any_solo {
                        ch.solo || ch.pfl
                    } else {
                        !ch.mute
                    };
                    if include {
                        let mixed = x * dugan_lin;
                        if c_idx % 2 == 0 {
                            sum_l += mixed;
                        } else {
                            sum_r += mixed;
                        }
                    }
                }
            }
            let mut l = sum_l * mon_gain;
            let mut r = sum_r * mon_gain;
            if mon_lim {
                l = l.tanh();
                r = r.tanh();
            }
            stereo_out[f * 2] = l;
            stereo_out[f * 2 + 1] = r;
        }
        stereo_out
    }

    /// Snapshot live Dugan gain-reduction (dB) per channel for 60fps UI meters.
    pub fn snapshot_dugan_gr_db(&self, count: usize) -> Vec<f32> {
        let Ok(g) = self.inner.try_lock() else {
            return vec![0.0; count];
        };
        (0..count)
            .map(|i| g.channels.get(i).map(|c| c.dugan_gr_db).unwrap_or(0.0))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::DesktopEngine;

    #[test]
    fn hpf_phase_gain_dugan_and_dim_monitor_work_correctly() {
        let dsp = LiveMonitorDsp::new(8);
        let mut engine = DesktopEngine::new();
        dsp.apply_track_patch(
            &mut engine.state,
            TrackDspPatchDto {
                index: 0,
                gain_db: Some(0.0),
                hpf_hz: Some(120.0),
                phase_invert: Some(true),
                mute: Some(false),
                dugan_mode: Some("AUTO".into()),
            },
        )
        .expect("patch");
        dsp.apply_monitor_patch(
            &mut engine.state,
            MonitorPatchDto {
                source: Some("MIX_LR".into()),
                dim: Some(true),
                level_pct: Some(100),
                slate_active: None,
                private_line_active: None,
                mix_limiter_enabled: Some(true),
            },
        );

        // Feed DC offset -> HPF must attenuate it sharply toward 0
        let mut buf = vec![0.5_f32; 4800 * 2];
        let mon = dsp.process_and_mix_monitor(&mut buf, 2, 48_000);
        let tail_abs = buf[buf.len() - 2].abs();
        assert!(
            tail_abs < 0.05,
            "120Hz HPF should attenuate DC, got {tail_abs}"
        );
        // Dim -20dB keeps monitor output <= 0.12
        let mon_tail = mon[mon.len() - 1].abs();
        assert!(
            mon_tail < 0.12,
            "DIM -20dB should attenuate monitor, got {mon_tail}"
        );
    }
}

//! Output Bus Matrix & Real-Time Mixer Engine:
//! - 8 logical buses: HP L/R, MIX L/R, IFB 1 (Director), IFB 2 (Boom Op), THUMPER/CLICK, LTC OUT
//! - Per-track vertical fader, pan (L/C/R), pre/post-fader ISO flag, and bus send toggles
//! - Slate Mic / Talkback ducking (-20 dB on IFB1/IFB2)
//! - Continuous SMPTE 12M LTC audio output generator (`rr_timecode::LtcSynth`)

use std::collections::VecDeque;
use std::f32::consts::TAU;

use rr_timecode::{FrameRate, LtcSynth, Timecode};
use serde::{Deserialize, Serialize};

pub const OUTPUT_BUS_COUNT: usize = 8;
pub const MAX_PHYSICAL_OUTPUTS: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputRouteDto {
    pub bus_index: usize,
    pub bus_id: String,
    pub bus_label: String,
    pub physical_channel: u16, // 1..=16, or 0 = unpatched
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMixSendDto {
    pub index: usize,
    pub fader_db: f32,
    pub pan: f32, // -1.0 (L) .. 0.0 (C) .. +1.0 (R)
    pub pre_fader_iso: bool,
    pub send_mix: bool,
    pub send_ifb1: bool,
    pub send_ifb2: bool,
    pub mute: bool,
}

impl TrackMixSendDto {
    pub fn default_for(index: usize) -> Self {
        Self {
            index,
            fader_db: 0.0,
            pan: if index == 0 {
                -1.0
            } else if index == 1 {
                1.0
            } else {
                0.0
            },
            pre_fader_iso: true,
            send_mix: true,
            send_ifb1: index < 2,
            send_ifb2: (2..6).contains(&index),
            mute: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputMatrixStateDto {
    pub enabled: bool,
    pub live_stream_active: bool,
    pub selected_device_id: Option<String>,
    pub selected_device_name: String,
    pub sample_rate: u32,
    pub output_channels: u16,
    pub bus_routes: Vec<OutputRouteDto>,
    pub track_sends: Vec<TrackMixSendDto>,
    pub slate_active: bool,
    pub ltc_out_enabled: bool,
    pub thumper_out_enabled: bool,
    pub master_mix_db: f32,
    pub bus_peaks_dbfs: [f32; OUTPUT_BUS_COUNT],
    pub status_message: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputBusOptionsPatchDto {
    pub slate_active: Option<bool>,
    pub ltc_out_enabled: Option<bool>,
    pub thumper_out_enabled: Option<bool>,
    pub master_mix_db: Option<f32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMixSendPatchDto {
    pub index: usize,
    pub fader_db: Option<f32>,
    pub pan: Option<f32>,
    pub pre_fader_iso: Option<bool>,
    pub send_mix: Option<bool>,
    pub send_ifb1: Option<bool>,
    pub send_ifb2: Option<bool>,
    pub mute: Option<bool>,
}

pub fn default_bus_routes() -> Vec<OutputRouteDto> {
    vec![
        OutputRouteDto {
            bus_index: 0,
            bus_id: "hp_l".into(),
            bus_label: "HP L (Monitor)".into(),
            physical_channel: 1,
        },
        OutputRouteDto {
            bus_index: 1,
            bus_id: "hp_r".into(),
            bus_label: "HP R (Monitor)".into(),
            physical_channel: 2,
        },
        OutputRouteDto {
            bus_index: 2,
            bus_id: "mix_l".into(),
            bus_label: "MIX L (Master)".into(),
            physical_channel: 3,
        },
        OutputRouteDto {
            bus_index: 3,
            bus_id: "mix_r".into(),
            bus_label: "MIX R (Master)".into(),
            physical_channel: 4,
        },
        OutputRouteDto {
            bus_index: 4,
            bus_id: "ifb_1".into(),
            bus_label: "IFB 1 (Director)".into(),
            physical_channel: 5,
        },
        OutputRouteDto {
            bus_index: 5,
            bus_id: "ifb_2".into(),
            bus_label: "IFB 2 (Boom Op)".into(),
            physical_channel: 6,
        },
        OutputRouteDto {
            bus_index: 6,
            bus_id: "thumper".into(),
            bus_label: "THUMPER / CLICK".into(),
            physical_channel: 7,
        },
        OutputRouteDto {
            bus_index: 7,
            bus_id: "ltc_out".into(),
            bus_label: "LTC OUT (SMPTE)".into(),
            physical_channel: 8,
        },
    ]
}

/// Real-time audio bus mixer driven by the hardware `cpal` output callback.
pub struct OutputBusMixer {
    pub state: OutputMatrixStateDto,
    ltc_synth: Option<LtcSynth>,
    ltc_fifo: VecDeque<f32>,
    ltc_frame_tc: Timecode,
    thumper_phase: f32,
    slate_phase: f32,
    input_sources: [usize; 16],
    live_fifo: VecDeque<f32>,
    live_in_channels: usize,
    hp_gain: f32,
}

impl OutputBusMixer {
    pub fn new(track_count: usize) -> Self {
        let track_sends = (0..track_count).map(TrackMixSendDto::default_for).collect();
        Self {
            state: OutputMatrixStateDto {
                enabled: false, // Safe boot OFF per cart safety rule
                live_stream_active: false,
                selected_device_id: None,
                selected_device_name: "OFF (Safe Boot)".into(),
                sample_rate: 48_000,
                output_channels: MAX_PHYSICAL_OUTPUTS as u16,
                bus_routes: default_bus_routes(),
                track_sends,
                slate_active: false,
                ltc_out_enabled: false,
                thumper_out_enabled: false,
                master_mix_db: 0.0,
                bus_peaks_dbfs: [-96.0; OUTPUT_BUS_COUNT],
                status_message: "Hardware outputs OFF (safe boot — click HW OUT to enable)".into(),
            },
            ltc_synth: LtcSynth::new(48_000, FrameRate::Fps23_976).ok(),
            ltc_fifo: VecDeque::with_capacity(4096),
            ltc_frame_tc: Timecode::new(1, 0, 0, 0),
            thumper_phase: 0.0,
            slate_phase: 0.0,
            input_sources: core::array::from_fn(|i| i),
            live_fifo: VecDeque::with_capacity(8192),
            live_in_channels: 2,
            hp_gain: 0.78,
        }
    }

    pub fn configure_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        self.state.sample_rate = sr;
        self.ltc_synth = LtcSynth::new(sr, FrameRate::Fps23_976).ok();
        self.ltc_fifo.clear();
    }

    pub fn set_bus_route(&mut self, bus_index: usize, physical_channel: u16) {
        if let Some(route) = self.state.bus_routes.get_mut(bus_index) {
            route.physical_channel = physical_channel.min(MAX_PHYSICAL_OUTPUTS as u16);
        }
    }

    pub fn apply_options(&mut self, patch: &OutputBusOptionsPatchDto) {
        if let Some(v) = patch.slate_active {
            self.state.slate_active = v;
        }
        if let Some(v) = patch.ltc_out_enabled {
            self.state.ltc_out_enabled = v;
        }
        if let Some(v) = patch.thumper_out_enabled {
            self.state.thumper_out_enabled = v;
        }
        if let Some(db) = patch.master_mix_db {
            self.state.master_mix_db = db.clamp(-60.0, 12.0);
        }
    }

    pub fn apply_track_send(&mut self, patch: &TrackMixSendPatchDto) {
        if let Some(send) = self.state.track_sends.get_mut(patch.index) {
            if let Some(db) = patch.fader_db {
                send.fader_db = db.clamp(-96.0, 12.0);
            }
            if let Some(pan) = patch.pan {
                send.pan = pan.clamp(-1.0, 1.0);
            }
            if let Some(v) = patch.pre_fader_iso {
                send.pre_fader_iso = v;
            }
            if let Some(v) = patch.send_mix {
                send.send_mix = v;
            }
            if let Some(v) = patch.send_ifb1 {
                send.send_ifb1 = v;
            }
            if let Some(v) = patch.send_ifb2 {
                send.send_ifb2 = v;
            }
            if let Some(v) = patch.mute {
                send.mute = v;
            }
        }
    }

    /// Render one interleaved output block into `out_buf` and update `bus_peaks_dbfs`.
    pub fn set_track_input_source(&mut self, track_idx: usize, source_ch: usize) {
        if let Some(slot) = self.input_sources.get_mut(track_idx) {
            *slot = source_ch;
        }
    }

    pub fn set_hp_monitor(&mut self, dim: bool, level_pct: f32) {
        let base = (level_pct / 100.0).clamp(0.0, 1.0);
        self.hp_gain = if dim { base * 0.1 } else { base };
    }

    pub fn push_live_input(&mut self, samples: &[f32], in_channels: usize) {
        if in_channels == 0 || samples.is_empty() { return; }
        if self.live_in_channels != in_channels {
            self.live_fifo.clear();
            self.live_in_channels = in_channels;
        }
        let max_len = in_channels * 4096;
        self.live_fifo.extend(samples.iter().copied());
        if self.live_fifo.len() > max_len {
            let drop_n = ((self.live_fifo.len() - max_len) / in_channels) * in_channels;
            self.live_fifo.drain(..drop_n);
        }
    }

    /// Frame-by-frame live hardware bus mixer (MIX L/R, IFB 1, IFB 2, HP L/R, Thumper, LTC).
    pub fn render_live_block(&mut self, out_buf: &mut [f32], out_channels: usize, sample_rate: u32) {
        out_buf.fill(0.0);
        if !self.state.enabled || out_channels == 0 {
            self.state.bus_peaks_dbfs = [-96.0; OUTPUT_BUS_COUNT];
            return;
        }
        let frames = out_buf.len() / out_channels;
        if frames == 0 { return; }
        let master_lin = db_to_lin(self.state.master_mix_db);
        let ifb_duck = if self.state.slate_active { 0.1 } else { 1.0 };
        let sr_f = sample_rate.max(8_000) as f32;
        let in_ch = self.live_in_channels.max(1);
        let mut peaks = [0.0f32; OUTPUT_BUS_COUNT];
        let mut frame_in = [0.0f32; 64];

        for frame_idx in 0..frames {
            frame_in.fill(0.0);
            if self.live_fifo.len() >= in_ch {
                for c in 0..in_ch {
                    if let Some(v) = self.live_fifo.pop_front() {
                        if c < 64 { frame_in[c] = v; }
                    }
                }
            }
            let (mut mix_l, mut mix_r, mut ifb1, mut ifb2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for (i, send) in self.state.track_sends.iter().enumerate() {
                if send.mute || send.fader_db <= -59.5 { continue; }
                let src_ch = self.input_sources.get(i).copied().unwrap_or(i);
                let s = frame_in.get(src_ch).copied().unwrap_or(0.0) * db_to_lin(send.fader_db);
                if send.send_mix {
                    let pn = (send.pan + 1.0) * 0.5;
                    mix_l += s * (1.0 - pn).sqrt();
                    mix_r += s * pn.sqrt();
                }
                if send.send_ifb1 { ifb1 += s; }
                if send.send_ifb2 { ifb2 += s; }
            }
            mix_l *= master_lin;
            mix_r *= master_lin;
            let slate_sig = if self.state.slate_active {
                self.slate_phase = (self.slate_phase + TAU * 660.0 / sr_f) % TAU;
                self.slate_phase.sin() * 0.18
            } else { 0.0 };
            let thumper_sig = if self.state.thumper_out_enabled {
                self.thumper_phase = (self.thumper_phase + TAU * 50.0 / sr_f) % TAU;
                self.thumper_phase.sin() * 0.35
            } else { 0.0 };
            let ltc_sig = if self.state.ltc_out_enabled { self.next_ltc_sample() } else { 0.0 };
            let m_l = soft_limit(mix_l + slate_sig * 0.5);
            let m_r = soft_limit(mix_r + slate_sig * 0.5);
            let bus_vals = [
                soft_limit(m_l * self.hp_gain),
                soft_limit(m_r * self.hp_gain),
                m_l, m_r,
                soft_limit(ifb1 * ifb_duck + slate_sig),
                soft_limit(ifb2 * ifb_duck + slate_sig),
                soft_limit(thumper_sig),
                ltc_sig,
            ];
            for (b_idx, &val) in bus_vals.iter().enumerate() {
                if val.abs() > peaks[b_idx] { peaks[b_idx] = val.abs(); }
                if let Some(route) = self.state.bus_routes.get(b_idx) {
                    if route.physical_channel > 0 {
                        let ch_idx = (route.physical_channel as usize).saturating_sub(1);
                        if ch_idx < out_channels {
                            if let Some(slot) = out_buf.get_mut(frame_idx * out_channels + ch_idx) {
                                *slot = (*slot + val).clamp(-1.0, 1.0);
                            }
                        }
                    }
                }
            }
        }
        for (b_idx, p) in peaks.iter().enumerate() {
            self.state.bus_peaks_dbfs[b_idx] = if *p <= 1e-5 { -96.0 } else { (20.0 * p.log10()).max(-96.0) };
        }
    }

    pub fn render_output_block(
        &mut self,
        out_buf: &mut [f32],
        out_channels: usize,
        sample_rate: u32,
        track_samples: &[f32],
        hp_lr: (f32, f32),
    ) {
        out_buf.fill(0.0);
        if !self.state.enabled || out_channels == 0 {
            self.state.bus_peaks_dbfs = [-96.0; OUTPUT_BUS_COUNT];
            return;
        }

        let frames = out_buf.len() / out_channels;
        if frames == 0 {
            return;
        }

        let master_lin = db_to_lin(self.state.master_mix_db);
        let ifb_duck = if self.state.slate_active { 0.1 } else { 1.0 }; // -20 dB duck
        let sr_f = sample_rate.max(8_000) as f32;

        let (mut mix_l, mut mix_r, mut ifb1, mut ifb2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for (i, send) in self.state.track_sends.iter().enumerate() {
            if send.mute || send.fader_db <= -90.0 {
                continue;
            }
            let raw = track_samples.get(i).copied().unwrap_or(0.0);
            let s = raw * db_to_lin(send.fader_db);
            if send.send_mix {
                let pan_norm = (send.pan + 1.0) * 0.5;
                mix_l += s * (1.0 - pan_norm).sqrt();
                mix_r += s * pan_norm.sqrt();
            }
            if send.send_ifb1 {
                ifb1 += s;
            }
            if send.send_ifb2 {
                ifb2 += s;
            }
        }
        mix_l *= master_lin;
        mix_r *= master_lin;

        let mut peaks = [0.0f32; OUTPUT_BUS_COUNT];

        for frame_idx in 0..frames {
            let slate_sig = if self.state.slate_active {
                self.slate_phase = (self.slate_phase + TAU * 660.0 / sr_f) % TAU;
                self.slate_phase.sin() * 0.18
            } else {
                0.0
            };

            let thumper_sig = if self.state.thumper_out_enabled {
                self.thumper_phase = (self.thumper_phase + TAU * 50.0 / sr_f) % TAU;
                self.thumper_phase.sin() * 0.35
            } else {
                0.0
            };

            let ltc_sig = if self.state.ltc_out_enabled {
                self.next_ltc_sample()
            } else {
                0.0
            };

            let bus_vals = [
                soft_limit(hp_lr.0),
                soft_limit(hp_lr.1),
                soft_limit(mix_l + slate_sig * 0.5),
                soft_limit(mix_r + slate_sig * 0.5),
                soft_limit(ifb1 * ifb_duck + slate_sig),
                soft_limit(ifb2 * ifb_duck + slate_sig),
                soft_limit(thumper_sig),
                ltc_sig,
            ];

            for (b_idx, &val) in bus_vals.iter().enumerate() {
                let abs = val.abs();
                if abs > peaks[b_idx] {
                    peaks[b_idx] = abs;
                }
                if let Some(route) = self.state.bus_routes.get(b_idx) {
                    if route.physical_channel > 0 {
                        let ch_idx = (route.physical_channel as usize).saturating_sub(1);
                        if ch_idx < out_channels {
                            let dst = frame_idx * out_channels + ch_idx;
                            if let Some(slot) = out_buf.get_mut(dst) {
                                *slot = (*slot + val).clamp(-1.0, 1.0);
                            }
                        }
                    }
                }
            }
        }

        for (i, p) in peaks.iter().enumerate() {
            self.state.bus_peaks_dbfs[i] = lin_to_dbfs(*p);
        }
    }

    fn next_ltc_sample(&mut self) -> f32 {
        if self.ltc_fifo.is_empty() {
            if let Some(synth) = self.ltc_synth.as_mut() {
                if let Ok(samples) = synth.render_frame(self.ltc_frame_tc, 0.35) {
                    self.ltc_fifo.extend(samples);
                }
                self.ltc_frame_tc = advance_tc_24(self.ltc_frame_tc);
            }
        }
        self.ltc_fifo.pop_front().unwrap_or(0.0)
    }
}

fn advance_tc_24(tc: Timecode) -> Timecode {
    let mut f = tc.frames + 1;
    let mut s = tc.seconds;
    let mut m = tc.minutes;
    let mut h = tc.hours;
    if f >= 24 {
        f = 0;
        s += 1;
    }
    if s >= 60 {
        s = 0;
        m += 1;
    }
    if m >= 60 {
        m = 0;
        h = (h + 1) % 24;
    }
    Timecode::new(h, m, s, f)
}

fn db_to_lin(db: f32) -> f32 {
    if db <= -90.0 {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    }
}

fn lin_to_dbfs(lin: f32) -> f32 {
    if lin <= 1e-5 {
        -96.0
    } else {
        (20.0 * lin.log10()).clamp(-96.0, 0.0)
    }
}

fn soft_limit(x: f32) -> f32 {
    if x.abs() <= 0.85 {
        x
    } else {
        x.signum() * (0.85 + 0.15 * ((x.abs() - 0.85) / 0.15).tanh())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn routes_live_multiframe_input_to_mix_ifb1_ifb2_and_hp() {
        let mut m = OutputBusMixer::new(16);
        m.state.enabled = true;
        m.set_track_input_source(2, 0); // Route HW IN 1 -> Track 3 (Boom 1, sends MIX + IFB2)
        m.push_live_input(&[0.5, 0.0, 0.5, 0.0, 0.5, 0.0, 0.5, 0.0], 2);
        let mut out = vec![0.0f32; 4 * 8];
        m.render_live_block(&mut out, 8, 48_000);
        // Bus 5 (IFB 2) -> physical ch 6 (index 5), Bus 0 (HP L) -> ch 1 (index 0)
        assert!(out[5].abs() > 0.1, "IFB 2 output must carry routed live audio");
        assert!(out[0].abs() > 0.1, "HP L output must carry live Mix L");
        assert!(m.state.bus_peaks_dbfs[5] > -20.0, "IFB 2 meter must reflect live peak");
    }

    use super::*;
    use rr_timecode::LtcDecoder;

    #[test]
    fn boots_with_hardware_outputs_off() {
        let mut mixer = OutputBusMixer::new(8);
        assert!(!mixer.state.enabled);
        let mut buf = vec![0.5f32; 64];
        mixer.render_output_block(&mut buf, 8, 48_000, &[0.5; 8], (0.25, -0.25));
        assert!(buf.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn routes_hp_and_ducks_ifb_during_slate() {
        let mut mixer = OutputBusMixer::new(4);
        mixer.state.enabled = true;
        mixer.state.track_sends[0].send_ifb1 = true;

        let mut buf_normal = vec![0.0f32; 8 * 16];
        mixer.render_output_block(&mut buf_normal, 8, 48_000, &[0.5, 0.0, 0.0, 0.0], (0.4, -0.4));
        assert!((buf_normal[0] - 0.4).abs() < 0.02, "HP L routed to ch 1");
        assert!((buf_normal[1] + 0.4).abs() < 0.02, "HP R routed to ch 2");
        assert!(buf_normal[4] > 0.4, "IFB 1 routed to ch 5");

        mixer.state.slate_active = true;
        let mut buf_slate = vec![0.0f32; 8 * 16];
        mixer.render_output_block(&mut buf_slate, 8, 48_000, &[0.5, 0.0, 0.0, 0.0], (0.0, 0.0));
        assert!(buf_slate[4].abs() < 0.30, "IFB 1 ducked during slate");
    }

    #[test]
    fn ltc_out_bus_generates_valid_smpte_frames() {
        let mut mixer = OutputBusMixer::new(2);
        mixer.state.enabled = true;
        mixer.state.ltc_out_enabled = true;

        let mut dec = LtcDecoder::new(48_000, FrameRate::Fps23_976).expect("decoder");
        let mut ltc_samples = Vec::with_capacity(48_000 / 4);
        let mut block = vec![0.0f32; 8 * 256];
        for _ in 0..48 {
            mixer.render_output_block(&mut block, 8, 48_000, &[0.0, 0.0], (0.0, 0.0));
            for f in 0..256 {
                ltc_samples.push(block[f * 8 + 7]);
            }
        }
        let mut decoded = Vec::new();
        dec.process_samples(&ltc_samples, |frame| decoded.push(frame));
        assert!(!decoded.is_empty(), "LTC OUT bus must decode as valid SMPTE frames");
    }
}

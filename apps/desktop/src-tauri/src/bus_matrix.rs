//! Output Bus Matrix & Real-Time Mixer Engine:
//! - 8 logical buses: HP L/R, MIX L/R, IFB 1 (Director), IFB 2 (Boom Op), THUMPER/CLICK, LTC OUT
//! - Per-track vertical fader, pan (L/C/R), pre/post-fader ISO flag, and bus send toggles
//! - Slate Mic / Talkback ducking (-20 dB on IFB1/IFB2)
//! - Continuous SMPTE 12M LTC audio output generator (`rr_timecode::LtcSynth`)

use std::collections::VecDeque;
use std::f32::consts::TAU;

use rr_timecode::{FrameRate, LtcSynth, Timecode};

pub use crate::bus_matrix_types::*;

/// Maximum live input frames buffered between the input and output callbacks (~85 ms @ 48k).
const LIVE_FIFO_FRAMES: usize = 4096;
/// Maximum hardware input channels mixed per frame.
const MAX_LIVE_IN_CHANNELS: usize = 64;
/// Target FIFO depth for the resampling path (~21 ms @ 48k): enough to ride out callback
/// jitter, small enough for talkback/IFB latency.
const RESAMPLE_TARGET_FRAMES: f64 = 1024.0;
/// Max +/- rate trim applied by the drift servo (0.5% = inaudible pitch change).
const RESAMPLE_MAX_TRIM: f64 = 0.005;

/// One track's send gains, computed once per output block (no `powf` per sample).
#[derive(Clone, Copy)]
struct BlockSend {
    src: usize,
    l: f32,
    r: f32,
    ifb1: f32,
    ifb2: f32,
}

/// Real-time audio bus mixer driven by the hardware `cpal` output callback.
pub struct OutputBusMixer {
    pub state: OutputMatrixStateDto,
    ltc_synth: Option<LtcSynth>,
    ltc_fifo: VecDeque<f32>,
    ltc_frame_tc: Timecode,
    thumper_phase: f32,
    slate_phase: f32,
    /// Per-track hardware input routing (`None` = unpatched → silent on every bus).
    input_sources: Vec<Option<usize>>,
    live_fifo: VecDeque<f32>,
    live_in_channels: usize,
    /// Input stream rate (0 = unknown -> assume output rate).
    live_in_rate: u32,
    res_t: f64,
    res_a: [f32; MAX_LIVE_IN_CHANNELS],
    res_b: [f32; MAX_LIVE_IN_CHANNELS],
    res_primed: bool,
    block_sends: Vec<BlockSend>,
    ltc_rate: FrameRate,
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
            input_sources: (0..track_count).map(Some).collect(),
            live_fifo: VecDeque::with_capacity(LIVE_FIFO_FRAMES * MAX_LIVE_IN_CHANNELS),
            live_in_channels: 2,
            live_in_rate: 0,
            res_t: 0.0,
            res_a: [0.0; MAX_LIVE_IN_CHANNELS],
            res_b: [0.0; MAX_LIVE_IN_CHANNELS],
            res_primed: false,
            block_sends: Vec::with_capacity(track_count.max(64)),
            ltc_rate: FrameRate::Fps23_976,
            hp_gain: 0.78,
        }
    }

    pub fn configure_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        self.state.sample_rate = sr;
        self.ltc_synth = LtcSynth::new(sr, self.ltc_rate).ok();
        self.ltc_fifo.clear();
        self.reset_resampler();
    }

    fn reset_resampler(&mut self) {
        self.res_t = 0.0;
        self.res_primed = false;
        self.res_a = [0.0; MAX_LIVE_IN_CHANNELS];
        self.res_b = [0.0; MAX_LIVE_IN_CHANNELS];
    }

    /// Keep LTC OUT locked to the cart's real timecode: re-jam when it drifts by more
    /// than one frame or the project frame rate changes. Called from the UI tick.
    pub fn jam_ltc_out(&mut self, tc: Timecode, rate: FrameRate) {
        if rate != self.ltc_rate {
            self.ltc_rate = rate;
            self.ltc_synth = LtcSynth::new(self.state.sample_rate, rate).ok();
            self.ltc_fifo.clear();
            self.ltc_frame_tc = tc;
            return;
        }
        let drift = Timecode::signed_frame_delta(self.ltc_frame_tc, tc, rate).unwrap_or(i64::MAX);
        if drift.unsigned_abs() > 1 {
            self.ltc_frame_tc = tc;
        }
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

    /// Patch (`Some(ch)`) or unpatch (`None`) a track's hardware input feed.
    pub fn set_track_input_source(&mut self, track_idx: usize, source_ch: Option<usize>) {
        if let Some(slot) = self.input_sources.get_mut(track_idx) {
            *slot = source_ch;
        }
    }

    /// Current input routing for a track (`None` = unpatched or out of range).
    pub fn track_input_source(&self, track_idx: usize) -> Option<usize> {
        self.input_sources.get(track_idx).copied().flatten()
    }

    pub fn set_hp_monitor(&mut self, dim: bool, level_pct: f32) {
        let base = (level_pct / 100.0).clamp(0.0, 1.0);
        self.hp_gain = if dim { base * 0.1 } else { base };
    }

    /// Queue one interleaved block from the live `cpal` input. Only whole frames are
    /// accepted so channel alignment can never slip (a misaligned FIFO would shift
    /// HW IN 1 onto HW IN 2 and silently mute tracks).
    pub fn push_live_input(&mut self, samples: &[f32], in_channels: usize) {
        let rate = self.state.sample_rate;
        self.push_live_input_at(samples, in_channels, rate);
    }

    /// Queue a live input block captured at `in_rate`. Different input/output rates are
    /// converted in `render_live_block` (linear interpolation + FIFO-level drift servo).
    pub fn push_live_input_at(&mut self, samples: &[f32], in_channels: usize, in_rate: u32) {
        if in_channels == 0 || samples.is_empty() {
            return;
        }
        if self.live_in_channels != in_channels || self.live_in_rate != in_rate {
            self.live_fifo.clear();
            self.live_in_channels = in_channels;
            self.live_in_rate = in_rate;
            self.reset_resampler();
        }
        let whole = (samples.len() / in_channels) * in_channels;
        self.live_fifo.extend(samples[..whole].iter().copied());
        let max_len = in_channels * LIVE_FIFO_FRAMES;
        if self.live_fifo.len() > max_len {
            let drop_n = ((self.live_fifo.len() - max_len) / in_channels) * in_channels;
            self.live_fifo.drain(..drop_n);
        }
    }

    fn pop_live_frame(&mut self, into_b: bool) -> bool {
        let in_ch = self.live_in_channels.max(1);
        if self.live_fifo.len() < in_ch {
            return false;
        }
        let dst = if into_b {
            &mut self.res_b
        } else {
            &mut self.res_a
        };
        for c in 0..in_ch {
            let v = self.live_fifo.pop_front().unwrap_or(0.0);
            if let Some(slot) = dst.get_mut(c) {
                *slot = if v.is_finite() { v } else { 0.0 };
            }
        }
        true
    }

    /// Number of whole live input frames currently buffered (diagnostics/tests).
    pub fn live_frames_buffered(&self) -> usize {
        self.live_fifo.len() / self.live_in_channels.max(1)
    }

    /// Frame-by-frame live hardware bus mixer (MIX L/R, IFB 1, IFB 2, HP L/R, Thumper, LTC).
    pub fn render_live_block(
        &mut self,
        out_buf: &mut [f32],
        out_channels: usize,
        sample_rate: u32,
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
        let ifb_duck = if self.state.slate_active { 0.1 } else { 1.0 };
        let sr_f = sample_rate.max(8_000) as f32;
        let in_ch = self.live_in_channels.clamp(1, MAX_LIVE_IN_CHANNELS);
        let mut peaks = [0.0f32; OUTPUT_BUS_COUNT];
        let mut frame_in = [0.0f32; MAX_LIVE_IN_CHANNELS];

        // Per-block send gains (capacity retained -> no allocation in steady state).
        self.block_sends.clear();
        for (i, send) in self.state.track_sends.iter().enumerate() {
            if send.mute || send.fader_db <= -59.5 {
                continue;
            }
            let Some(src) = self.input_sources.get(i).copied().flatten() else {
                continue;
            };
            if src >= MAX_LIVE_IN_CHANNELS {
                continue;
            }
            let g = db_to_lin(send.fader_db);
            let pn = (send.pan + 1.0) * 0.5;
            let (l, r) = if send.send_mix {
                (g * (1.0 - pn).sqrt(), g * pn.sqrt())
            } else {
                (0.0, 0.0)
            };
            self.block_sends.push(BlockSend {
                src,
                l,
                r,
                ifb1: if send.send_ifb1 { g } else { 0.0 },
                ifb2: if send.send_ifb2 { g } else { 0.0 },
            });
        }

        let resample = self.live_in_rate != 0 && self.live_in_rate != sample_rate;
        let mut step = 1.0f64;
        if resample {
            let fill = (self.live_fifo.len() / self.live_in_channels.max(1)) as f64;
            let trim = ((fill - RESAMPLE_TARGET_FRAMES) / RESAMPLE_TARGET_FRAMES * 0.002)
                .clamp(-RESAMPLE_MAX_TRIM, RESAMPLE_MAX_TRIM);
            step = f64::from(self.live_in_rate) / f64::from(sample_rate.max(1)) * (1.0 + trim);
            if !self.res_primed
                && fill >= RESAMPLE_TARGET_FRAMES
                && self.pop_live_frame(false)
                && self.pop_live_frame(true)
            {
                self.res_primed = true;
                self.res_t = 0.0;
            }
        }

        for frame_idx in 0..frames {
            frame_in.fill(0.0);
            if resample {
                if self.res_primed {
                    while self.res_t >= 1.0 {
                        self.res_a = self.res_b;
                        if !self.pop_live_frame(true) {
                            // Underrun: go silent and re-prime at the target depth.
                            self.res_primed = false;
                            break;
                        }
                        self.res_t -= 1.0;
                    }
                    if self.res_primed {
                        let t = self.res_t as f32;
                        for c in 0..in_ch {
                            frame_in[c] = self.res_a[c] + (self.res_b[c] - self.res_a[c]) * t;
                        }
                        self.res_t += step;
                    }
                }
            } else if self.live_fifo.len() >= self.live_in_channels.max(1) {
                // Same rate: direct path. Underrun -> silent frame; channels beyond 64 discarded.
                for c in 0..self.live_in_channels.max(1) {
                    let v = self.live_fifo.pop_front().unwrap_or(0.0);
                    if let Some(slot) = frame_in.get_mut(c) {
                        *slot = if v.is_finite() { v } else { 0.0 };
                    }
                }
            }
            let (mut mix_l, mut mix_r, mut ifb1, mut ifb2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for bs in &self.block_sends {
                let s = frame_in[bs.src];
                mix_l += s * bs.l;
                mix_r += s * bs.r;
                ifb1 += s * bs.ifb1;
                ifb2 += s * bs.ifb2;
            }
            mix_l *= master_lin;
            mix_r *= master_lin;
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
            let m_l = soft_limit(mix_l + slate_sig * 0.5);
            let m_r = soft_limit(mix_r + slate_sig * 0.5);
            let bus_vals = [
                soft_limit(m_l * self.hp_gain),
                soft_limit(m_r * self.hp_gain),
                m_l,
                m_r,
                soft_limit(ifb1 * ifb_duck + slate_sig),
                soft_limit(ifb2 * ifb_duck + slate_sig),
                soft_limit(thumper_sig),
                ltc_sig,
            ];
            for (b_idx, &val) in bus_vals.iter().enumerate() {
                if val.abs() > peaks[b_idx] {
                    peaks[b_idx] = val.abs();
                }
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
            self.state.bus_peaks_dbfs[b_idx] = if *p <= 1e-5 {
                -96.0
            } else {
                (20.0 * p.log10()).max(-96.0)
            };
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
                self.ltc_frame_tc = self
                    .ltc_frame_tc
                    .next_frame(self.ltc_rate)
                    .unwrap_or(Timecode::ZERO);
            }
        }
        self.ltc_fifo.pop_front().unwrap_or(0.0)
    }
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
#[path = "bus_matrix_tests.rs"]
mod tests;

//! Output Bus Matrix & Real-Time Mixer Engine:
//! - 8 logical buses: HP L/R, MIX L/R, IFB 1 (Director), IFB 2 (Boom Op), THUMPER/CLICK, LTC OUT
//! - Per-track vertical fader, pan (L/C/R), pre/post-fader ISO flag, and bus send toggles
//! - Slate Mic / Talkback ducking (-20 dB on IFB1/IFB2)
//! - Continuous SMPTE 12M LTC audio output generator (`rr_timecode::LtcSynth`)

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use rr_timecode::FrameRate;

use crate::live_bridge::{LiveBridge, MAX_LIVE_IN_CHANNELS};
use crate::ltc_out::{LtcOut, LtcTarget};
use crate::monitor_bus::{MonitorBus, TrackFeed};

pub use crate::bus_matrix_types::*;

/// Real-time audio bus mixer driven by the hardware `cpal` output callback.
pub struct OutputBusMixer {
    pub state: OutputMatrixStateDto,
    ltc: LtcOut,
    thumper_phase: f32,
    slate_phase: f32,
    /// Per-track hardware input routing (`None` = unpatched → silent on every bus).
    input_sources: Vec<Option<usize>>,
    /// Live input on its way to this output.
    live: LiveBridge,
    feeds: Vec<TrackFeed>,
    /// Track strips and headphones: solo, PFL, DIM, level, gain, low cut, phase, automixer.
    pub monitor: MonitorBus,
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
            ltc: LtcOut::new(48_000, FrameRate::Fps23_976),
            thumper_phase: 0.0,
            slate_phase: 0.0,
            input_sources: (0..track_count).map(Some).collect(),
            live: LiveBridge::new(48_000),
            feeds: Vec::with_capacity(track_count.max(64)),
            monitor: MonitorBus::new(track_count, 48_000),
        }
    }

    pub fn configure_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        self.state.sample_rate = sr;
        self.ltc.set_sample_rate(sr);
        self.monitor.set_sample_rate(sr);
        self.live.set_output_rate(sr);
    }

    /// Publish where the cart's timecode is; LTC OUT steers itself onto it.
    pub fn set_ltc_target(&mut self, target: LtcTarget) {
        self.ltc.set_target(target);
    }

    /// Call at the top of every hardware output block (`latency` = callback to converter).
    pub fn begin_ltc_block(&mut self, now: Instant, latency: Duration) {
        self.ltc.begin_block(now, latency);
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
            self.ltc.idle();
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

    /// Queue one interleaved block from the live input (at the output's own rate).
    pub fn push_live_input(&mut self, samples: &[f32], in_channels: usize) {
        let rate = self.state.sample_rate;
        self.push_live_input_at(samples, in_channels, rate);
    }

    /// Queue a live input block captured at `in_rate`.
    pub fn push_live_input_at(&mut self, samples: &[f32], in_channels: usize, in_rate: u32) {
        self.live.push(samples, in_channels, in_rate);
    }

    /// Number of whole live input frames currently buffered (diagnostics/tests).
    pub fn live_frames_buffered(&self) -> usize {
        self.live.waiting()
    }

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
        let mut peaks = [0.0f32; OUTPUT_BUS_COUNT];
        let mut frame_in = [0.0f32; MAX_LIVE_IN_CHANNELS];

        // Per-block track gains (capacity retained -> no allocation in steady state).
        self.feeds.clear();
        for (i, send) in self.state.track_sends.iter().enumerate() {
            let src = self.input_sources.get(i).copied().flatten();
            if let Some(src) = src.filter(|s| *s < MAX_LIVE_IN_CHANNELS) {
                self.feeds.extend(self.monitor.feed(i, src, send));
            }
        }
        let phones_source = self.monitor.source();

        self.live.begin_block(frames);
        for frame_idx in 0..frames {
            self.live.next_frame(&mut frame_in);
            let bus = self.monitor.mix_frame(&self.feeds, &frame_in);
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
            let beep = slate_sig * 0.5;
            let mix = self
                .monitor
                .limit_mix((bus.mix.0 * master_lin + beep, bus.mix.1 * master_lin + beep));
            let solo = (bus.solo.0 + beep, bus.solo.1 + beep);
            let phones = self.monitor.phones(mix, solo, phones_source);
            let bus_vals = [
                phones.0,
                phones.1,
                mix.0,
                mix.1,
                soft_limit(bus.ifb1 * ifb_duck + slate_sig),
                soft_limit(bus.ifb2 * ifb_duck + slate_sig),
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
        self.live.end_block(frames);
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
        self.ltc.next_sample()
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

//! Output Bus Matrix & Real-Time Mixer Engine:
//! - 8 logical buses: HP L/R, MIX L/R, IFB 1 (Director), IFB 2 (Boom Op), THUMPER/CLICK, LTC OUT
//! - Per-track vertical fader, pan (L/C/R), bus send toggles, IFB feeds before or after the fader
//! - SLATE and PRIVATE LINE from the talkback mic (`talkback`)
//! - Continuous SMPTE 12M LTC audio output generator (`rr_timecode::LtcSynth`)

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use rr_timecode::FrameRate;

use crate::audio::live_bridge::{LiveBridge, MAX_LIVE_IN_CHANNELS};
use crate::audio::monitor_bus::{MixLevels, MonitorBus, TrackFeed};
use crate::audio::talkback::Talkback;
use crate::timecode::ltc_out::{LtcOut, LtcTarget};

pub use crate::audio::bus_matrix_types::*;

/// Real-time audio bus mixer driven by the hardware `cpal` output callback.
pub struct OutputBusMixer {
    pub state: OutputMatrixStateDto,
    ltc: LtcOut,
    thumper_phase: f32,
    talk: Talkback,
    /// Loudest sample on every bus since the meters last looked.
    peaks: [f32; OUTPUT_BUS_COUNT],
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
                ltc_only: false,
                live_stream_active: false,
                selected_device_id: None,
                selected_device_name: "OFF (Safe Boot)".into(),
                sample_rate: 48_000,
                output_channels: MAX_PHYSICAL_OUTPUTS as u16,
                bus_routes: default_bus_routes(),
                track_sends,
                talkback_input: None,
                slate_active: false,
                private_line_active: false,
                ltc_out_enabled: false,
                thumper_out_enabled: false,
                slate_on_tracks: false,
                master_mix_db: 0.0,
                status_message: "Hardware outputs OFF (safe boot — click HW OUT to enable)".into(),
            },
            ltc: LtcOut::new(48_000, FrameRate::Fps23_976),
            thumper_phase: 0.0,
            talk: Talkback::default(),
            peaks: [0.0; OUTPUT_BUS_COUNT],
            input_sources: (0..track_count).map(Some).collect(),
            live: LiveBridge::new(48_000),
            feeds: Vec::with_capacity(track_count.max(64)),
            monitor: MonitorBus::new(track_count, 48_000),
        }
    }

    /// The strips start afresh; the controls are handed out with the next tick of the meters.
    pub fn set_track_count(&mut self, count: usize) {
        let have = self.state.track_sends.len();
        self.state.track_sends.truncate(count);
        self.input_sources.truncate(count);
        let more = have..count;
        self.state
            .track_sends
            .extend(more.clone().map(TrackMixSendDto::default_for));
        self.input_sources.extend(more.map(Some));
        self.feeds.clear();
        self.monitor = MonitorBus::new(count, self.state.sample_rate);
    }

    pub fn configure_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8_000);
        self.state.sample_rate = sr;
        self.ltc.set_sample_rate(sr);
        self.monitor.set_sample_rate(sr);
        self.live.set_output_rate(sr);
        self.talk = Talkback::default(); // no voice fades on from before
    }

    /// Publish where the cart's timecode is; LTC OUT steers itself onto it.
    pub fn set_ltc_target(&mut self, target: LtcTarget) {
        self.ltc.set_target(target);
    }

    /// Call at the top of every hardware output block (`latency` = callback to converter).
    pub fn begin_ltc_block(&mut self, now: Instant, latency: Duration) {
        self.ltc.begin_block(now, latency);
    }

    pub fn beep(&mut self) {
        self.talk.beep();
    }

    pub fn set_bus_route(&mut self, bus_index: usize, physical_channel: u16) {
        if let Some(route) = self.state.bus_routes.get_mut(bus_index) {
            route.physical_channel = physical_channel.min(MAX_PHYSICAL_OUTPUTS as u16);
        }
        if self.state.private_line_problem().is_some() {
            self.state.private_line_active = false;
            self.talk.cut_private();
        }
    }

    /// Hand the meters what they missed since the last look.
    pub fn take_levels(&mut self, levels: &mut MixLevels) {
        levels.live = self.state.enabled;
        levels.buses = std::mem::take(&mut self.peaks);
        self.monitor.take_levels(
            &self.state.track_sends,
            &mut levels.tracks,
            &mut levels.strips,
        );
    }

    pub fn apply_options(&mut self, patch: &OutputBusOptionsPatchDto) {
        if let Some(v) = patch.ltc_out_enabled {
            self.state.ltc_out_enabled = v;
            self.ltc.idle();
        }
        if let Some(v) = patch.thumper_out_enabled {
            self.state.thumper_out_enabled = v;
        }
        if let Some(v) = patch.slate_on_tracks {
            self.state.slate_on_tracks = v;
        }
        if let Some(db) = patch.master_mix_db {
            self.state.master_mix_db = db.clamp(-60.0, 12.0);
        }
    }

    pub fn apply_track_send(&mut self, patch: &TrackMixSendPatchDto) {
        if let Some(send) = self.state.track_sends.get_mut(patch.index) {
            if let Some(db) = patch.fader_db.filter(|v| v.is_finite()) {
                send.fader_db = db.clamp(-96.0, 12.0);
            }
            if let Some(pan) = patch.pan.filter(|v| v.is_finite()) {
                send.pan = pan.clamp(-1.0, 1.0);
            }
            if let Some(v) = patch.ifb_pre {
                send.ifb_pre = v;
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
        if !self.state.sounding() || out_channels == 0 {
            return;
        }
        let frames = out_buf.len() / out_channels;
        if frames == 0 {
            return;
        }
        let master_lin = db_to_lin(self.state.master_mix_db);
        let sr_f = sample_rate.max(8_000) as f32;
        let mic = self
            .state
            .talkback_input
            .filter(|c| *c < MAX_LIVE_IN_CHANNELS);
        // Checked again here, so nothing done to the patch can send it anywhere else.
        let private = self.state.private_line_active && self.state.private_line_problem().is_none();
        let mut frame_in = [0.0f32; MAX_LIVE_IN_CHANNELS];

        // Per-block track gains (capacity retained -> no allocation in steady state).
        self.feeds.clear();
        for (i, send) in self.state.track_sends.iter().enumerate() {
            let src = self.input_sources.get(i).copied().flatten();
            // The talkback mic is never part of the programme.
            if let Some(src) = src.filter(|s| *s < MAX_LIVE_IN_CHANNELS && Some(*s) != mic) {
                self.feeds.extend(self.monitor.feed(i, src, send));
            }
        }
        let phones_source = self.monitor.source();

        self.live.begin_block(frames);
        for frame_idx in 0..frames {
            self.live.next_frame(&mut frame_in);
            let bus = self.monitor.mix_frame(&self.feeds, &frame_in);
            let talk = self.talk.next(
                self.state.slate_active,
                private,
                mic.map(|c| frame_in[c]),
                sr_f,
            );
            let thumper_sig = if self.state.thumper_out_enabled {
                self.thumper_phase = (self.thumper_phase + TAU * 50.0 / sr_f) % TAU;
                self.thumper_phase.sin() * 0.35
            } else {
                0.0
            };
            let ltc_sig = if self.state.ltc_out_enabled {
                self.ltc.next_sample()
            } else {
                0.0
            };
            let mix = self.monitor.limit_mix((
                bus.mix.0 * master_lin + talk.mix,
                bus.mix.1 * master_lin + talk.mix,
            ));
            let phones = self.monitor.phones(mix, bus.solo, phones_source, &talk);
            let mut bus_vals = [
                phones.0,
                phones.1,
                mix.0,
                mix.1,
                soft_limit(bus.ifb1 * talk.ifb1.1 + talk.ifb1.0),
                soft_limit(bus.ifb2 * talk.ifb2.1 + talk.ifb2.0),
                soft_limit(thumper_sig),
                ltc_sig,
            ];
            if !self.state.enabled {
                // Back after a restart: timecode only.
                bus_vals = [0.0; OUTPUT_BUS_COUNT];
                bus_vals[BUS_LTC] = ltc_sig;
            }
            for (b_idx, &val) in bus_vals.iter().enumerate() {
                if val.abs() > self.peaks[b_idx] {
                    self.peaks[b_idx] = val.abs();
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
    }
}

fn db_to_lin(db: f32) -> f32 {
    // The bottom of the fader (-60) is marked with the infinity sign: it has to be off.
    if db <= -59.5 {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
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

//! Zero-allocation real-time 5-bus DSP rendering for [`ShowPlaybackEngine`].

use crate::markers::evaluate_fade_curve;
use crate::show_buses::ShowBusBuffers;
use crate::show_engine::{ShowPlaybackEngine, ShowTransportState};
use crate::varispeed::sample_interleaved_cubic;

#[derive(Debug, Clone, Copy, Default)]
struct ShowBusFrame {
    pa_l: f32,
    pa_r: f32,
    earwig_l: f32,
    earwig_r: f32,
    ltc: f32,
    village_l: f32,
    village_r: f32,
    thumper: f32,
}

impl ShowPlaybackEngine {
    /// Zero-allocation render of all 5 logical buses (`Bus A–E`) for one audio block.
    pub fn render_buses(&mut self, buses: &mut ShowBusBuffers<'_>) {
        let frames = buses.frame_len();
        buses.clear(frames);
        if !self.is_renderable() {
            return;
        }
        for i in 0..frames {
            let Some(frame) = self.render_next_bus_frame() else {
                break;
            };
            buses.pa_l[i] = frame.pa_l;
            buses.pa_r[i] = frame.pa_r;
            buses.earwig_l[i] = frame.earwig_l;
            buses.earwig_r[i] = frame.earwig_r;
            buses.ltc[i] = frame.ltc;
            buses.village_l[i] = frame.village_l;
            buses.village_r[i] = frame.village_r;
            buses.thumper[i] = frame.thumper;
        }
    }

    /// Zero-allocation render directly into an interleaved multi-channel hardware output buffer
    /// using [`crate::ShowBusPatchbay`].
    pub fn render_interleaved(&mut self, out: &mut [f32], out_channels: usize) {
        if out_channels == 0 {
            return;
        }
        let frames = out.len() / out_channels;
        out.fill(0.0);
        if !self.is_renderable() {
            return;
        }
        let patchbay = self.config.patchbay;
        for i in 0..frames {
            let Some(f) = self.render_next_bus_frame() else {
                break;
            };
            patchbay.write_frame_interleaved(
                out,
                i,
                out_channels,
                f.pa_l,
                f.pa_r,
                f.earwig_l,
                f.earwig_r,
                f.ltc,
                f.village_l,
                f.village_r,
                f.thumper,
            );
        }
    }

    #[inline]
    fn is_renderable(&self) -> bool {
        self.song.is_some()
            && !matches!(
                self.state,
                ShowTransportState::Stopped | ShowTransportState::Paused
            )
    }

    #[inline]
    fn render_next_bus_frame(&mut self) -> Option<ShowBusFrame> {
        self.advance_panic_gain();
        match self.state {
            ShowTransportState::CountIn => {
                let beep = self.step_count_in();
                let pa = if self.config.count_in.route_to_pa {
                    beep * self.pa_panic_gain
                } else {
                    0.0
                };
                let ew = if self.config.count_in.route_to_earwig {
                    beep
                } else {
                    0.0
                };
                Some(ShowBusFrame {
                    pa_l: pa,
                    pa_r: pa,
                    earwig_l: ew,
                    earwig_r: ew,
                    ltc: 0.0,
                    village_l: beep * 0.5,
                    village_r: beep * 0.5,
                    thumper: 0.0,
                })
            }
            ShowTransportState::Playing | ShowTransportState::FadingOut => {
                let (ml, mr, click_s, thump_s, ltc_s) = self.step_playing_sample();
                let env = self.step_fade_envelope();
                let pa_click = if self.config.count_in.click_to_pa {
                    click_s
                } else {
                    0.0
                };
                let ew_click = if self.config.count_in.click_to_earwig {
                    click_s
                } else {
                    0.0
                };
                let pa_g = env * self.pa_panic_gain;
                Some(ShowBusFrame {
                    pa_l: (ml * pa_g + pa_click * self.pa_panic_gain).clamp(-1.0, 1.0),
                    pa_r: (mr * pa_g + pa_click * self.pa_panic_gain).clamp(-1.0, 1.0),
                    earwig_l: (ml * env + ew_click).clamp(-1.0, 1.0),
                    earwig_r: (mr * env + ew_click).clamp(-1.0, 1.0),
                    ltc: ltc_s,
                    village_l: (ml * env).clamp(-1.0, 1.0),
                    village_r: (mr * env).clamp(-1.0, 1.0),
                    thumper: thump_s,
                })
            }
            ShowTransportState::Stopped | ShowTransportState::Paused => None,
        }
    }

    #[inline]
    fn advance_panic_gain(&mut self) {
        if self.pa_panic_muted {
            self.pa_panic_gain = (self.pa_panic_gain - self.pa_panic_step).max(0.0);
        } else {
            self.pa_panic_gain = (self.pa_panic_gain + self.pa_panic_step).min(1.0);
        }
    }

    #[inline]
    fn step_count_in(&mut self) -> f32 {
        if self.count_in_next_beep == 0 {
            let accent = self.count_in_beat_idx == 0;
            self.click.trigger(accent, self.config.count_in.level_dbfs);
            self.count_in_beat_idx = self.count_in_beat_idx.saturating_add(1);
            self.count_in_next_beep = self.count_in_beat_len;
        }
        self.count_in_next_beep = self.count_in_next_beep.saturating_sub(1);
        let beep = self.click.next_sample();
        self.count_in_samples_left = self.count_in_samples_left.saturating_sub(1);
        if self.count_in_samples_left == 0 {
            self.state = ShowTransportState::Playing;
            let pos = self.varispeed.frame_index();
            let _ = self.ltc.sync_to_timeline_frame(pos);
        }
        beep
    }

    #[inline]
    fn step_fade_envelope(&mut self) -> f32 {
        match self.state {
            ShowTransportState::Playing => {
                if self.fade_len == 0 || self.fade_pos >= self.fade_len {
                    self.fade_gain = 1.0;
                } else {
                    let t = (self.fade_pos as f32) / (self.fade_len as f32);
                    self.fade_gain = evaluate_fade_curve(self.config.fade.curve, t);
                    self.fade_pos += 1;
                }
                self.fade_gain
            }
            ShowTransportState::FadingOut => {
                if self.fade_pos >= self.fade_len {
                    self.fade_gain = 0.0;
                    self.state = ShowTransportState::Stopped;
                } else {
                    let t = 1.0 - (self.fade_pos as f32) / (self.fade_len as f32);
                    self.fade_gain = evaluate_fade_curve(self.config.fade.curve, t);
                    self.fade_pos += 1;
                }
                self.fade_gain
            }
            _ => 0.0,
        }
    }

    #[inline]
    fn step_playing_sample(&mut self) -> (f32, f32, f32, f32, f32) {
        let Some(song) = &self.song else {
            return (0.0, 0.0, 0.0, 0.0, 0.0);
        };
        let pos = self.varispeed.pos_frames();
        if pos >= song.total_frames as f64 {
            self.state = ShowTransportState::Stopped;
            return (0.0, 0.0, 0.0, 0.0, 0.0);
        }

        let mut ml = sample_interleaved_cubic(&song.pcm, song.channels, song.total_frames, 0, pos);
        let mut mr = if song.channels >= 2 {
            sample_interleaved_cubic(&song.pcm, song.channels, song.total_frames, 1, pos)
        } else {
            ml
        };
        let mut click_stem = song.click_stem_channel.map_or(0.0, |ch| {
            sample_interleaved_cubic(&song.pcm, song.channels, song.total_frames, ch, pos)
        });

        let ab = song.ab_loop;
        if ab.enabled && ab.end_frame > ab.start_frame {
            let xfade = (ab.crossfade_samples as f64).min((ab.len_frames() / 2) as f64);
            let dist_to_end = (ab.end_frame as f64) - pos;
            if xfade > 1.0 && dist_to_end > 0.0 && dist_to_end < xfade {
                let alpha = (1.0 - dist_to_end / xfade) as f32;
                let loop_pos = (ab.start_frame as f64) + (xfade - dist_to_end);
                let ll = sample_interleaved_cubic(
                    &song.pcm,
                    song.channels,
                    song.total_frames,
                    0,
                    loop_pos,
                );
                let lr = if song.channels >= 2 {
                    sample_interleaved_cubic(
                        &song.pcm,
                        song.channels,
                        song.total_frames,
                        1,
                        loop_pos,
                    )
                } else {
                    ll
                };
                ml = ml * (1.0 - alpha) + ll * alpha;
                mr = mr * (1.0 - alpha) + lr * alpha;
            }
        }

        let grid = song.grid;
        let beat_pos = grid.position_at_frame(pos);
        if song.click_stem_channel.is_none()
            && (self.config.count_in.click_to_earwig || self.config.count_in.click_to_pa)
        {
            let fired = match self.last_click_beat {
                None => beat_pos.global_beat >= 0 && beat_pos.beat_frac < 0.05,
                Some(prev) => beat_pos.global_beat != prev && beat_pos.global_beat >= 0,
            };
            if fired {
                self.click
                    .trigger(beat_pos.beat == 1, self.config.count_in.level_dbfs);
            }
            self.last_click_beat = Some(beat_pos.global_beat);
            click_stem = self.click.next_sample();
        }
        let thump_s = self.thumper.next_sample_for_grid(pos, &grid);
        let ltc_s = self.ltc.next_sample();

        let next_pos = pos + self.varispeed.ratio();
        if ab.enabled && ab.end_frame > ab.start_frame && next_pos >= ab.end_frame as f64 {
            let wrap = (ab.start_frame as f64) + (next_pos - ab.end_frame as f64);
            self.varispeed.seek(wrap);
            self.thumper.reset();
            self.last_click_beat = None;
            let _ = self.ltc.sync_to_timeline_frame(wrap.floor() as u64);
        } else {
            self.varispeed.seek(next_pos);
        }

        (ml, mr, click_stem, thump_s, ltc_s)
    }
}

//! Track strip (gain, low cut, phase, automixer) and headphone controls from the screen.
//! They live in the engine state; `publish_monitor` hands them to the output mixer.

use serde::Deserialize;
use tauri::State;

use crate::audio::monitor_bus::MonitorControls;
use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;

pub const METER_POST: &str = "POST_FADER";
/// The output that is switched on does not play.
pub const BANNER_HW_OUT: &str = "HW_OUT";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackDspPatchDto {
    pub index: usize,
    pub gain_db: Option<f32>,
    pub hpf_hz: Option<f32>,
    pub phase_invert: Option<bool>,
    pub dugan_mode: Option<String>,
    pub dugan_weight_db: Option<f32>,
    pub stereo_linked_next: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MonitorPatchDto {
    pub source: Option<String>,
    pub dim: Option<bool>,
    pub level_pct: Option<u8>,
    pub mix_limiter_enabled: Option<bool>,
    /// `PRE_FADER` (what is recorded) or `POST_FADER` (what the mix gets).
    pub meter_tap: Option<String>,
    /// Keep the 1 kHz tone running when REC starts (Q49).
    pub hold_tone_on_rec: Option<bool>,
}

impl DesktopEngine {
    pub fn set_track_dsp(&mut self, patch: TrackDspPatchDto) -> Result<(), String> {
        let pairs = |i: usize| self.state.tracks.get(i).is_some_and(|t| !t.ltc_channel);
        if patch.stereo_linked_next == Some(true) && !(pairs(patch.index) && pairs(patch.index + 1))
        {
            return Err("this track has no neighbour to link with".into());
        }
        let t = self
            .state
            .tracks
            .get_mut(patch.index)
            .ok_or_else(|| format!("track index {} out of range", patch.index))?;
        if let Some(on) = patch.stereo_linked_next {
            t.stereo_linked_next = on;
        }
        if let Some(db) = patch.dugan_weight_db {
            t.dugan_weight_db = db.clamp(-12.0, 12.0);
        }
        if let Some(db) = patch.gain_db {
            t.gain_db = db.clamp(-24.0, 24.0);
        }
        if let Some(hz) = patch.hpf_hz {
            t.hpf_hz = hz.clamp(0.0, 240.0);
        }
        if let Some(on) = patch.phase_invert {
            t.phase_invert = on;
        }
        if let Some(mode) = patch.dugan_mode {
            t.dugan_mode = mode;
        }
        Ok(())
    }

    pub fn set_monitor(&mut self, patch: MonitorPatchDto) {
        if let Some(on) = patch.hold_tone_on_rec {
            self.state.hold_tone_on_rec = on;
        }
        let m = &mut self.state.monitor;
        if let Some(source) = patch.source {
            m.source = source;
        }
        if let Some(dim) = patch.dim {
            m.dim = dim;
        }
        if let Some(pct) = patch.level_pct {
            m.level_pct = pct.min(100);
        }
        if let Some(on) = patch.mix_limiter_enabled {
            m.mix_limiter_enabled = on;
        }
        if let Some(tap) = patch.meter_tap {
            m.meter_tap = tap;
        }
    }

    /// Per tick: bring the output mixer up to date with every control that decides what is
    /// heard, whoever changed it (screen, companion page, restart), and read back how far the
    /// automixer turns each track down and how loud every track and bus is.
    pub(crate) fn publish_monitor(&mut self) {
        self.meters.post_fader = self.state.monitor.meter_tap == METER_POST;
        let controls = MonitorControls::of(&self.state);
        let inputs = if self.audio.live_active {
            self.audio.active_channels
        } else {
            0
        };
        let Ok(mut mixer) = self.audio_out.mixer.try_lock() else {
            return; // next tick
        };
        if mixer.state.talkback_input.is_some_and(|mic| mic >= inputs) {
            // The mic's input is gone: nobody hears it, so its key must not stay lit.
            mixer.state.slate_active = false;
            mixer.state.private_line_active = false;
        }
        mixer.monitor.apply(controls);
        mixer.take_levels(&mut self.meters.mix);
        let open = (mixer.state.slate_active, mixer.state.private_line_active);
        self.audio.talkback.open(open.0, open.1);
        let shown = &mut self.state.monitor;
        if open != (shown.slate_active, shown.private_line_active) {
            // Closed without the key (outputs off, IFB 2 shared, input gone): it goes dark too.
            (shown.slate_active, shown.private_line_active) = open;
            self.state_rev = self.state_rev.wrapping_add(1);
        }
        let live = mixer.state.enabled;
        for (i, t) in self.state.tracks.iter_mut().enumerate() {
            t.dugan_gr_db = if live {
                mixer.monitor.gain_reduction_db(i)
            } else {
                0.0
            };
        }
        let lost = (mixer.state.sounding() && !mixer.state.live_stream_active)
            .then(|| mixer.state.status_message.clone());
        drop(mixer);
        self.show_lost_output(lost);
    }

    /// `lost` = why the output that is switched on does not play.
    fn show_lost_output(&mut self, lost: Option<String>) {
        let shown = self.state.banners.iter().any(|b| b.code == BANNER_HW_OUT);
        if lost.is_some() != shown {
            self.bump_state_rev(); // the HW OUT and LTC OUT keys change as well
        }
        match lost {
            Some(why) => self.push_banner(
                "CRITICAL",
                BANNER_HW_OUT,
                &format!("NO SOUND OR TIMECODE GOES OUT: {why}"),
            ),
            None => self.clear_banner(BANNER_HW_OUT),
        }
    }
}

fn lock<'a>(
    engine: &'a State<'_, SharedEngine>,
) -> Result<std::sync::MutexGuard<'a, DesktopEngine>, String> {
    engine
        .0
        .lock()
        .map_err(|_| "engine lock poisoned".to_owned())
}

#[tauri::command]
pub fn set_track_dsp(
    engine: State<'_, SharedEngine>,
    patch: TrackDspPatchDto,
) -> Result<(), String> {
    lock(&engine)?.set_track_dsp(patch)
}

#[tauri::command]
pub fn set_monitor_state(
    engine: State<'_, SharedEngine>,
    patch: MonitorPatchDto,
) -> Result<(), String> {
    lock(&engine)?.set_monitor(patch);
    Ok(())
}

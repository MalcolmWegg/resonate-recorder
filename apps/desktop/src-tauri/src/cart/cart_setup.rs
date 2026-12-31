//! The cart as the operator left it: format, tracks, patching, pre-roll, headphones and output routing.
//! Saved within a second of any change and put back at launch, so a restart in the middle of
//! the day comes up ready to roll (decision Q108). LTC OUT comes back by itself
//! (`output_resume`). Sound outputs start OFF by design; their device and routing are
//! remembered, so one click brings them back.
//!
//! Scene, take and roll belong to the show and live in `project.json` in the recording folder.

use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::audio::bus_matrix_types::TrackMixSendDto;
use crate::audio::monitor_commands::METER_POST;
use crate::cart::commands::reopen_audio_device;
use crate::cart::engine_bridge::{DesktopEngine, BANNER_AUDIO_OPEN};
use crate::cart::seed::TIMECODE_TRACK;
use crate::system::app_settings::{self, AppSettings};
use crate::system::show_settings;
use crate::system::stay_alive::{keep_doing, lock};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CartSetup {
    pub fps: String,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub pre_roll_secs: u8,
    pub tracks: Vec<TrackSetup>,
    pub outputs: OutputSetup,
    /// Absent in files from before the headphone controls were saved.
    pub phones: Option<PhonesSetup>,
}

/// Solo and PFL are not kept: a cart must not start with half its tracks silent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PhonesSetup {
    pub level_pct: u8,
    pub dim: bool,
    pub limiter: bool,
    /// Track meters after the fader instead of on the recorded input.
    pub meter_post: bool,
    pub hold_tone_on_rec: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackSetup {
    pub name: String,
    pub armed: bool,
    #[serde(with = "crate::audio::input_route::serde_opt_source")]
    pub input_source: Option<usize>,
    pub gain_db: f32,
    pub hpf_hz: f32,
    pub phase_invert: bool,
    /// `OFF`, `AUTO` or `MANUAL`. Files from before it was saved only have `auto_mix`.
    pub automix: Option<String>,
    #[serde(skip_serializing)]
    pub auto_mix: bool,
    pub automix_weight_db: f32,
    pub stereo_linked_next: Option<bool>,
    /// It records SLATE and nothing else.
    pub slate: bool,
    /// It listens to timecode. Only said of the track that can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timecode: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutputSetup {
    pub device_id: Option<String>,
    /// Physical channel of each bus (0 = unpatched).
    pub routes: Vec<u16>,
    pub sends: Vec<TrackMixSendDto>,
    pub ltc_out: bool,
    /// Timecode was really going out (outputs on, bus patched), so it has to come back.
    pub ltc_running: bool,
    /// Input of the talkback mic (0-based).
    pub talkback_input: Option<usize>,
    pub thumper_out: bool,
    /// SLATE goes on all tracks.
    pub slate_on_tracks: bool,
    pub master_mix_db: f32,
}

impl DesktopEngine {
    pub fn cart_setup(&self) -> CartSetup {
        let s = &self.state;
        let out = self.audio_out.snapshot();
        CartSetup {
            fps: s.fps.clone(),
            sample_rate: s.sample_rate,
            bit_depth: s.bit_depth,
            pre_roll_secs: s.pre_roll_secs,
            tracks: s
                .tracks
                .iter()
                .map(|t| TrackSetup {
                    name: t.name.clone(),
                    armed: t.armed,
                    input_source: t.input_source,
                    gain_db: t.gain_db,
                    hpf_hz: t.hpf_hz,
                    phase_invert: t.phase_invert,
                    automix: Some(t.dugan_mode.clone()),
                    auto_mix: false,
                    automix_weight_db: t.dugan_weight_db,
                    stereo_linked_next: Some(t.stereo_linked_next),
                    slate: t.slate,
                    timecode: (t.index == TIMECODE_TRACK).then_some(t.ltc_channel),
                })
                .collect(),
            outputs: OutputSetup {
                ltc_running: out.sending_ltc() || self.audio_out.ltc_waiting,
                talkback_input: out.talkback_input,
                device_id: out.selected_device_id,
                routes: out.bus_routes.iter().map(|r| r.physical_channel).collect(),
                sends: out.track_sends,
                ltc_out: out.ltc_out_enabled,
                thumper_out: out.thumper_out_enabled,
                slate_on_tracks: out.slate_on_tracks,
                master_mix_db: out.master_mix_db,
            },
            phones: Some(PhonesSetup {
                level_pct: s.monitor.level_pct,
                dim: s.monitor.dim,
                limiter: s.monitor.mix_limiter_enabled,
                meter_post: s.monitor.meter_tap == METER_POST,
                hold_tone_on_rec: s.hold_tone_on_rec,
            }),
        }
    }

    pub fn restore_cart(&mut self, cart: &CartSetup) {
        // Refused values (an edited or damaged file) leave the defaults in place.
        let _ = self.set_audio_format(cart.sample_rate, cart.bit_depth, &cart.fps);
        self.state.pre_roll_secs = cart.pre_roll_secs.min(15);
        self.make_room_for(cart);
        for (t, saved) in self.state.tracks.iter_mut().zip(&cart.tracks) {
            if !saved.name.trim().is_empty() {
                t.name = saved.name.clone();
            }
            t.armed = saved.armed && !t.ltc_channel;
            t.input_source = saved.input_source;
            t.gain_db = saved.gain_db.clamp(-24.0, 24.0);
            t.hpf_hz = saved.hpf_hz.clamp(0.0, 240.0);
            t.phase_invert = saved.phase_invert;
            match saved.automix.as_deref() {
                Some(mode @ ("AUTO" | "MANUAL")) => t.dugan_mode = mode.into(),
                None if saved.auto_mix => t.dugan_mode = "AUTO".into(),
                _ => {}
            }
            t.dugan_weight_db = saved.automix_weight_db.clamp(-12.0, 12.0);
            if let Some(linked) = saved.stereo_linked_next {
                t.stereo_linked_next = linked && !t.ltc_channel;
            }
        }
        if let Some(p) = &cart.phones {
            self.state.hold_tone_on_rec = p.hold_tone_on_rec;
            self.state.monitor.level_pct = p.level_pct.min(100);
            self.state.monitor.dim = p.dim;
            self.state.monitor.mix_limiter_enabled = p.limiter;
            if p.meter_post {
                self.state.monitor.meter_tap = METER_POST.into();
            }
        }
        let mic = cart.outputs.talkback_input;
        for (t, saved) in self.state.tracks.iter_mut().zip(&cart.tracks) {
            t.slate = saved.slate && mic.is_some() && t.input_source == mic && !t.ltc_channel;
        }
        let alone = |t: &crate::cart::types::TrackDto| t.slate || t.input_source != mic;
        if mic.is_some() && self.state.tracks.iter().all(alone) {
            self.reserve_talkback(mic);
        }
        self.keep_slate();
        let to_all = cart.outputs.slate_on_tracks;
        self.audio.talkback.slate_on_all(to_all);
        self.audio_out.ltc_waiting = cart.outputs.ltc_running && cart.outputs.device_id.is_some();
        let Ok(mut out) = self.audio_out.mixer.lock() else {
            return;
        };
        for (i, t) in self.state.tracks.iter().enumerate() {
            out.set_track_input_source(i, t.input_source);
        }
        for (bus, channel) in cart.outputs.routes.iter().enumerate() {
            out.set_bus_route(bus, *channel);
        }
        for send in &cart.outputs.sends {
            if let Some(s) = out.state.track_sends.get_mut(send.index) {
                *s = send.clone();
                if let Some(t) = self.state.tracks.get_mut(send.index) {
                    t.mute = send.mute || t.ltc_channel;
                }
            }
        }
        out.state.selected_device_id = cart.outputs.device_id.clone();
        out.state.ltc_out_enabled = cart.outputs.ltc_out;
        out.state.thumper_out_enabled = cart.outputs.thumper_out;
        out.state.slate_on_tracks = to_all;
        out.state.master_mix_db = cart.outputs.master_mix_db;
    }
}

impl DesktopEngine {
    /// The recording drive has brought the settings of another show. The outputs stay as they
    /// are plugged and playing.
    pub fn restore_show(&mut self, cart: &CartSetup) {
        let waiting = self.audio_out.ltc_waiting;
        let mut new = cart.clone();
        new.phones = None;
        new.outputs = OutputSetup {
            sends: cart.outputs.sends.clone(),
            talkback_input: cart.outputs.talkback_input,
            ..self.cart_setup().outputs
        };
        self.restore_cart(&new);
        self.audio_out.ltc_waiting = waiting;
    }
}

/// Save the cart whenever it has changed.
pub fn keep_saved(engine: Arc<Mutex<DesktopEngine>>, mut saved: Option<CartSetup>) {
    keep_doing("cart-save", engine, move |engine| {
        std::thread::sleep(Duration::from_secs(1));
        let cart = |g: MutexGuard<DesktopEngine>| (g.cart_setup(), g.state.show_rev);
        let (now, rev) = cart(lock(engine));
        let keep = |s: &mut AppSettings| {
            // Another drive with another show may have been opened since.
            if show_settings::rev() == rev {
                s.cart = Some(now.clone());
            }
        };
        if saved.as_ref() != Some(&now) && app_settings::update(keep).is_ok() {
            saved = Some(now);
        }
        show_settings::try_again();
        let mut g = lock(engine);
        match app_settings::save_error() {
            Some(e) => g.push_banner(
                "WARNING",
                "SETTINGS_SAVE",
                &format!("SETTINGS ARE NOT SAVED ({e}). A restart brings back the older ones"),
            ),
            None => g.clear_banner("SETTINGS_SAVE"),
        }
        ControlFlow::Continue(())
    });
}

/// Save what changed in the last second, before the program ends.
pub fn save_now(engine: &Mutex<DesktopEngine>) {
    let cart = lock(engine).cart_setup();
    let _ = app_settings::update(|s| s.cart = Some(cart));
}

/// Open the interface the operator last used, and keep trying while it is missing: on a cart
/// the sound card (or a network driver like Dante) is often ready later than the computer.
/// Stops when something is live, or when the operator has chosen something else.
pub async fn reopen_last_interface(
    engine: Arc<Mutex<DesktopEngine>>,
    input: String,
    output: String,
) {
    loop {
        let res =
            reopen_audio_device(Arc::clone(&engine), input.clone(), output.clone(), None).await;
        {
            let mut g = lock(&engine);
            if let Err(e) = &res {
                g.push_banner(
                    "CRITICAL",
                    BANNER_AUDIO_OPEN,
                    &format!("NO AUDIO INPUT: {input} did not open ({e}). Trying again every 3 s, or pick another in Settings"),
                );
            }
            g.bump_state_rev();
        }
        if res.is_ok() {
            return;
        }
        loop {
            let pause = || std::thread::sleep(Duration::from_secs(3));
            if tauri::async_runtime::spawn_blocking(pause).await.is_err()
                || app_settings::load().audio_input_id.as_ref() != Some(&input)
            {
                return;
            }
            let now = |g: MutexGuard<DesktopEngine>| (g.audio.live_active, g.audio.opening);
            match now(lock(&engine)) {
                (false, false) => break,
                (false, true) => {}
                (true, _) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_brings_the_cart_back_with_the_sound_outputs_off() {
        let dir = std::env::temp_dir().join(format!("rr-cart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let folder = dir.display().to_string();
        let mut e = DesktopEngine::with_folders(Some(&folder), None);
        e.set_audio_format(96_000, 32, "29.97 DF").expect("format");
        e.state.pre_roll_secs = 10;
        e.state.tracks[0].name = "BOOM A".into();
        e.state.tracks[5].armed = false;
        e.state.tracks[2].input_source = None;
        e.state.tracks[2].gain_db = -3.0;
        e.state.tracks[2].hpf_hz = 80.0;
        e.state.tracks[3].phase_invert = true;
        e.state.tracks[4].dugan_mode = "AUTO".into();
        e.state.tracks[4].dugan_weight_db = 6.0;
        e.state.tracks[5].dugan_mode = "MANUAL".into();
        let link = |index, on| crate::audio::monitor_commands::TrackDspPatchDto {
            index,
            stereo_linked_next: Some(on),
            ..Default::default()
        };
        e.set_track_dsp(link(0, false)).expect("unlink the mix");
        e.set_track_dsp(link(4, true)).expect("link two lavs");
        assert!(
            e.set_track_dsp(link(14, true)).is_err(),
            "LTC is no partner"
        );
        e.state.hold_tone_on_rec = true;
        e.state.monitor.level_pct = 40;
        e.state.monitor.meter_tap = METER_POST.into();
        e.set_talkback_input(Some(20)).expect("free input");
        e.set_slate_track(Some(9)).expect("slate track");
        let ltc = e
            .state
            .tracks
            .iter()
            .position(|t| t.ltc_channel)
            .expect("ltc");
        e.state.tracks[ltc].input_source = Some(3);
        if let Ok(mut m) = e.audio_out.mixer.lock() {
            m.set_bus_route(7, 2);
            m.state.ltc_out_enabled = true;
            m.state.enabled = true;
            m.state.track_sends[3].ifb_pre = true;
            m.state.private_line_active = true;
            m.state.selected_device_id = Some("out:US16x08".into());
            m.state.track_sends[1].fader_db = -6.0;
            m.state.track_sends[1].mute = true;
        }
        let json = serde_json::to_string(&e.cart_setup()).expect("save");

        let mut e = DesktopEngine::with_folders(Some(&folder), None);
        e.restore_cart(&serde_json::from_str(&json).expect("load"));
        assert_eq!(serde_json::to_string(&e.cart_setup()).expect("again"), json);
        assert_eq!(e.state.fps, "29.97 DF");
        assert_eq!((e.state.sample_rate, e.state.bit_depth), (96_000, 32));
        assert_eq!(e.state.tracks[0].name, "BOOM A");
        assert!(!e.state.tracks[5].armed && e.state.tracks[6].armed);
        assert_eq!(e.ltc_input_channel(), Some(3));
        assert_eq!(
            (e.state.tracks[2].gain_db, e.state.tracks[2].hpf_hz),
            (-3.0, 80.0)
        );
        assert!(e.state.tracks[3].phase_invert && e.state.tracks[4].dugan_mode == "AUTO");
        assert_eq!(e.state.tracks[4].dugan_weight_db, 6.0);
        assert_eq!(e.state.tracks[5].dugan_mode, "MANUAL");
        assert!(!e.state.tracks[0].stereo_linked_next && e.state.tracks[4].stereo_linked_next);
        assert!(e.state.tracks[8].stereo_linked_next, "as it was");
        assert!(e.state.hold_tone_on_rec);
        let old = r#"{"name":"X","autoMix":true}"#;
        let old: TrackSetup = serde_json::from_str(old).expect("file from before");
        assert!(old.auto_mix && old.automix.is_none() && old.stereo_linked_next.is_none());
        assert!(
            e.state.tracks[1].mute && !e.state.tracks[0].mute,
            "a mute shows"
        );
        assert_eq!(e.state.monitor.level_pct, 40);
        let m = e.audio_out.mixer.lock().expect("mixer");
        assert_eq!(m.track_input_source(2), None);
        assert!(m.state.ltc_out_enabled);
        assert!(!m.state.enabled, "sound outputs always start off");
        assert!(!m.state.private_line_active, "the mic always starts closed");
        assert!(m.state.track_sends[3].ifb_pre);
        assert_eq!(m.state.talkback_input, Some(20));
        drop(m);
        assert!(e.audio_out.ltc_waiting, "timecode is to go out again");
        assert_eq!(e.audio.talkback.get(), Some(20));
        assert!(e.state.tracks[9].slate && e.state.tracks.iter().filter(|t| t.slate).count() == 1);
        e.audio.talkback.open(true, false);
        assert!(e.audio.talkback.slate_is_kept(Duration::ZERO));
        assert_eq!(e.state.monitor.meter_tap, METER_POST);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_setup_leaves_working_defaults() {
        let mut e = DesktopEngine::new();
        let before = (e.state.fps.clone(), e.state.sample_rate);
        e.restore_cart(&CartSetup::default());
        assert_eq!((e.state.fps.clone(), e.state.sample_rate), before);
        assert_eq!(e.state.tracks.len(), 16);
        assert!(e.state.tracks[0].armed);
        assert_eq!(e.state.monitor.level_pct, 78, "never silent headphones");
    }
    #[test]
    fn another_output_leaves_the_running_input_alone() {
        let mut e = DesktopEngine::new();
        e.audio.live_active = true;
        e.audio.active_input_id = "Dante".into();
        let shared = Arc::new(Mutex::new(e));
        let pick = |input: &str, output: &str| {
            tauri::async_runtime::block_on(reopen_audio_device(
                Arc::clone(&shared),
                input.into(),
                output.into(),
                None,
            ))
        };
        let list = pick("Dante", "Phones").expect("changed");
        assert_eq!(list.active_output, "Phones");
        assert!(list.live_active, "the input was not closed");
        let health = shared.lock().map(|g| Arc::clone(&g.audio.health));
        let failed = &health.expect("engine").stream_failed;
        failed.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(
            pick("Dante", "Laptop").is_err(),
            "a lost one is opened again"
        );
    }
}

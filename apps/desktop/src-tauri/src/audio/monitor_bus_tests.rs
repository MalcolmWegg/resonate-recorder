//! What reaches the headphones and the mix, through the real output mixer.

use std::f32::consts::TAU;

use super::{MonitorControls, Source};
use crate::audio::bus_matrix::OutputBusMixer;
use crate::audio::monitor_commands::{MonitorPatchDto, TrackDspPatchDto};
use crate::cart::engine_bridge::DesktopEngine;
use crate::cart::types::FullStateDto;

const TONE: f32 = 0.1;

/// Track 1 carries 1 kHz, track 2 carries 3 kHz, both panned to the middle.
struct Cart {
    e: DesktopEngine,
    /// The output keeps a reserve; it is built up once.
    started: bool,
}

/// Level of (1 kHz, 3 kHz) in the left headphone and in Mix L, in dB below the tones.
type Heard = ((f32, f32), (f32, f32));

impl Cart {
    fn new() -> Self {
        let e = DesktopEngine::new();
        if let Ok(mut m) = e.audio_out.mixer.lock() {
            m.state.enabled = true;
            for t in &mut m.state.track_sends {
                t.pan = 0.0;
            }
            for t in 2..16 {
                m.set_track_input_source(t, None);
            }
        }
        Self { e, started: false }
    }

    fn state(&mut self) -> &mut FullStateDto {
        &mut self.e.state
    }

    fn mixer(&self) -> std::sync::MutexGuard<'_, OutputBusMixer> {
        self.e.audio_out.mixer.lock().expect("mixer")
    }

    fn strip(&mut self, patch: TrackDspPatchDto) {
        self.e.set_track_dsp(patch).expect("track");
    }

    fn heard_at(&mut self, freqs: [f32; 2]) -> Heard {
        self.e.publish_monitor();
        let early = if std::mem::replace(&mut self.started, true) {
            0
        } else {
            3
        };
        let mut m = self.mixer();
        let (mut hp, mut mix) = ([[0.0_f32; 2]; 2], [[0.0_f32; 2]; 2]);
        let mut n = 0;
        for block in 0..200 + early {
            let input: Vec<f32> = (0..480)
                .flat_map(|i| {
                    let t = (block * 480 + i) as f32 / 48_000.0;
                    freqs.map(|f| (TAU * (f * t).fract()).sin() * TONE)
                })
                .collect();
            m.push_live_input_at(&input, 2, 48_000);
            if block < early {
                continue;
            }
            let mut out = vec![0.0_f32; 480 * 8];
            m.render_live_block(&mut out, 8, 48_000);
            if block < 100 {
                continue; // filters and gains settle
            }
            for (i, f) in out.as_chunks::<8>().0.iter().enumerate() {
                let t = (block * 480 + i) as f32 / 48_000.0;
                for (k, freq) in freqs.iter().enumerate() {
                    let (s, c) = (TAU * (freq * t).fract()).sin_cos();
                    hp[k][0] += f[0] * s;
                    hp[k][1] += f[0] * c;
                    mix[k][0] += f[2] * s;
                    mix[k][1] += f[2] * c;
                }
                n += 1;
            }
        }
        let db = |v: [f32; 2]| {
            let level = 2.0 * v[0].hypot(v[1]) / n as f32;
            20.0 * (level / TONE).max(1e-4).log10()
        };
        ((db(hp[0]), db(hp[1])), (db(mix[0]), db(mix[1])))
    }

    fn heard(&mut self) -> Heard {
        self.heard_at([1_000.0, 3_000.0])
    }
}

#[track_caller]
fn near(got: (f32, f32), want: (f32, f32)) {
    let ok = |g: f32, w: f32| (g - w).abs() < 0.3 || (g < -60.0 && w < -60.0);
    assert!(
        ok(got.0, want.0) && ok(got.1, want.1),
        "{got:?}, wanted {want:?}"
    );
}

const OFF: f32 = -80.0;
/// A centred track sits 3 dB down on each side; the headphone level starts at 78 %.
const MIX: f32 = -3.01;
const HP: f32 = MIX - 2.16;

#[test]
fn solo_and_pfl_change_the_headphones_and_never_the_mix() {
    let mut c = Cart::new();
    let both = (MIX, MIX);
    let (hp, mix) = c.heard();
    near(hp, (HP, HP));
    near(mix, both);

    c.state().tracks[0].solo = true;
    let (hp, mix) = c.heard();
    near(hp, (HP, OFF));
    near(mix, both);

    c.state().tracks[0].solo = false;
    c.state().tracks[1].pfl = true;
    c.mixer().state.track_sends[1].mute = true;
    let (hp, mix) = c.heard();
    near(hp, (OFF, HP));
    near(mix, (MIX, OFF));
}

#[test]
fn dim_level_and_source_act_on_the_headphones_only() {
    let mut c = Cart::new();
    c.e.set_monitor(MonitorPatchDto {
        dim: Some(true),
        level_pct: Some(100),
        ..Default::default()
    });
    let (hp, mix) = c.heard();
    near(hp, (MIX - 20.0, MIX - 20.0));
    near(mix, (MIX, MIX));

    c.e.set_monitor(MonitorPatchDto {
        source: Some("PLAYBACK".into()),
        ..Default::default()
    });
    let (hp, mix) = c.heard();
    near(hp, (OFF, OFF));
    near(mix, (MIX, MIX));
}

#[test]
fn gain_phase_and_low_cut_reach_phones_and_mix() {
    let mut c = Cart::new();
    c.strip(TrackDspPatchDto {
        index: 0,
        gain_db: Some(6.0),
        ..Default::default()
    });
    c.strip(TrackDspPatchDto {
        index: 1,
        hpf_hz: Some(80.0),
        ..Default::default()
    });
    let (hp, mix) = c.heard_at([1_000.0, 40.0]);
    near(hp, (HP + 6.0, HP - 12.3));
    near(mix, (MIX + 6.0, MIX - 12.3));

    // The same microphone on two tracks, one flipped: nothing is left.
    let mut c = Cart::new();
    c.mixer().set_track_input_source(1, Some(0));
    c.strip(TrackDspPatchDto {
        index: 1,
        phase_invert: Some(true),
        ..Default::default()
    });
    near(c.heard().1, (OFF, OFF));
}

#[test]
fn the_limiter_holds_the_mix_below_full_scale() {
    let peak = |limiter: bool| {
        let mut c = Cart::new();
        c.e.set_monitor(MonitorPatchDto {
            mix_limiter_enabled: Some(limiter),
            ..Default::default()
        });
        c.e.publish_monitor();
        let mut m = c.mixer();
        for _ in 0..4 {
            m.push_live_input_at(&[0.9; 960], 2, 48_000);
        }
        let mut out = vec![0.0_f32; 480 * 8];
        m.render_live_block(&mut out, 8, 48_000);
        out.as_chunks::<8>()
            .0
            .iter()
            .fold(0.0_f32, |p, f| p.max(f[2]))
    };
    assert!((peak(true) - 0.891).abs() < 0.001, "{}", peak(true));
    assert!(peak(false) > 0.99);
}

#[test]
fn the_automixer_turns_the_quiet_track_down_and_says_so() {
    let mut c = Cart::new();
    for index in 0..2 {
        c.strip(TrackDspPatchDto {
            index,
            dugan_mode: Some("AUTO".into()),
            ..Default::default()
        });
    }
    let (_, mix) = c.heard();
    near(mix, (MIX - 6.0, MIX - 6.0));
    c.strip(TrackDspPatchDto {
        index: 1,
        gain_db: Some(-24.0),
        ..Default::default()
    });
    let (_, mix) = c.heard();
    assert!(mix.0 > MIX - 1.0, "the talker stays up: {mix:?}");
    c.e.publish_monitor();
    assert!(c.state().tracks[1].dugan_gr_db < -15.0);
    assert_eq!(c.state().tracks[5].dugan_gr_db, 0.0, "not on the automixer");
}

#[test]
fn listening_to_a_muted_track_never_changes_the_automix() {
    let mut c = Cart::new();
    for index in 0..2 {
        c.strip(TrackDspPatchDto {
            index,
            dugan_mode: Some("AUTO".into()),
            ..Default::default()
        });
    }
    c.mixer().state.track_sends[1].mute = true;
    near(c.heard().1, (MIX, OFF));
    c.state().tracks[1].pfl = true;
    let (hp, mix) = c.heard();
    near(hp, (OFF, HP));
    near(mix, (MIX, OFF));
}

#[test]
fn the_hold_tone_box_reaches_the_recorder() {
    let mut c = Cart::new();
    let patch = serde_json::from_str(r#"{"holdToneOnRec":true}"#).expect("patch");
    c.e.set_monitor(patch);
    assert!(c.e.state.hold_tone_on_rec);
}

#[test]
fn timecode_is_never_heard() {
    let mut c = Cart::new();
    c.state().tracks[1].ltc_channel = true;
    c.state().tracks[1].solo = true;
    let (hp, mix) = c.heard();
    near(hp, (HP, OFF));
    near(mix, (MIX, OFF));
}

#[test]
fn a_fresh_cart_listens_to_the_mix() {
    let c = MonitorControls::of(&DesktopEngine::new().state);
    assert_eq!((c.source, c.level, c.limiter), (Source::Mix, 0.78, true));
}

/// Levels of (MIX L, IFB 1) with track 1 alone sounding.
fn mix_and_ifb(c: &mut Cart) -> (f32, f32) {
    c.e.publish_monitor();
    let mut m = c.mixer();
    let mut out = vec![0.0_f32; 480 * 8];
    for _ in 0..8 {
        let block: Vec<f32> = [TONE, 0.0].repeat(480);
        m.push_live_input_at(&block, 2, 48_000);
        m.render_live_block(&mut out, 8, 48_000);
    }
    let db = |ch: usize| 20.0 * (out[479 * 8 + ch] / TONE).max(1e-4).log10();
    (db(2), db(4))
}

#[test]
fn a_pre_fader_feed_ignores_the_fader_but_never_a_mute() {
    let mut c = Cart::new();
    let send = |c: &Cart, fader: f32, pre: bool, mute: bool| {
        let mut m = c.mixer();
        let s = &mut m.state.track_sends[0];
        (s.fader_db, s.ifb_pre, s.mute) = (fader, pre, mute);
    };
    send(&c, -12.0, false, false);
    near(mix_and_ifb(&mut c), (MIX - 12.0, -12.0));
    send(&c, -12.0, true, false);
    near(mix_and_ifb(&mut c), (MIX - 12.0, 0.0));
    send(&c, -96.0, true, false);
    near(mix_and_ifb(&mut c), (OFF, 0.0));
    send(&c, -96.0, false, false);
    near(mix_and_ifb(&mut c), (OFF, OFF));
    send(&c, 0.0, true, true);
    near(mix_and_ifb(&mut c), (OFF, OFF));
}

/// Track 1's meter, given `input` as the loudest sample that came in.
fn meter(c: &mut Cart, input: f32) -> (f32, bool) {
    c.e.audio.live_active = true;
    c.e.audio.active_channels = 2;
    // Two samples, so the meter's DC blocker does not matter.
    c.e.audio
        .tap
        .push_interleaved_f32(&[0.0, 0.0, input, 0.0], 2);
    c.e.meters.set_ballistics(120.0, 0.0);
    let f = c.e.tick_meters();
    assert!((f.input_peaks_dbfs[0] - 20.0 * input.log10()).abs() < 0.1);
    (f.peaks_dbfs[0], f.clipped[0])
}

#[test]
fn a_silent_input_is_known_to_be_silent() {
    let mut c = Cart::new();
    meter(&mut c, 0.1);
    assert!((c.e.meters.input_peaks()[0] + 20.0).abs() < 0.1);
    c.e.meters.set_ballistics(120.0, 0.0);
    let mut shown = 0.0;
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(110));
        // As much as really comes in: the DC blocker rings on for a few hundredths of a second.
        c.e.audio.tap.push_interleaved_f32(&[0.0; 9600], 2);
        shown = c.e.tick_meters().input_peaks_dbfs[0];
    }
    assert_eq!(shown, -60.0, "where the meter ends");
    let exact = c.e.meters.input_peaks()[0];
    assert!(exact < -90.0, "{exact}");
}

#[test]
fn post_fader_meters_show_the_mix_level_and_still_warn_of_a_clipped_recording() {
    // Outputs off: worked out from the strip.
    let mut c = Cart::new();
    c.mixer().state.enabled = false;
    c.mixer().state.track_sends[0].fader_db = -20.0;
    assert_eq!(meter(&mut c, 0.1).0.round(), -20.0, "the recorded input");
    let mut c = Cart::new();
    c.mixer().state.enabled = false;
    c.mixer().state.track_sends[0].fader_db = -20.0;
    c.e.set_monitor(MonitorPatchDto {
        meter_tap: Some("POST_FADER".into()),
        ..Default::default()
    });
    assert_eq!(meter(&mut c, 0.1).0.round(), -40.0, "after the fader");
    let (level, clipped) = meter(&mut c, 1.0);
    assert!(level < -19.0 && clipped, "{level} {clipped}");

    // Outputs on: measured, low cut included.
    let mut c = Cart::new();
    c.mixer().state.track_sends[0].fader_db = -20.0;
    c.e.set_monitor(MonitorPatchDto {
        meter_tap: Some("POST_FADER".into()),
        ..Default::default()
    });
    mix_and_ifb(&mut c);
    assert_eq!(meter(&mut c, 1.0).0.round(), -40.0);
    assert!(
        c.e.tick_meters().bus_peaks_dbfs[2] > -50.0,
        "the MIX L meter moves"
    );
}

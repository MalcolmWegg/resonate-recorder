//! SLATE and PRIVATE LINE through the real output mixer.

use super::*;
use crate::audio::bus_matrix::{BUS_IFB_2, OUTPUT_BUS_COUNT};

const MIC: usize = 20;
const VOICE: f32 = 0.5;

/// Outputs on, every bus on an output of its own, the mic on IN 21, no other sound.
fn cart() -> DesktopEngine {
    let mut e = DesktopEngine::new();
    e.audio.live_active = true;
    e.audio.active_channels = 24;
    e.set_talkback_input(Some(MIC)).expect("free input");
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        m.state.enabled = true;
    }
    e
}

/// Loudest sample on each of 8 outputs while the mixer talks, once everything has settled.
fn heard(e: &DesktopEngine) -> [f32; OUTPUT_BUS_COUNT] {
    let mut m = e.audio_out.mixer.lock().expect("mixer");
    let mut block = vec![0.0_f32; 480 * 24];
    for frame in block.as_chunks_mut::<24>().0 {
        frame[MIC] = VOICE;
    }
    let mut out = vec![0.0_f32; 480 * 8];
    let mut loudest = [0.0_f32; 8];
    for round in 0..12 {
        m.push_live_input(&block, 24);
        m.render_live_block(&mut out, 8, 48_000);
        if round < 6 {
            continue;
        }
        for f in out.as_chunks::<8>().0 {
            for (l, s) in loudest.iter_mut().zip(f) {
                *l = l.max(s.abs());
            }
        }
    }
    loudest
}

/// Digital silence on every output but these.
#[track_caller]
fn only_on(levels: [f32; 8], outs: &[usize]) {
    for (i, l) in levels.iter().enumerate() {
        if outs.contains(&i) {
            assert!(*l > 0.1, "OUT {} should carry the voice: {levels:?}", i + 1);
        } else {
            assert_eq!(*l, 0.0, "OUT {} must be silent: {levels:?}", i + 1);
        }
    }
}

#[test]
fn a_private_line_reaches_the_boom_op_and_nobody_else() {
    let mut e = cart();
    only_on(heard(&e), &[]);
    e.set_talk(TalkKey::PrivateLine, true).expect("opens");
    only_on(heard(&e), &[BUS_IFB_2]);
    // Not even with everything soloed and the headphones on the solo bus.
    e.state.tracks.iter_mut().for_each(|t| t.pfl = true);
    e.publish_monitor();
    only_on(heard(&e), &[BUS_IFB_2]);
    e.set_talk(TalkKey::PrivateLine, false).expect("closes");
    only_on(heard(&e), &[]);
}

#[test]
fn a_slate_goes_to_phones_mix_and_both_ifbs_and_takes_over_from_the_private_line() {
    let mut e = cart();
    e.set_talk(TalkKey::PrivateLine, true).expect("opens");
    e.set_talk(TalkKey::Slate, true).expect("opens");
    assert!(!e.state.monitor.private_line_active);
    only_on(heard(&e), &[0, 1, 2, 3, 4, 5]);
    e.toggle_talk(TalkKey::PrivateLine).expect("opens");
    assert!(!e.state.monitor.slate_active && e.state.monitor.private_line_active);
    only_on(heard(&e), &[BUS_IFB_2]);
}

#[test]
fn a_private_line_is_refused_where_others_would_hear_it_or_nobody() {
    let refused = |change: fn(&mut DesktopEngine), why: &str| {
        let mut e = cart();
        change(&mut e);
        let err = e.set_talk(TalkKey::PrivateLine, true).expect_err(why);
        assert!(err.contains(why), "{err}");
        assert!(!e.audio_out.snapshot().private_line_active);
    };
    let route = |e: &mut DesktopEngine, bus, out| {
        e.audio_out
            .mixer
            .lock()
            .expect("mixer")
            .set_bus_route(bus, out);
    };
    refused(|e| e.audio.live_active = false, "no audio interface");
    refused(|e| e.audio.active_channels = 8, "has 8 inputs");
    refused(
        |e| e.set_talkback_input(None).expect("none"),
        "no talkback mic",
    );
    refused(|e| drop(e.audio_out.turn_off()), "HW OUT is off");
    let mut e = cart();
    route(&mut e, BUS_IFB_2, 0);
    assert!(e.set_talk(TalkKey::PrivateLine, true).is_err(), "unpatched");
    route(&mut e, BUS_IFB_2, 3);
    let err = e.set_talk(TalkKey::PrivateLine, true).expect_err("shared");
    assert!(err.contains("MIX L"), "{err}");

    // Patched together with the mix while the mic is open: it closes at once.
    let mut e = cart();
    e.set_talk(TalkKey::PrivateLine, true).expect("opens");
    route(&mut e, 2, BUS_IFB_2 as u16 + 1);
    assert!(!e.audio_out.snapshot().private_line_active);
    // Even if the switch were still on, nothing is let through.
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        m.state.private_line_active = true;
    }
    only_on(heard(&e), &[]);
}

#[test]
fn the_mic_and_the_tracks_never_share_an_input() {
    let mut e = cart();
    let err = e.patch_track(4, Some(MIC)).expect_err("reserved");
    assert!(err.contains("talkback mic"), "{err}");
    assert_eq!(e.state.tracks[4].input_source, Some(4), "patch unchanged");
    let err = e.set_talkback_input(Some(4)).expect_err("in use");
    assert!(err.contains("LAV 1"), "{err}");
    assert_eq!(e.audio.talkback.get(), Some(MIC));
    e.patch_track(4, None).expect("unpatch");
    e.set_talkback_input(Some(4)).expect("free now");
    e.patch_track(4, Some(MIC)).expect("no longer reserved");
    // Whatever a damaged setup says, the mic is not part of the programme.
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        m.state.talkback_input = Some(MIC);
    }
    only_on(heard(&e), &[]);
}

#[test]
fn a_slate_is_a_tone_without_a_mic_and_refused_when_the_chosen_mic_is_gone() {
    let mut e = cart();
    e.audio.live_active = false;
    let err = e.set_talk(TalkKey::Slate, true).expect_err("mic gone");
    assert!(err.contains("no audio interface"), "{err}");
    e.set_talkback_input(None).expect("none");
    e.set_talk(TalkKey::Slate, true).expect("tone");
    let levels = heard(&e);
    assert!(levels[2] > 0.05 && levels[5] > 0.05, "{levels:?}");
}

#[test]
fn patching_others_onto_the_open_private_line_lets_nothing_slip_out() {
    let mut e = cart();
    e.set_talk(TalkKey::PrivateLine, true).expect("opens");
    heard(&e); // fully open
    let mut m = e.audio_out.mixer.lock().expect("mixer");
    m.set_bus_route(2, BUS_IFB_2 as u16 + 1); // MIX L onto the boom op's output
    let mut block = vec![0.0_f32; 480 * 24];
    for frame in block.as_chunks_mut::<24>().0 {
        frame[MIC] = VOICE;
    }
    m.push_live_input(&block, 24);
    let mut out = vec![0.0_f32; 480 * 8];
    m.render_live_block(&mut out, 8, 48_000);
    assert!(out.iter().all(|s| *s == 0.0));
}

#[test]
fn the_keys_go_dark_when_the_input_of_the_mic_is_gone() {
    let gone: [fn(&mut DesktopEngine); 2] = [
        |e| e.audio.active_channels = 8, // another interface, IN 21 does not exist
        |e| e.audio.stop_stream(),
    ];
    for lose in gone {
        let mut e = cart();
        e.set_talk(TalkKey::PrivateLine, true).expect("opens");
        e.publish_monitor();
        let rev = e.state_rev;
        lose(&mut e);
        e.publish_monitor();
        assert!(!e.state.monitor.private_line_active);
        assert!(!e.audio_out.snapshot().private_line_active);
        assert_ne!(e.state_rev, rev, "the key on screen must go dark");
    }
}

#[test]
fn an_output_that_stopped_is_shown_until_it_plays_again() {
    use crate::audio::monitor_commands::BANNER_HW_OUT;
    let mut e = DesktopEngine::new();
    let output = |e: &DesktopEngine, plays: bool| {
        let mut m = e.audio_out.mixer.lock().expect("mixer");
        m.state.enabled = true;
        m.state.live_stream_active = plays;
        m.state.status_message = "HW OUT stopped, trying again: unplugged".into();
    };
    let banner = |e: &DesktopEngine| {
        let mut all = e.state.banners.iter();
        all.find(|b| b.code == BANNER_HW_OUT)
            .map(|b| b.message.clone())
    };
    output(&e, true);
    e.publish_monitor();
    assert_eq!(banner(&e), None);
    let rev = e.state_rev;
    output(&e, false);
    e.publish_monitor();
    assert!(banner(&e).is_some_and(|m| m.contains("unplugged")));
    assert_ne!(e.state_rev, rev, "the HW OUT key must change too");
    output(&e, true);
    e.publish_monitor();
    assert_eq!(banner(&e), None);
}

#[test]
fn turning_the_outputs_off_closes_the_mic() {
    let mut e = cart();
    e.set_talk(TalkKey::PrivateLine, true).expect("opens");
    e.publish_monitor();
    let rev = e.state_rev;
    e.publish_monitor();
    assert_eq!(e.state_rev, rev, "nothing new to show");
    e.audio_out.turn_off();
    e.publish_monitor();
    assert!(!e.state.monitor.private_line_active);
    assert_ne!(e.state_rev, rev, "the key on screen must go dark");
}

#[test]
fn one_track_records_slate_and_goes_with_the_mic() {
    let mut e = cart();
    let kept = |e: &DesktopEngine| {
        e.audio.talkback.open(true, false);
        let kept = e.audio.talkback.slate_is_kept(std::time::Duration::ZERO);
        e.audio.talkback.open(false, false);
        kept
    };
    assert!(!kept(&e), "off as delivered");
    let ltc = e.state.tracks.iter().position(|t| t.ltc_channel);
    assert!(e.set_slate_track(ltc).is_err() && e.set_slate_track(Some(99)).is_err());
    e.state.tracks[9].armed = false;
    e.set_slate_track(Some(9)).expect("chosen");
    let t = &e.state.tracks[9];
    assert_eq!((t.name.as_str(), t.input_source), ("SLATE", Some(MIC)));
    assert!(t.slate && t.armed && kept(&e));
    // Heard as before, and the track itself adds nothing to it.
    only_on(heard(&e), &[]);
    e.set_talk(TalkKey::PrivateLine, true).expect("opens");
    only_on(heard(&e), &[BUS_IFB_2]);
    e.set_talk(TalkKey::PrivateLine, false).expect("closes");

    e.set_talkback_input(Some(21)).expect("another input");
    assert_eq!(e.state.tracks[9].input_source, Some(21));
    e.set_slate_track(Some(8)).expect("another track");
    assert!(!e.state.tracks[9].slate && e.state.tracks[9].input_source.is_none());
    e.patch_track(8, Some(8)).expect("back to its input");
    assert!(!e.state.tracks[8].slate && !kept(&e));
    e.set_slate_track(Some(8)).expect("chosen");
    e.set_talkback_input(None).expect("no mic");
    assert!(!e.state.tracks[8].slate && e.state.tracks[8].input_source.is_none());
    assert!(e.set_slate_track(Some(8)).is_err(), "nothing to record");
}

#[test]
fn slate_goes_to_its_track_while_the_outputs_are_off() {
    let mut e = cart();
    drop(e.audio_out.turn_off());
    let err = e
        .set_talk(TalkKey::Slate, true)
        .expect_err("nobody hears it");
    assert!(err.contains("HW OUT is off"), "{err}");
    e.set_slate_track(Some(9)).expect("slate track");
    e.set_talk(TalkKey::Slate, true)
        .expect("the track hears it");
    assert!(e.audio_out.snapshot().slate_active);
    e.set_talk(TalkKey::PrivateLine, true).expect_err("nobody");
}

#[test]
fn slate_on_all_tracks_and_the_beep_need_somebody_who_records_or_hears_them() {
    let mut e = cart();
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        m.state.enabled = false;
    }
    assert!(e.set_talk(TalkKey::Slate, true).is_err());
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        m.state.slate_on_tracks = true;
    }
    e.state.tracks.iter_mut().for_each(|t| t.armed = false);
    assert!(
        e.set_talk(TalkKey::Slate, true).is_err(),
        "no track is armed"
    );
    e.state.tracks[2].armed = true;
    assert!(e.set_talk(TalkKey::Slate, true).is_ok());
    // Kept for the next start.
    let cart = e.cart_setup();
    assert!(cart.outputs.slate_on_tracks);
    let mut next = DesktopEngine::new();
    next.restore_cart(&cart);
    assert!(next.audio_out.snapshot().slate_on_tracks);
    assert!(next.sync_beep().is_err(), "no interface");
    assert!(e.sync_beep().is_ok());
}

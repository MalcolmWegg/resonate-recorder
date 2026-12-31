use super::*;
use crate::audio::bus_matrix_types::TrackMixSendPatchDto;
use crate::cart::types::UiTransportState;

#[test]
fn sixty_four_tracks_can_all_be_recorded_and_come_back_after_a_restart() {
    let mut e = DesktopEngine::new();
    e.state.tracks[3].name = "BOOM X".into();
    e.set_track_count(64).expect("64");
    assert_eq!(e.state.tracks.len(), 64);
    assert_eq!(e.state.tracks[3].name, "BOOM X", "the first ones stay");
    for (i, t) in e.state.tracks.iter().enumerate().skip(16) {
        assert_eq!((t.index, t.number, t.input_source), (i, i + 1, Some(i)));
        assert_eq!(t.name, format!("TRACK {}", i + 1));
        assert!(!t.armed);
    }
    e.set_timecode_track(false).expect("a normal track");
    let all = [true; 64];
    e.sync_tracks(&all, &[], &[]).expect("arm");
    assert_eq!(e.state.tracks.iter().filter(|t| t.armed).count(), 64);
    assert_eq!(e.ltc_input_channel(), None);
    let bytes = e.recording_bytes_per_sec();
    assert_eq!(bytes, 64 * 48_000 * 3);
    e.state.tracks[63].name = "LAST".into();
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        assert!(!m.state.track_sends[15].mute, "heard like the others");
        assert_eq!(m.track_input_source(63), Some(63));
        m.apply_track_send(&TrackMixSendPatchDto {
            index: 63,
            fader_db: Some(-9.0),
            ..Default::default()
        });
    }
    let json = serde_json::to_string(&e.cart_setup()).expect("save");

    let mut e = DesktopEngine::new();
    e.restore_cart(&serde_json::from_str(&json).expect("load"));
    assert_eq!(serde_json::to_string(&e.cart_setup()).expect("again"), json);
    assert_eq!(e.state.tracks.iter().filter(|t| t.armed).count(), 64);
    assert_eq!(e.state.tracks[63].name, "LAST");
    assert_eq!(e.state.tracks[15].name, "TRACK 16");
    let sends = e.audio_out.snapshot().track_sends;
    assert_eq!((sends.len(), sends[63].fader_db), (64, -9.0));
}

#[test]
fn the_last_input_is_heard_with_64_tracks() {
    let mut e = DesktopEngine::new();
    e.set_track_count(64).expect("64");
    let mut mixer = e.audio_out.mixer.lock().expect("mixer");
    mixer.state.enabled = true;
    let mut input = vec![0.0_f32; 64 * 4_800];
    input
        .iter_mut()
        .skip(63)
        .step_by(64)
        .for_each(|s| *s = 0.25);
    // As from a sound card, 60 frames at a time.
    for block in input.chunks(64 * 60) {
        mixer.push_live_input(block, 64);
    }
    let mut out = vec![0.0_f32; 16 * 512];
    mixer.render_live_block(&mut out, 16, 48_000);
    assert!(out.iter().any(|s| s.abs() > 0.05), "input 64 is in the mix");
}

#[test]
fn fewer_tracks_take_the_last_ones_away() {
    let mut e = DesktopEngine::new();
    e.set_track_count(48).expect("48");
    e.state.tracks[31].stereo_linked_next = true;
    e.set_track_count(32).expect("32");
    assert_eq!(e.state.tracks.len(), 32);
    assert!(
        !e.state.tracks[31].stereo_linked_next,
        "its partner is gone"
    );
    assert_eq!(e.audio_out.snapshot().track_sends.len(), 32);
    assert!(e.tick_meters().peaks_dbfs.len() == 32);
}

#[test]
fn what_would_harm_a_take_or_the_slate_is_refused() {
    let mut e = DesktopEngine::new();
    for wrong in [0, 1, 17, 65, 512] {
        assert!(e.set_track_count(wrong).is_err());
    }
    e.set_track_count(32).expect("32");
    e.state.tracks[20].slate = true;
    assert!(e.set_track_count(16).is_err(), "it records SLATE");
    e.state.tracks[20].slate = false;
    e.state.transport = UiTransportState::Recording;
    assert!(e.set_track_count(64).is_err());
    assert!(e.set_timecode_track(false).is_err());
    assert_eq!(e.state.tracks.len(), 32);
}

#[test]
fn the_talkback_mic_feeds_no_new_track() {
    let mut e = DesktopEngine::new();
    e.set_talkback_input(Some(40)).expect("free input");
    e.set_track_count(64).expect("64");
    assert_eq!(e.state.tracks[40].input_source, None);
    assert_eq!(e.state.tracks[41].input_source, Some(41));
}

#[test]
fn the_timecode_track_comes_back_as_it_was() {
    let mut e = DesktopEngine::new();
    let before = serde_json::to_string(&e.state.tracks).expect("tracks");
    e.set_timecode_track(false).expect("off");
    e.state.tracks[15].armed = true;
    e.set_timecode_track(true).expect("on");
    assert_eq!(serde_json::to_string(&e.state.tracks).expect("t"), before);
    assert_eq!(e.ltc_input_channel(), Some(15));
}

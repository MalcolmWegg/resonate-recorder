use super::*;

fn cart() -> DesktopEngine {
    let mut e = DesktopEngine::with_folders(None, None);
    e.state.tracks[0].name = "ANNA".into();
    e.state.tracks[0].armed = true;
    e.state.tracks[0].gain_db = 6.0;
    e.patch_track(0, Some(4)).expect("patch");
    e.state.tracks[1].name = "BOOM".into();
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        m.state.track_sends[0].fader_db = -3.0;
    }
    e
}

fn change(e: &mut DesktopEngine) {
    for i in [0, 1] {
        e.state.tracks[i].name = format!("OTHER {i}");
        e.state.tracks[i].armed = false;
        e.state.tracks[i].gain_db = 0.0;
        e.patch_track(i, Some(9 + i)).expect("patch");
    }
    if let Ok(mut m) = e.audio_out.mixer.lock() {
        m.state.track_sends[0].fader_db = 0.0;
    }
}

#[test]
fn a_recall_brings_the_tracks_back_and_undo_takes_it_back() {
    let mut e = cart();
    let cast_a = e.snapshot();
    change(&mut e);
    let cast_b = e.snapshot();
    assert_ne!(cast_a, cast_b);
    let done = e.recall(&cast_a, &RecallSafe::default()).expect("recall");
    assert_eq!((e.snapshot(), done.left.len()), (cast_a, 0));
    e.recall(&done.before, &RecallSafe::default())
        .expect("undo");
    assert_eq!(e.snapshot(), cast_b);
}

#[test]
fn recall_safe_leaves_alone_what_it_says() {
    let cast_a = cart().snapshot();
    let row = |safe: RecallSafe| {
        let mut e = cart();
        change(&mut e);
        e.recall(&cast_a, &safe).expect("recall");
        let t = &e.state.tracks[0];
        let send = e.snapshot().sends[0].fader_db;
        (t.name.clone(), t.input_source, t.gain_db, send)
    };
    let all = RecallSafe::default;
    let names = RecallSafe {
        names: true,
        ..all()
    };
    let inputs = RecallSafe {
        inputs: true,
        ..all()
    };
    let sound = RecallSafe {
        sound: true,
        ..all()
    };
    let track = RecallSafe {
        tracks: vec![0],
        ..all()
    };
    assert_eq!(row(names), ("OTHER 0".into(), Some(4), 6.0, -3.0));
    assert_eq!(row(inputs), ("ANNA".into(), Some(9), 6.0, -3.0));
    assert_eq!(row(sound), ("ANNA".into(), Some(4), 0.0, 0.0));
    assert_eq!(row(track), ("OTHER 0".into(), Some(9), 0.0, 0.0));
}

#[test]
fn the_timecode_track_and_the_talkback_mic_stay_as_they_are() {
    let mut e = cart();
    let ltc = e
        .state
        .tracks
        .iter()
        .position(|t| t.ltc_channel)
        .expect("ltc");
    let mut snap = e.snapshot();
    snap.tracks[ltc].name = "NOT TC".into();
    snap.tracks[ltc].armed = true;
    snap.tracks[2].input_source = Some(30);
    e.set_talkback_input(Some(30)).expect("free input");
    let before = format!("{:?}", e.state.tracks[ltc]);
    let done = e.recall(&snap, &RecallSafe::default()).expect("recall");
    assert_eq!(format!("{:?}", e.state.tracks[ltc]), before);
    assert_ne!(e.state.tracks[2].input_source, Some(30));
    assert_eq!(done.left.len(), 1, "{:?}", done.left);
}

#[test]
fn an_empty_one_is_refused() {
    assert!(cart()
        .recall(&Snapshot::default(), &RecallSafe::default())
        .is_err());
}

use rr_control::{
    encode_mmc_sysex, ControlAction, MackieSurface, MidiBindingKey, MidiMessage, MidiRouter,
    MmcCommand, RemoteKey, StripState, SurfaceState,
};

fn pressed(router: &mut MidiRouter, raw: &[u8]) -> Option<ControlAction> {
    router.handle_bytes(raw).expect("a MIDI message").action
}

#[test]
fn machine_control_rolls_and_stops() {
    let mut r = MidiRouter::default();
    for (command, action) in [
        (MmcCommand::RecordStrobe, ControlAction::Record),
        (MmcCommand::Stop, ControlAction::Stop),
        (MmcCommand::RecordExit, ControlAction::Stop),
    ] {
        let raw = encode_mmc_sysex(0x7F, command);
        assert_eq!(pressed(&mut r, &raw), Some(action));
    }
}

#[test]
fn a_taught_button_presses_once_and_lets_go() {
    let mut r = MidiRouter::default();
    r.learn(Some(RemoteKey::Slate));
    // The button that is let go after opening the menu is not the one to teach.
    assert!(r
        .handle_bytes(&[0x80, 60, 0])
        .expect("off")
        .learned
        .is_none());
    let learned = r.handle_bytes(&[0xB2, 64, 127]).expect("on").learned;
    let on = MidiBindingKey::ControlChange {
        channel: 2,
        controller: 64,
    };
    assert_eq!(learned.map(|k| (k.on, k.key)), Some((on, RemoteKey::Slate)));

    let slate = |active| Some(ControlAction::SlatePtt { active });
    assert_eq!(pressed(&mut r, &[0xB2, 64, 0]), slate(false));
    assert_eq!(pressed(&mut r, &[0xB2, 64, 127]), slate(true));
    assert_eq!(pressed(&mut r, &[0xB2, 64, 0]), slate(false));
    assert_eq!(pressed(&mut r, &[0xB2, 64, 100]), slate(true));
    // The plug is pulled while the mic is open.
    assert_eq!(r.let_go(), [ControlAction::SlatePtt { active: false }]);
    assert!(r.let_go().is_empty());

    r.learn(Some(RemoteKey::Circle));
    assert!(r
        .handle_bytes(&[0x91, 20, 90])
        .expect("on")
        .learned
        .is_some());
    assert_eq!(pressed(&mut r, &[0x91, 20, 0]), None);
    assert_eq!(
        pressed(&mut r, &[0x91, 20, 90]),
        Some(ControlAction::MarkCircle)
    );
    // Turning a knob that was taught is one press, not fifty.
    r.learn(Some(RemoteKey::Record));
    assert!(r
        .handle_bytes(&[0xB0, 7, 70])
        .expect("on")
        .learned
        .is_some());
    let turns = (0..=127).filter(|v| pressed(&mut r, &[0xB0, 7, *v]).is_some());
    assert_eq!(turns.count(), 2, "in the middle, and at the end of the way");
    // Taught again: the old button does nothing any more.
    r.learn(Some(RemoteKey::Record));
    assert!(r.handle_bytes(&[0x90, 1, 1]).expect("on").learned.is_some());
    assert_eq!(r.keys().len(), 3);
    assert_eq!(pressed(&mut r, &[0xB0, 7, 0]), None);
    assert_eq!(pressed(&mut r, &[0xB0, 7, 127]), None);
}

fn cart(tracks: usize) -> SurfaceState {
    let strip = |i: usize| StripState {
        name: format!("Boom{i}é long"),
        armed: true,
        ..StripState::default()
    };
    SurfaceState {
        recording: false,
        timecode: "01:23:45:12".into(),
        strips: (0..tracks).map(strip).collect(),
    }
}

fn note(note: u8) -> MidiMessage {
    MidiMessage::NoteOn {
        channel: 0,
        note,
        velocity: 127,
    }
}

#[test]
fn a_surface_shows_the_cart_and_its_keys_turn_over() {
    let (mut m, mut s) = (MackieSurface::default(), cart(20));
    let all = m.feedback(&s, 0);
    let has = |all: &[Vec<u8>], x: &[u8]| all.iter().any(|p| p.as_slice() == x);
    assert!(has(&all, &[0x90, 0x5D, 0x7F]), "STOP is lit");
    assert!(has(&all, &[0x90, 0x5F, 0]));
    assert!(has(&all, b"\xF0\0\0\x66\x14\x12\0Boom0? \xF7"));
    // From the right: frames in a group of three, then seconds, minutes, hours.
    let time: Vec<u8> = all.iter().filter(|p| p[0] == 0xB0).map(|p| p[2]).collect();
    assert_eq!(time, b"21 543210 ");
    assert!(m.feedback(&s, 100).is_empty(), "nothing has changed");
    s.recording = true;
    assert_eq!(
        m.feedback(&s, 200),
        [vec![0x90, 0x5F, 0x7F], vec![0x90, 0x5D, 0]]
    );

    let arm = |track, armed| Some(ControlAction::SetTrackArm { track, armed });
    assert_eq!(m.handle(&note(2), &s, 0), arm(2, false));
    s.strips[2].armed = false;
    assert_eq!(m.handle(&note(2), &s, 0), arm(2, true));
    assert_eq!(
        m.handle(&note(0x11), &s, 0),
        Some(ControlAction::SetTrackMute {
            track: 1,
            mute: true
        })
    );
    // The next eight, then the last eight: never past the end.
    assert_eq!(m.handle(&note(0x2F), &s, 0), None);
    assert_eq!(m.handle(&note(0), &s, 0), arm(8, false));
    assert_eq!(m.handle(&note(0x2F), &s, 0), None);
    assert_eq!(m.first_track(), 12);
    let names = m.feedback(&s, 300);
    assert!(has(&names, b"\xF0\0\0\x66\x14\x12\0Boom12 \xF7"));
    m.forget();
    assert_eq!(m.feedback(&s, 300).len(), all.len(), "plugged in again");
}

#[test]
fn a_fader_goes_where_the_cart_is_but_never_against_the_hand() {
    let (mut m, mut s) = (MackieSurface::default(), cart(8));
    m.feedback(&s, 0);
    let bend = |value| MidiMessage::PitchBend { channel: 3, value };
    let to = |a: Option<ControlAction>| match a {
        Some(ControlAction::SetTrackGain { track: 3, gain_db }) => gain_db,
        other => panic!("{other:?}"),
    };
    assert_eq!(to(m.handle(&bend(16_383), &s, 1_000)), 10.0);
    assert!(to(m.handle(&bend(0), &s, 1_000)) <= -60.0, "down is off");
    assert!(
        to(m.handle(&bend(12_451), &s, 1_000)).abs() < 0.05,
        "0 is 0"
    );
    s.strips[3].fader_db = -7.0;
    let moves = |all: &[Vec<u8>]| all.iter().filter(|p| p[0] == 0xE3).count();
    assert_eq!(moves(&m.feedback(&s, 1_100)), 0, "it pulls at the hand");
    let after = m.feedback(&s, 2_000);
    assert_eq!(moves(&after), 1);
    let sent = after.iter().find(|p| p[0] == 0xE3).expect("a move");
    let value = u16::from(sent[1]) | (u16::from(sent[2]) << 7);
    assert!((to(m.handle(&bend(value), &s, 3_000)) + 7.0).abs() < 0.05);
    // Held without moving.
    m.handle(&note(0x6B), &s, 4_000);
    s.strips[3].fader_db = 0.0;
    assert_eq!(moves(&m.feedback(&s, 9_000)), 0);
    let off = MidiMessage::NoteOff {
        channel: 0,
        note: 0x6B,
        velocity: 0,
    };
    m.handle(&off, &s, 9_000);
    assert_eq!(moves(&m.feedback(&s, 9_100)), 1);
}

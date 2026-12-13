use rr_control::{
    encode_mackie_feedback, encode_mmc_sysex, ControlAction, MackieSurfaceFeedback, MidiBindingKey,
    MidiRouter, MmcCommand,
};
use rr_timecode::{encode_full_frame_sysex, encode_quarter_frames, FrameRate, Timecode};

#[test]
fn midi_mmc_mackie_bidirectional_mtc_passthrough_and_learn() {
    let mut router = MidiRouter::new(true);

    // 1. MMC SysEx Record Strobe & Stop
    let mmc_rec = encode_mmc_sysex(0x7F, MmcCommand::RecordStrobe);
    let res = router.handle_bytes(&mmc_rec).expect("MMC rec");
    assert_eq!(res.event.expect("event").action, ControlAction::Record);

    let mmc_stop = encode_mmc_sysex(0x7F, MmcCommand::Stop);
    let res = router.handle_bytes(&mmc_stop).expect("MMC stop");
    assert_eq!(res.event.expect("event").action, ControlAction::Stop);

    // 2. Mackie Control Universal inbound fader + solo + transport
    let res = router
        .handle_bytes(&[0x90, 0x0A, 0x7F])
        .expect("MCU solo ch3");
    assert_eq!(
        res.event.expect("solo event").action,
        ControlAction::SetTrackSolo {
            track: 2,
            solo: true
        }
    );
    let res = router
        .handle_bytes(&[0xE0, 0x7F, 0x7F])
        .expect("MCU fader 0 max");
    match res.event.expect("fader event").action {
        ControlAction::SetTrackGain { track, gain_db } => {
            assert_eq!(track, 0);
            assert!((gain_db - 10.0).abs() < 0.05);
        }
        other => panic!("unexpected action {other:?}"),
    }

    // 3. Q45 Bidirectional Mackie Control feedback (LEDs, motorized fader, TC digits, LCD strip)
    let fb = MackieSurfaceFeedback {
        recording: true,
        playing: false,
        timecode: "01:23:45:12".into(),
        strips: vec![
            ("Mix L".into(), 0.0, true, false, false),
            ("Boom 1".into(), -6.0, true, true, false),
        ],
    };
    let packets = encode_mackie_feedback(&fb);
    // REC LED lit: [0x90, 0x5F, 0x7F]
    assert!(packets.contains(&vec![0x90, 0x5F, 0x7F]));
    // LCD scribble strip SysEx contains "Mix L  Boom 1 "
    let lcd = packets
        .iter()
        .find(|p| p.starts_with(&[0xF0, 0x00, 0x00, 0x66, 0x14, 0x12]))
        .expect("LCD SysEx present");
    assert!(String::from_utf8_lossy(lcd).contains("Mix L"));
    assert!(String::from_utf8_lossy(lcd).contains("Boom 1"));
    // 7-segment Timecode display CCs present
    assert!(packets
        .iter()
        .any(|p| p.len() == 3 && p[0] == 0xB0 && p[1] == 0x40));

    // 4. MTC Full-Frame SysEx & Quarter-Frame passthrough into rr-timecode
    let tc = Timecode::validated(1, 20, 30, 12, FrameRate::Fps23_976).expect("valid tc");
    let full = encode_full_frame_sysex(tc, FrameRate::Fps23_976, 0x7F).expect("full frame");
    let res = router.handle_bytes(&full).expect("MTC full");
    let decoded_full = res.mtc_frame.expect("MTC frame");
    assert_eq!(decoded_full.tc, tc);

    let qfs = encode_quarter_frames(tc, FrameRate::Fps23_976).expect("quarter frames");
    let mut assembled = None;
    for qf in qfs {
        let r = router.handle_bytes(&qf).expect("qf");
        if r.mtc_frame.is_some() {
            assembled = r.mtc_frame;
        }
    }
    assert!(assembled.is_some(), "8 MTC quarter frames must assemble");

    // 5. MIDI Learn capture & replay
    router.start_learn(ControlAction::MarkFalseTake);
    let learned = router.handle_bytes(&[0xB2, 64, 127]).expect("learn CC64");
    assert_eq!(
        learned.learned_binding,
        Some(MidiBindingKey::ControlChange {
            channel: 2,
            controller: 64
        })
    );
    let fired = router
        .handle_bytes(&[0xB2, 64, 127])
        .expect("fire learned CC64");
    assert_eq!(
        fired.event.expect("learned event").action,
        ControlAction::MarkFalseTake
    );
}

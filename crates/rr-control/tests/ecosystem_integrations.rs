use rr_control::{
    encode_channel_mute_osc, encode_comms_mute_group_osc, encode_phantom_48v_osc,
    encode_preamp_gain_osc, encode_tally_frame, parse_mixing_station_osc,
    parse_mixing_station_rest_channels, parse_serial_command_line, sync_channel_names_and_colors,
    usual_pins, ConsoleChannelInfo, ConsoleUserButtonMap, ControlAction, GpioController, GpioPin,
    LocalTrackSlot, NameSyncPolicy, OscArg, OscMessage,
};

#[test]
fn mixing_station_q61_name_sync_preamp_and_user_buttons() {
    let mut local = vec![
        LocalTrackSlot {
            track_index: 0,
            console_channel: 1,
            name: "Maya Lav".into(), // Custom actor name — must NOT be clobbered by default!
            color_hex: Some("#00BCD4".into()),
        },
        LocalTrackSlot {
            track_index: 1,
            console_channel: 2,
            name: "Track 2".into(), // Generic default — should be filled
            color_hex: None,
        },
    ];
    let console = vec![
        ConsoleChannelInfo {
            channel: 1,
            name: "CH1 X32".into(),
            color_hex: Some("#FF0000".into()),
            preamp_gain_db: 28.5,
            phantom_48v: false,
            muted: false,
        },
        ConsoleChannelInfo {
            channel: 2,
            name: "Boom 1".into(),
            color_hex: Some("#2ECC71".into()),
            preamp_gain_db: 42.0,
            phantom_48v: true,
            muted: false,
        },
    ];

    // Default FillEmptyOnly preserves custom actor name on track 0
    let diff = sync_channel_names_and_colors(&mut local, &console, NameSyncPolicy::FillEmptyOnly);
    assert_eq!(diff.skipped_custom_tracks, 1);
    assert_eq!(diff.updated_tracks.len(), 1);
    assert_eq!(local[0].name, "Maya Lav");
    assert_eq!(local[1].name, "Boom 1");
    assert_eq!(local[1].color_hex.as_deref(), Some("#2ECC71"));

    // Explicit OverwriteAll updates all tracks
    let diff2 = sync_channel_names_and_colors(&mut local, &console, NameSyncPolicy::OverwriteAll);
    assert_eq!(diff2.updated_tracks.len(), 2);
    assert_eq!(local[0].name, "CH1 X32");

    // Preamp / 48V / Mute / Comms MuteGroup OSC builders
    let gain_msg = encode_preamp_gain_osc(2, 36.5);
    assert_eq!(gain_msg.address, "/ch/2/preamp/gain");
    let ph_msg = encode_phantom_48v_osc(2, true);
    assert_eq!(ph_msg.args, vec![OscArg::Int(1)]);
    let mute_msg = encode_channel_mute_osc(2, true);
    assert_eq!(mute_msg.args, vec![OscArg::Int(0)]);

    let btn_map = ConsoleUserButtonMap::default();
    let pl_msg = encode_comms_mute_group_osc(&btn_map, true, true);
    assert_eq!(pl_msg.address, "/mutegroup/2/on");

    // Inbound Console User Buttons -> REC / STOP / FALSE TAKE
    let rec_ev = parse_mixing_station_osc(
        &OscMessage::new("/userbutton/1", vec![OscArg::Int(1)]),
        &btn_map,
    )
    .expect("userbutton REC");
    assert_eq!(rec_ev.action, ControlAction::Record);

    let false_ev = parse_mixing_station_osc(
        &OscMessage::new("/userbutton/3", vec![OscArg::Int(1)]),
        &btn_map,
    )
    .expect("userbutton FALSE");
    assert_eq!(false_ev.action, ControlAction::MarkFalseTake);

    // REST JSON channel parser
    let json = serde_json::to_string(&console).expect("json");
    let parsed = parse_mixing_station_rest_channels(&json).expect("parse REST");
    assert_eq!(parsed.len(), 2);
}

#[test]
fn a_footswitch_never_presses_by_being_plugged_in() {
    let mut gpio = GpioController::new(usual_pins());
    // The adapter's REC pin rests high: that is not a press.
    assert!(gpio.update_pin(GpioPin::Cts, true, 0).is_none());
    assert!(gpio.update_pin(GpioPin::Cts, true, 500).is_none());
    // On such an adapter the switch pulls it down.
    assert_eq!(
        gpio.update_pin(GpioPin::Cts, false, 600),
        Some(ControlAction::Record)
    );
    assert!(gpio.update_pin(GpioPin::Cts, true, 610).is_none(), "bounce");
    assert!(gpio.update_pin(GpioPin::Cts, true, 700).is_none(), "let go");
    assert_eq!(
        gpio.update_pin(GpioPin::Cts, false, 800),
        Some(ControlAction::Record)
    );

    let private_line = |active| Some(ControlAction::PrivateLinePtt { active });
    assert!(gpio.update_pin(GpioPin::Ri, false, 0).is_none());
    assert_eq!(gpio.update_pin(GpioPin::Ri, true, 100), private_line(true));
    assert_eq!(
        gpio.update_pin(GpioPin::Ri, false, 200),
        private_line(false)
    );
    // Pulled out while the mic is open: it is closed.
    assert_eq!(gpio.update_pin(GpioPin::Ri, true, 300), private_line(true));
    assert_eq!(
        gpio.let_go(),
        [ControlAction::PrivateLinePtt { active: false }]
    );

    assert_eq!(
        parse_serial_command_line(" rec \r\n"),
        Some(ControlAction::Record)
    );
    assert_eq!(parse_serial_command_line("hello"), None);
    assert_eq!(
        encode_tally_frame(true, false, true),
        "TALLY REC=1 SLATE=0 PL=1\r\n"
    );
}

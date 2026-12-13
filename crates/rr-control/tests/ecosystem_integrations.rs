use rr_control::{
    encode_channel_mute_osc, encode_comms_mute_group_osc, encode_phantom_48v_osc,
    encode_preamp_gain_osc, encode_tally_frame, parse_mixing_station_osc,
    parse_mixing_station_rest_channels, parse_serial_command_line, sync_channel_names_and_colors,
    ConsoleChannelInfo, ConsoleUserButtonMap, ControlAction, GpioController, GpioPin,
    LectrosonicsPlugin, LocalTrackSlot, NameSyncPolicy, OscArg, OscMessage, RfBrand,
    RfTelemetryRegistry, SennheiserEwDxPlugin, ShureAxientPlugin, SoundDevicesA20Plugin,
    WisycomPlugin,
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
fn wireless_rf_q41_all_five_receiver_ecosystems_and_alerts() {
    let mut reg = RfTelemetryRegistry::default();
    reg.bind_track(RfBrand::ShureAxient, "ad4q-1", 1, 2);
    reg.bind_track(RfBrand::SoundDevicesA20, "a20-1", 1, 3);
    reg.bind_track(RfBrand::Wisycom, "mcr54-1", 2, 4);
    reg.bind_track(RfBrand::Lectrosonics, "dsqd-1", 1, 5);
    reg.bind_track(RfBrand::SennheiserEwDx, "ewdx-1", 1, 6);

    // 1. Shure Axient Digital (low battery 12% -> triggers alert!)
    let shure = b"< REP 1 CHAN_NAME {Maya} >< REP 1 BATT_CHARGE 12 >< REP 1 RF_RSSI 72 >< REP 1 RF_ANTENNA AB >< REP 1 FREQUENCY 530125 >";
    assert_eq!(
        reg.ingest(&ShureAxientPlugin, "ad4q-1", shure)
            .expect("shure"),
        1
    );

    // 2. Sound Devices A20-Nexus (healthy)
    let a20 = br#"[{"channel":1,"tx_name":"Liam","freq_mhz":548.5,"rf_dbm":-62,"batt_pct":84,"batt_mins":320,"ant_a":true,"ant_b":true,"muted":false}]"#;
    assert_eq!(
        reg.ingest(&SoundDevicesA20Plugin, "a20-1", a20)
            .expect("a20"),
        1
    );

    // 3. Wisycom (RF dropout -102 dBm -> triggers RF alert!)
    let wisy = b"CH=2;NAME=Plant1;RF=-102;BATT=65;FREQ=560.400;ANT=NONE";
    assert_eq!(
        reg.ingest(&WisycomPlugin, "mcr54-1", wisy).expect("wisy"),
        1
    );

    // 4. Lectrosonics
    let lectro = b"CH=1 NAME=Boom1 RF=-58 BATT=77 MINS=240 FREQ=572.250 ANT=AB";
    assert_eq!(
        reg.ingest(&LectrosonicsPlugin, "dsqd-1", lectro)
            .expect("lectro"),
        1
    );

    // 5. Sennheiser EW-DX / Spectera
    let senn = br#"{"rx_channel":1,"name":"Guest","rf_dbm":-64,"battery_charge":91,"frequency_khz":584000,"mute":false,"rf_link_ok":true}"#;
    assert_eq!(
        reg.ingest(&SennheiserEwDxPlugin, "ewdx-1", senn)
            .expect("senn"),
        1
    );

    let snap = reg.snapshot();
    assert_eq!(snap.len(), 5);
    assert_eq!(snap[0].mapped_track, Some(2));
    assert_eq!(snap[0].tx_name, "Maya");
    assert_eq!(reg.low_battery_alerts().len(), 1);
    assert_eq!(reg.low_battery_alerts()[0].brand, RfBrand::ShureAxient);
    assert_eq!(reg.rf_dropout_alerts().len(), 1);
    assert_eq!(reg.rf_dropout_alerts()[0].brand, RfBrand::Wisycom);
}

#[test]
fn gpio_rs232_q43_debouncing_momentary_comms_and_tally() {
    let mut gpio = GpioController::with_cart_defaults();

    // Resting low -> no event
    assert!(gpio.update_pin(GpioPin::Cts, false, 0).is_none());
    // Rising edge after debounce -> Record
    let rec = gpio
        .update_pin(GpioPin::Cts, true, 50)
        .expect("CTS rising edge");
    assert_eq!(rec.action, ControlAction::Record);
    // Contact bounce within 25ms debounce window -> ignored
    assert!(gpio.update_pin(GpioPin::Cts, false, 60).is_none());

    // Momentary Private Line on RI pin
    assert!(gpio.update_pin(GpioPin::Ri, false, 0).is_none());
    let pl_on = gpio.update_pin(GpioPin::Ri, true, 100).expect("PL on");
    assert_eq!(pl_on.action, ControlAction::PrivateLinePtt { active: true });
    let pl_off = gpio.update_pin(GpioPin::Ri, false, 200).expect("PL off");
    assert_eq!(
        pl_off.action,
        ControlAction::PrivateLinePtt { active: false }
    );

    // ASCII RS-232 serial command lines & outbound tally frame
    assert_eq!(
        parse_serial_command_line("SLATE=1\r\n")
            .expect("slate")
            .action,
        ControlAction::SlatePtt { active: true }
    );
    assert_eq!(
        parse_serial_command_line("FALSE\n").expect("false").action,
        ControlAction::MarkFalseTake
    );
    assert_eq!(
        encode_tally_frame(true, false, true),
        "TALLY REC=1 SLATE=0 PL=1\r\n"
    );
}

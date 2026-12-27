use rr_control::{
    encode_tally_frame, parse_serial_command_line, usual_pins, ControlAction, GpioController,
    GpioPin,
};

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

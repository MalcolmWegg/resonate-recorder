use rr_control::{
    ControlAction, ControlProfile, FootPedalDecoder, FootPedalMap, HotkeyChord, HotkeyMap, KeyCode,
    KeyModifiers, MockHotkeyBackend,
};

#[test]
fn hotkeys_q26_typing_focus_safety_and_windows_vk_mapping() {
    let map = HotkeyMap::default();
    let mut backend = MockHotkeyBackend::default();
    let registered = map.register_all(&mut backend).expect("register hotkeys");
    // Space is NOT globally registered (only F-keys and modifier combos are global)
    assert_eq!(registered, 7);
    assert!(!backend
        .registered
        .values()
        .any(|c| *c == HotkeyChord::bare(KeyCode::Space)));

    // Q26: Bare Space works when NOT typing, suppressed when text input has focus
    assert_eq!(
        map.dispatch(HotkeyChord::bare(KeyCode::Space), false)
            .expect("space idle")
            .action,
        ControlAction::ToggleRecord
    );
    assert!(map
        .dispatch(HotkeyChord::bare(KeyCode::Space), true)
        .is_none());

    // Q26: Ctrl+R and F9..F12 ALWAYS fire even while typing Notes!
    assert_eq!(
        map.dispatch(HotkeyChord::with_ctrl(KeyCode::Char('r')), true)
            .expect("Ctrl+R while typing")
            .action,
        ControlAction::ToggleRecord
    );
    assert_eq!(
        map.dispatch(HotkeyChord::bare(KeyCode::F9), true)
            .expect("F9 while typing")
            .action,
        ControlAction::Record
    );
    assert_eq!(
        map.dispatch(HotkeyChord::bare(KeyCode::F12), true)
            .expect("F12 while typing")
            .action,
        ControlAction::MarkFalseTake
    );

    assert_eq!(KeyCode::F9.windows_vk(), 0x78);
    assert_eq!(KeyModifiers::CTRL.windows_mod_flags(), 0x0002);
}

#[test]
fn usb_foot_pedal_q44_defaults_and_portable_profile_q59() {
    let mut decoder = FootPedalDecoder::new(FootPedalMap::default());

    // Left pedal (bit 0) -> False Take
    let evs = decoder.process_hid_mask(0b001);
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].action, ControlAction::MarkFalseTake);

    // Center pedal (bit 1) -> Toggle Record/Stop
    let evs = decoder.process_hid_mask(0b010);
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].action, ControlAction::ToggleRecord);

    // Right pedal (bit 2) -> Momentary Push-to-Talk Voice Slate (press + release)
    let down = decoder.process_hid_mask(0b100);
    assert_eq!(down.len(), 1);
    assert_eq!(down[0].action, ControlAction::SlatePtt { active: true });

    let up = decoder.process_hid_mask(0b000);
    assert_eq!(up.len(), 1);
    assert_eq!(up[0].action, ControlAction::SlatePtt { active: false });

    // Q59: resonate-profile.json round-trip
    let profile = ControlProfile::default();
    let json = profile.to_json_pretty().expect("serialize profile");
    let restored = ControlProfile::from_json(&json).expect("deserialize profile");
    assert_eq!(restored.foot_pedals, profile.foot_pedals);
    assert_eq!(
        restored.hotkeys.bindings.len(),
        profile.hotkeys.bindings.len()
    );
}

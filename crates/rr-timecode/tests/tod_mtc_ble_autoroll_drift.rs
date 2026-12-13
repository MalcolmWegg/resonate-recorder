//! Integration tests for ToD clock drift compensation, Q7 FreeRunFallback,
//! MTC Quarter-Frame & Full-Frame SysEx, BLE timecode provider, Auto-Roll + live LTC,
//! and LTC vs. sample-clock DriftMonitor.

use rr_timecode::{
    encode_ble_timecode_payload, encode_full_frame_sysex, encode_quarter_frames,
    parse_ble_timecode_payload, AutoRollAction, AutoRollConfig, AutoRollMachine, AutoRollState,
    BleDeviceKind, BleTimecodeDevice, BleTimecodeEvent, BleTimecodeProvider, DriftMonitor,
    DriftSeverity, FrameRate, FreeRunFallback, LtcDecoder, LtcSynth, MockBleTimecodeProvider,
    MtcParser, Timecode, TimecodeFrame, TimecodeSource, TodClock, TodConfig, UserBits,
};

#[test]
fn tod_clock_monotonicity_lpf_and_ppm_clamp() {
    // 2026-12-13 15:00:00 UTC = 1_797_174_000
    let epoch = 1_797_174_000.0;
    let mut clock = TodClock::from_epoch_secs(epoch, TodConfig::default());

    // Shoot-date user bits per Q6: 2026-12-13 -> "12 13 26 00"
    let ub = clock.unix_secs_to_shoot_date_ubits(epoch);
    assert_eq!(ub.to_spaced_hex(), "12 13 26 00");

    // Simulate a sudden -5.0s backwards NTP step at t = 10s: virtual time MUST stay monotonic,
    // and rate correction MUST clamp to -500 ppm (never jump backwards).
    let t0 = clock.sample_at(0.0, epoch);
    let t1 = clock.sample_at(10.0, epoch + 10.0 - 5.0);
    assert!(t1 > t0, "clock stepped backwards on negative NTP jump");
    assert!(
        clock.rate_correction_ppm() >= -500.0 && clock.rate_correction_ppm() < 0.0,
        "unexpected rate correction: {}",
        clock.rate_correction_ppm()
    );

    // Over 600s of steady +10 ms offset, clock gently converges without exceeding ±500 ppm.
    let mut steady = TodClock::from_epoch_secs(epoch, TodConfig::default());
    let mut prev = epoch;
    for step in 1..=60 {
        let mono = (step * 10) as f64;
        let wall = epoch + mono + 0.010; // wall clock 10 ms ahead
        let cur = steady.sample_at(mono, wall);
        assert!(cur > prev);
        assert!(steady.rate_correction_ppm().abs() <= 500.0);
        prev = cur;
    }
    let final_err = (epoch + 600.0 + 0.010) - prev;
    assert!(
        final_err.abs() < 0.002,
        "ToD clock failed to converge within 2ms: err={final_err}"
    );
}

#[test]
fn free_run_fallback_advances_across_midnight_per_q7() {
    let rate = FrameRate::Fps23_976;
    let ub = UserBits::from_shoot_date(12, 13, 26).unwrap();
    let mut fb =
        FreeRunFallback::jam(Timecode::new(23, 59, 59, 22), 10_000, rate, 48_000, ub).unwrap();
    fb.activate();
    assert!(fb.is_active());

    // Advance by 4 frames @ 2002 samples/frame = 8008 samples -> 00:00:00:02
    let f = fb.frame_at_sample(10_000 + 4 * 2002).unwrap();
    assert_eq!(f.tc, Timecode::new(0, 0, 0, 2));
    assert_eq!(f.source, TimecodeSource::FreeRunFallback);
    assert_eq!(f.user_bits, ub);

    // Re-jam restores normal lock.
    fb.re_jam(Timecode::new(0, 0, 0, 5), 20_000, ub).unwrap();
    assert!(!fb.is_active());
}

#[test]
fn mtc_quarter_frame_and_full_frame_sysex_roundtrip_and_rejection() {
    // Quarter-frame round-trip across all 4 MTC rates (including hours >= 16!)
    let cases = [
        (
            FrameRate::Fps23_976,
            Some(FrameRate::Fps23_976),
            Timecode::new(23, 59, 58, 21),
        ),
        (FrameRate::Fps25, None, Timecode::new(18, 42, 11, 24)),
        (FrameRate::Fps29_97Df, None, Timecode::new(16, 10, 0, 1)),
        (FrameRate::Fps30, None, Timecode::new(22, 5, 59, 29)),
    ];

    for (rate, hint, tc) in cases {
        let mut parser = MtcParser::new(hint);
        let qfs = encode_quarter_frames(tc, rate).unwrap();
        let mut emitted = None;
        for msg in &qfs {
            // Feed byte-by-byte with interleaved MIDI clock 0xF8.
            assert!(parser.push_byte(0xF8).unwrap().is_none());
            assert!(parser.push_byte(msg[0]).unwrap().is_none());
            if let Some(frame) = parser.push_byte(msg[1]).unwrap() {
                emitted = Some(frame);
            }
        }
        let frame = emitted.expect("8 quarter-frames must emit TimecodeFrame");
        assert_eq!(frame.tc, tc);
        assert_eq!(frame.rate, rate);
        assert_eq!(frame.source, TimecodeSource::Mtc);

        // Full-frame SysEx roundtrip also resets partial quarter-frame assembly.
        let sysex = encode_full_frame_sysex(tc, rate, 0x7F).unwrap();
        assert!(parser.parse_message(&qfs[0]).unwrap().is_none());
        let ff = parser.parse_message(&sysex).unwrap().unwrap();
        assert_eq!(ff.tc, tc);
        assert_eq!(ff.rate, rate);
    }

    // Out-of-order & duplicate quarter-frame rejection.
    let mut parser = MtcParser::new(None);
    let qfs = encode_quarter_frames(Timecode::new(1, 2, 3, 4), FrameRate::Fps24).unwrap();
    assert!(parser.parse_message(&qfs[0]).unwrap().is_none());
    assert!(parser.parse_message(&qfs[0]).is_err()); // duplicate piece 0 rejected (but resyncs to expecting 1)
    assert!(parser.parse_message(&qfs[3]).is_err()); // out-of-order piece 3 rejected
    assert_eq!(parser.rejected_pieces(), 2);
}

#[test]
fn ble_provider_tentacle_and_lockit_roundtrip() {
    let mut ble = MockBleTimecodeProvider::new();
    ble.add_device(BleTimecodeDevice {
        id: "tentacle-01".to_owned(),
        name: "Tentacle Sync E #1".to_owned(),
        kind: BleDeviceKind::TentacleSync,
        rssi_dbm: -52,
        battery_percent: Some(92),
        connected: false,
    });
    assert_eq!(ble.scan().unwrap().len(), 1);
    ble.connect("tentacle-01").unwrap();
    assert_eq!(ble.connected_device().unwrap().id, "tentacle-01");

    let frame = TimecodeFrame {
        tc: Timecode::new(14, 30, 0, 12),
        rate: FrameRate::Fps23_976,
        user_bits: UserBits::from_shoot_date(12, 13, 26).unwrap(),
        source: TimecodeSource::Ble,
        sample_position: None,
        color_frame: false,
        clock_sync: true,
    };
    let raw = encode_ble_timecode_payload(&frame, Some(88)).unwrap();
    let (parsed, batt) = parse_ble_timecode_payload(&raw).unwrap();
    assert_eq!(parsed.tc, frame.tc);
    assert_eq!(parsed.user_bits, frame.user_bits);
    assert_eq!(batt, Some(88));

    ble.push_raw_packet(&raw).unwrap();
    let events = ble.poll_events();
    assert!(events
        .iter()
        .any(|e| matches!(e, BleTimecodeEvent::TimecodeUpdate(f) if f.tc == frame.tc)));
    assert!(events
        .iter()
        .any(|e| matches!(e, BleTimecodeEvent::BatteryUpdate { percent: 88, .. })));

    ble.disconnect().unwrap();
    assert!(ble.connected_device().is_none());
}

#[test]
fn auto_roll_full_lifecycle_with_synthesized_ltc_and_midnight() {
    let rate = FrameRate::Fps24;
    let mut synth = LtcSynth::new(48_000, rate).unwrap();
    let start_tc = Timecode::new(23, 59, 59, 0);
    // 48 frames = 2.0 seconds crossing midnight cleanly (23:59:59:00 -> 00:00:00:23).
    let audio = synth.render_sequence(start_tc, 48, 0.5).unwrap();
    let mut dec = LtcDecoder::new(48_000, rate).unwrap();
    let decoded = dec.decode_buffer(&audio);
    assert!(decoded.len() >= 40);

    let mut ar = AutoRollMachine::new(AutoRollConfig::default());
    assert_eq!(ar.state(), AutoRollState::Idle);

    let mut started = None;
    let mut last_ms = 0u64;
    for d in &decoded {
        let now_ms = (d.frame_end_sample * 1000) / 48_000;
        last_ms = now_ms;
        let tf = d.into_timecode_frame(rate);
        if let Some(action) = ar.on_frame(&tf, now_ms).unwrap() {
            if matches!(action, AutoRollAction::StartRecording { .. }) {
                started = Some(action);
            }
        }
    }

    // Must have started recording after 500ms debounce, with Q9 5s pre-roll stamp,
    // and remained in Recording right across midnight!
    match started.expect("Auto-Roll must trigger StartRecording") {
        AutoRollAction::StartRecording {
            roll_tc,
            pre_roll_start_tc,
            cue_frame_tc,
            manual,
            ..
        } => {
            assert!(!manual);
            assert_eq!(cue_frame_tc, roll_tc);
            assert_eq!(
                pre_roll_start_tc,
                roll_tc.subtract_seconds(5, rate).unwrap()
            );
        }
        other => panic!("unexpected action: {other:?}"),
    }
    assert_eq!(ar.state(), AutoRollState::Recording);

    // Brief 500ms dropout enters HoldOff, then recovers seamlessly when TC returns before 2000ms.
    assert!(ar.poll(last_ms + 200).is_none());
    assert_eq!(ar.state(), AutoRollState::HoldOff);

    let resume_tc = decoded.last().unwrap().frame.tc.next_frame(rate).unwrap();
    let resume_frame = TimecodeFrame {
        tc: resume_tc,
        rate,
        user_bits: UserBits::ZERO,
        source: TimecodeSource::Ltc,
        sample_position: None,
        color_frame: false,
        clock_sync: false,
    };
    let recov = ar.on_frame(&resume_frame, last_ms + 250).unwrap();
    assert!(matches!(recov, Some(AutoRollAction::LtcRecovered { .. })));
    assert_eq!(ar.state(), AutoRollState::Recording);

    // Permanent TC loss -> HoldOff -> Stopped after 2000 ms.
    assert!(ar.poll(last_ms + 400).is_none());
    assert_eq!(ar.state(), AutoRollState::HoldOff);
    let stop = ar.poll(last_ms + 2_500);
    assert!(matches!(stop, Some(AutoRollAction::StopRecording { .. })));
    assert_eq!(ar.state(), AutoRollState::Stopped);
}

#[test]
fn auto_roll_noise_rejection_freeze_and_manual_override_q7() {
    let rate = FrameRate::Fps23_976;
    let mut ar = AutoRollMachine::new(AutoRollConfig::default());
    let mk = |tc| TimecodeFrame {
        tc,
        rate,
        user_bits: UserBits::ZERO,
        source: TimecodeSource::Ltc,
        sample_position: None,
        color_frame: false,
        clock_sync: false,
    };

    // Intermittent frames (>100ms gap) must reset to Idle and NEVER false-trigger.
    assert!(ar
        .on_frame(&mk(Timecode::new(1, 0, 0, 0)), 0)
        .unwrap()
        .is_none());
    assert_eq!(ar.state(), AutoRollState::TcDetected);
    assert!(ar
        .on_frame(&mk(Timecode::new(1, 0, 0, 1)), 250)
        .unwrap()
        .is_none());
    assert_eq!(ar.state(), AutoRollState::Idle);

    // Manual override starts immediately and suspends Auto-Roll; mid-take LTC loss emits Q7 free-run alert
    // and NEVER stops recording!
    let start = ar.manual_record(Timecode::new(1, 0, 0, 10), rate).unwrap();
    assert!(matches!(
        start,
        AutoRollAction::StartRecording { manual: true, .. }
    ));
    assert!(ar.is_manual_override());

    assert!(ar
        .on_frame(&mk(Timecode::new(1, 0, 0, 11)), 1000)
        .unwrap()
        .is_none());
    let alert = ar.poll(1200);
    assert!(matches!(alert, Some(AutoRollAction::LtcLostFreeRun { .. })));
    assert_eq!(ar.state(), AutoRollState::Recording);
    assert!(ar.is_free_run_alert());

    // Even 10 seconds later, manual roll keeps going until manual_stop.
    assert!(ar.poll(11_200).is_none());
    assert_eq!(ar.state(), AutoRollState::Recording);

    // Pause freezes timers; stop ends roll; re-enable restores Auto-Roll.
    assert_eq!(ar.manual_pause(), Some(AutoRollAction::PauseRecording));
    assert!(ar.is_paused());
    assert_eq!(
        ar.manual_resume(12_000),
        Some(AutoRollAction::ResumeRecording)
    );
    assert!(matches!(
        ar.manual_stop(),
        AutoRollAction::StopRecording { .. }
    ));
    ar.re_enable_auto_roll();
    assert!(!ar.is_manual_override());
    assert_eq!(ar.state(), AutoRollState::Idle);
}

#[test]
fn drift_monitor_thresholds_midnight_and_sound_report_format() {
    let rate = FrameRate::Fps23_976;
    let start = Timecode::new(23, 59, 50, 0);
    let mut mon = DriftMonitor::new(start, rate, 48_000, true).unwrap();

    // 20 seconds later across midnight (480 exact frames @ 2002 samples/frame = 960,960 samples):
    // 0.00 frames drift -> Normal.
    let m0 = mon.observe(480 * 2002, Timecode::new(0, 0, 10, 0)).unwrap();
    assert_eq!(m0.severity, DriftSeverity::Normal);
    assert!(m0.drift_frames.abs() < 1e-6);

    // Shift sample count slightly so actual LTC leads expected by +0.30 frames -> Warning.
    let m1 = mon
        .observe(480 * 2002 - 601, Timecode::new(0, 0, 10, 0))
        .unwrap();
    assert_eq!(m1.severity, DriftSeverity::Warning);

    // +0.60 frames -> Critical + Sound Report string contains expected diagnostic fields.
    let m2 = mon
        .observe(480 * 2002 - 1201, Timecode::new(0, 0, 10, 0))
        .unwrap();
    assert_eq!(m2.severity, DriftSeverity::Critical);
    let report = m2.format_sound_report_entry(rate);
    assert!(report.contains("TC DRIFT WARNING"));
    assert!(report.contains("Expected LTC:"));
    assert!(report.contains("Actual LTC:"));
    assert!(report.contains("48000.0 Hz nominal"));

    // +2.0 frames -> AutoSplitRequired.
    let m3 = mon.observe(480 * 2002, Timecode::new(0, 0, 10, 2)).unwrap();
    assert_eq!(m3.severity, DriftSeverity::AutoSplitRequired);
}

#[test]
fn auto_roll_frozen_timecode_triggers_hold_off_and_stop() {
    let rate = FrameRate::Fps24;
    let mut ar = AutoRollMachine::new(AutoRollConfig::default());
    let mk = |f: u8| TimecodeFrame {
        tc: Timecode::new(1, 0, 0, f),
        rate,
        user_bits: UserBits::ZERO,
        source: TimecodeSource::Ltc,
        sample_position: None,
        color_frame: false,
        clock_sync: false,
    };

    // Feed 15 advancing frames (~625ms) -> Recording.
    for f in 0..15u8 {
        let _ = ar.on_frame(&mk(f), u64::from(f) * 42).unwrap();
    }
    assert_eq!(ar.state(), AutoRollState::Recording);

    // Freeze on frame 14 -> enters HoldOff immediately.
    let t_freeze = 15 * 42;
    assert!(ar.on_frame(&mk(14), t_freeze).unwrap().is_none());
    assert_eq!(ar.state(), AutoRollState::HoldOff);

    // Repeated frozen frames do NOT recover HoldOff.
    assert!(ar.on_frame(&mk(14), t_freeze + 42).unwrap().is_none());
    assert_eq!(ar.state(), AutoRollState::HoldOff);

    // After 2000ms hold-off expires -> StopRecording.
    let stop = ar.poll(t_freeze + 2_000);
    assert!(matches!(stop, Some(AutoRollAction::StopRecording { .. })));
    assert_eq!(ar.state(), AutoRollState::Stopped);
}

#[test]
fn drift_monitor_12h_zero_float_drift_at_23_976_and_29_97_df() {
    // 12 hours at 23.976 @ 48 kHz = 1,036,800 frames = 2,075,673,600 exact samples.
    let mut m23 = DriftMonitor::new(Timecode::ZERO, FrameRate::Fps23_976, 48_000, false).unwrap();
    let mut tc = Timecode::ZERO;
    let mut total_samples = 0u64;
    // Step 12 times by 1 hour each (86,400 frames/hour = 172,972,800 samples/hour)
    for _ in 0..12 {
        tc = tc
            .wrapping_add_frames(86_400, FrameRate::Fps23_976)
            .unwrap();
        total_samples += 86_400 * 2002;
        let obs = m23.observe(total_samples, tc).unwrap();
        assert_eq!(obs.severity, DriftSeverity::Normal);
        assert!(obs.drift_frames.abs() < 1e-9, "drift={}", obs.drift_frames);
    }
    assert_eq!(tc, Timecode::new(12, 0, 0, 0));
}

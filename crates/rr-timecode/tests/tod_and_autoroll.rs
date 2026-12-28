//! The time of day clock, and Auto-Roll on real LTC.

use rr_timecode::{
    AutoRollAction, AutoRollConfig, AutoRollMachine, AutoRollState, FrameRate, LtcDecoder,
    LtcSynth, Timecode, TimecodeFrame, TimecodeSource, TodClock, TodConfig, UserBits,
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

//! Unit & exhaustive property tests for FrameRate, exact u128 pull-down math,
//! 29.97 DF drop-frame bijection, midnight rollover, and UserBits.

use rr_timecode::{FrameRate, Timecode, TimecodeError, UserBits};

#[test]
fn default_framerate_is_23_976_per_q6() {
    assert_eq!(FrameRate::default(), FrameRate::Fps23_976);
    assert_eq!(FrameRate::default().ixml_rate_str(), "24000/1001");
    assert_eq!(FrameRate::default().ixml_flag_str(), "NDF");
}

#[test]
fn exhaustive_24h_drop_frame_bijection() {
    let rate = FrameRate::Fps29_97Df;
    let total = rate.frames_per_day();
    assert_eq!(total, 2_589_408);

    for fc in 0..total {
        let tc = Timecode::from_frame_count(fc, rate);
        assert!(
            tc.is_valid_for(rate),
            "frame_count {fc} produced invalid DF timecode {tc}"
        );
        // Non-10th minute at second 0 must NEVER display frame 00 or 01.
        if tc.seconds == 0 && !tc.minutes.is_multiple_of(10) {
            assert!(tc.frames >= 2, "invalid dropped frame {tc} at fc={fc}");
        }
        let roundtrip = tc.to_frame_count(rate).expect("valid DF tc");
        assert_eq!(roundtrip, fc, "bijection failed at fc={fc} ({tc})");
    }

    // Verify minute boundary jump: 00:00:59;29 -> 00:01:00;02
    let before_drop = Timecode::validated(0, 0, 59, 29, rate).unwrap();
    assert_eq!(
        before_drop.next_frame(rate).unwrap(),
        Timecode::new(0, 1, 0, 2)
    );
    // Verify 10th-minute non-drop: 00:09:59;29 -> 00:10:00;00
    let before_10th = Timecode::validated(0, 9, 59, 29, rate).unwrap();
    assert_eq!(
        before_10th.next_frame(rate).unwrap(),
        Timecode::new(0, 10, 0, 0)
    );

    // Invalid dropped frames MUST return InvalidDropFrame error.
    assert!(matches!(
        Timecode::validated(0, 1, 0, 0, rate),
        Err(TimecodeError::InvalidDropFrame { .. })
    ));
    assert!(matches!(
        Timecode::validated(1, 9, 0, 1, rate),
        Err(TimecodeError::InvalidDropFrame { .. })
    ));
}

#[test]
fn exact_u128_pulldown_12h_zero_drift() {
    // 23.976 @ 48 kHz: exact 2002 samples per frame -> 12h = 1,036,800 * 2002 = 2,075,673,600
    let tc_12h = Timecode::validated(12, 0, 0, 0, FrameRate::Fps23_976).unwrap();
    let tr = tc_12h
        .to_time_reference(FrameRate::Fps23_976, 48_000)
        .unwrap();
    assert_eq!(tr, 12 * 3600 * 24 * 2002);
    assert_eq!(
        Timecode::from_time_reference(tr, FrameRate::Fps23_976, 48_000).unwrap(),
        tc_12h
    );

    // 23.976 @ 96 kHz: exact 4004 samples per frame
    let tr_96k = tc_12h
        .to_time_reference(FrameRate::Fps23_976, 96_000)
        .unwrap();
    assert_eq!(tr_96k, 12 * 3600 * 24 * 4004);

    // 29.97 DF @ 48 kHz over 12h: 1,294,704 frames * 48000 * 1001 / 30000 = 2,073,597,926.4
    let df_12h = Timecode::validated(12, 0, 0, 0, FrameRate::Fps29_97Df).unwrap();
    let df_tr = df_12h
        .to_time_reference(FrameRate::Fps29_97Df, 48_000)
        .unwrap();
    assert_eq!(df_tr, 2_073_597_926);
    assert_eq!(
        Timecode::from_time_reference(df_tr, FrameRate::Fps29_97Df, 48_000).unwrap(),
        df_12h
    );

    // Every rate at 48 kHz round-trips cleanly at 10:23:45:12
    for rate in FrameRate::ALL {
        let tc = Timecode::validated(10, 23, 45, 12, rate).unwrap();
        let samples = tc.to_time_reference(rate, 48_000).unwrap();
        let back = Timecode::from_time_reference(samples, rate, 48_000).unwrap();
        assert_eq!(back, tc, "TimeReference roundtrip failed for {rate}");
    }
}

#[test]
fn midnight_rollover_and_preroll_subtraction_all_rates() {
    for rate in FrameRate::ALL {
        let last_frame = Timecode::new(23, 59, 59, rate.nominal_fps() - 1);
        assert_eq!(last_frame.next_frame(rate).unwrap(), Timecode::ZERO);
        assert_eq!(
            Timecode::signed_frame_delta(last_frame, Timecode::ZERO, rate).unwrap(),
            1,
            "midnight rollover must be +1 for {rate}"
        );
        assert_eq!(
            Timecode::signed_frame_delta(Timecode::ZERO, last_frame, rate).unwrap(),
            -1,
            "reverse midnight delta must be -1 for {rate}"
        );

        // Pre-roll 5s subtraction across midnight: 00:00:02:00 - 5s -> 23:59:57:00
        let early = Timecode::validated(0, 0, 2, 0, rate).unwrap();
        let stamped = early.subtract_seconds(5, rate).unwrap();
        assert_eq!(stamped, Timecode::new(23, 59, 57, 0));
    }
}

#[test]
fn format_parse_and_user_bits_shoot_date() {
    let tc = Timecode::new(1, 2, 3, 4);
    assert_eq!(tc.format(FrameRate::Fps23_976), "01:02:03:04");
    assert_eq!(tc.format(FrameRate::Fps29_97Df), "01:02:03;04");
    assert_eq!(
        Timecode::parse("01:02:03;04", FrameRate::Fps29_97Df).unwrap(),
        tc
    );

    let ub = UserBits::from_shoot_date(12, 13, 26).unwrap();
    assert_eq!(ub.to_spaced_hex(), "12 13 26 00");
    assert_eq!(ub.to_compact_hex(), "12132600");
    assert_eq!(UserBits::from_nibbles(ub.nibbles()), ub);
    // Binary group 8 is the first digit shown, group 1 the last (libltc / slate order).
    let typed = UserBits::parse_hex("12 34 56 78").unwrap();
    assert_eq!(typed.nibbles(), [8, 7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(typed.to_compact_hex(), "12345678");
    assert!(UserBits::parse_hex("1234567").is_none());
    assert!(UserBits::parse_hex("123456789").is_none());
    assert!(UserBits::parse_hex("1234567G").is_none());
    assert!(UserBits::from_shoot_date(13, 1, 26).is_err());

    assert_eq!(
        FrameRate::parse("24000/1001", false).unwrap(),
        FrameRate::Fps23_976
    );
    assert_eq!(
        FrameRate::parse("30000/1001", true).unwrap(),
        FrameRate::Fps29_97Df
    );
    assert_eq!(
        FrameRate::parse("30000/1001", false).unwrap(),
        FrameRate::Fps29_97Ndf
    );
}

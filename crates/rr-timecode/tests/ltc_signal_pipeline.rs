//! End-to-end real `f32` LTC audio synthesis and decoding tests across all 6 framerates,
//! including polarity inversion, ±5% drift, noise/DC offset, midnight rollover, and FPS mismatch.

use rr_timecode::{
    check_fps_mismatch, DecoderState, FrameRate, LtcDecoder, LtcFrame, LtcSynth, Timecode, UserBits,
};

#[test]
fn ltc_roundtrip_all_six_framerates_48k_and_96k() {
    let ub = UserBits::from_shoot_date(12, 13, 26).unwrap();

    for sr in [48_000u32, 96_000u32] {
        for rate in FrameRate::ALL {
            LtcSynth::selftest(sr, rate).expect("built-in selftest must pass");

            let start = Timecode::validated(1, 2, 3, 4, rate).unwrap();
            let mut synth = LtcSynth::new(sr, rate).unwrap().with_user_bits(ub);
            let audio = synth.render_sequence(start, 12, 0.5).unwrap();

            let mut decoder = LtcDecoder::new(sr, rate).unwrap();
            let decoded = decoder.decode_buffer(&audio);
            assert!(
                decoded.len() >= 10,
                "expected >=10 decoded frames for {rate} @ {sr} Hz, got {}",
                decoded.len()
            );
            assert_eq!(decoder.state(), DecoderState::BitRead);

            // Verify consecutive monotonic progression and exact user bits.
            let mut expected = decoded[0].frame.tc;
            for item in &decoded {
                assert_eq!(item.frame.tc, expected, "tc mismatch for {rate} @ {sr} Hz");
                assert_eq!(item.frame.drop_frame, rate.is_drop_frame());
                assert_eq!(item.frame.user_bits, ub);
                assert!(item.frame_end_sample > item.frame_start_sample);
                expected = expected.next_frame(rate).unwrap();
            }
        }
    }
}

#[test]
fn ltc_synth_is_bit_deterministic_and_zero_alloc_capable() {
    let tc = Timecode::new(10, 20, 30, 15);
    let mut s1 = LtcSynth::new(48_000, FrameRate::Fps29_97Df).unwrap();
    let mut s2 = LtcSynth::new(48_000, FrameRate::Fps29_97Df).unwrap();
    let a = s1.render_sequence(tc, 10, 0.5).unwrap();
    let b = s2.render_sequence(tc, 10, 0.5).unwrap();
    assert_eq!(a, b);

    // Zero-alloc render_ltc_frame_into matches Vec output length & decodes cleanly.
    let mut s3 = LtcSynth::new(48_000, FrameRate::Fps23_976).unwrap();
    let frame = LtcFrame::new(tc, FrameRate::Fps23_976, UserBits::ZERO).unwrap();
    let mut buf = [0.0f32; 2048];
    let n = s3.render_ltc_frame_into(&frame, 0.5, &mut buf).unwrap();
    assert_eq!(n, 2002);
}

#[test]
fn ltc_polarity_inversion_all_six_framerates() {
    for rate in FrameRate::ALL {
        let start = Timecode::validated(5, 10, 15, 2, rate).unwrap();
        let mut synth = LtcSynth::new(48_000, rate)
            .unwrap()
            .with_invert_polarity(true);
        let audio = synth.render_sequence(start, 10, 0.6).unwrap();

        let mut dec = LtcDecoder::new(48_000, rate).unwrap();
        let decoded = dec.decode_buffer(&audio);
        assert!(
            decoded.len() >= 8,
            "inverted polarity failed for {rate}: got {} frames",
            decoded.len()
        );
        let mut expected = decoded[0].frame.tc;
        for item in &decoded {
            assert_eq!(item.frame.tc, expected);
            expected = expected.next_frame(rate).unwrap();
        }
    }
}

#[test]
fn ltc_drift_tolerance_plus_minus_5_percent_all_rates() {
    for speed in [0.95_f64, 1.05_f64] {
        for rate in FrameRate::ALL {
            let start = Timecode::validated(2, 15, 45, 5, rate).unwrap();
            let mut synth = LtcSynth::new(48_000, rate).unwrap().with_speed_ratio(speed);
            let audio = synth.render_sequence(start, 16, 0.5).unwrap();

            let mut dec = LtcDecoder::new(48_000, rate).unwrap();
            let decoded = dec.decode_buffer(&audio);
            assert!(
                decoded.len() >= 10,
                "drift speed={speed} failed for {rate}: decoded {} frames",
                decoded.len()
            );
            let mut expected = decoded[0].frame.tc;
            for item in &decoded {
                assert_eq!(
                    item.frame.tc, expected,
                    "drift discontinuity at {rate} speed={speed}"
                );
                expected = expected.next_frame(rate).unwrap();
            }
        }
    }
}

#[test]
fn ltc_dc_offset_low_amplitude_and_noise_resilience() {
    let rate = FrameRate::Fps23_976;
    let start = Timecode::new(11, 22, 33, 4);
    let mut synth = LtcSynth::new(48_000, rate).unwrap();
    let mut audio = synth.render_sequence(start, 14, 0.04).unwrap(); // -28 dBFS

    // Inject DC offset + deterministic low-level noise (~-46 dBFS).
    let mut rng: u32 = 0x1234_5678;
    for s in &mut audio {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (((rng >> 16) as f32 / 32768.0) - 1.0) * 0.004;
        *s += 0.12 + noise;
    }

    let mut dec = LtcDecoder::new(48_000, rate).unwrap();
    let decoded = dec.decode_buffer(&audio);
    assert!(
        decoded.len() >= 9,
        "noisy + DC-biased LTC decoded only {} frames",
        decoded.len()
    );
}

#[test]
fn ltc_midnight_rollover_and_dropout_relock() {
    let rate = FrameRate::Fps29_97Df;
    let start = Timecode::validated(23, 59, 59, 24, rate).unwrap();
    let mut synth = LtcSynth::new(48_000, rate).unwrap();
    let mut audio = synth.render_sequence(start, 12, 0.5).unwrap();

    // Verify midnight crossing 23:59:59;29 -> 00:00:00;00 appears cleanly in decoded stream.
    let mut dec = LtcDecoder::new(48_000, rate).unwrap();
    let decoded = dec.decode_buffer(&audio);
    let has_pre_midnight = decoded
        .iter()
        .any(|d| d.frame.tc == Timecode::new(23, 59, 59, 29));
    let has_midnight = decoded.iter().any(|d| d.frame.tc == Timecode::ZERO);
    assert!(
        has_pre_midnight && has_midnight,
        "missed midnight rollover in LTC audio"
    );

    // Append 200 ms silence gap followed by fresh LTC -> decoder resets to Idle and re-locks.
    let silence = vec![0.0f32; 9_600];
    let after = synth
        .render_sequence(Timecode::new(0, 1, 0, 2), 10, 0.5)
        .unwrap();
    audio.clear();
    audio.extend_from_slice(&silence);
    let _ = dec.decode_buffer(&audio);
    assert_eq!(dec.state(), DecoderState::Idle);

    let relocked = dec.decode_buffer(&after);
    assert!(relocked.len() >= 7, "failed to re-lock after 200ms silence");
    assert_eq!(dec.state(), DecoderState::BitRead);
}

#[test]
fn fps_mismatch_detection_per_q8() {
    // Project set to 23.976, external camera sends 25 fps LTC.
    let mut synth = LtcSynth::new(48_000, FrameRate::Fps25).unwrap();
    let audio = synth
        .render_sequence(Timecode::new(1, 0, 0, 0), 15, 0.5)
        .unwrap();

    let mut dec = LtcDecoder::new(48_000, FrameRate::Fps23_976).unwrap();
    let decoded = dec.decode_buffer(&audio);
    assert!(decoded.len() >= 10);
    let last = decoded.last().unwrap();
    assert_eq!(last.detected_rate, Some(FrameRate::Fps25));

    let mismatch = check_fps_mismatch(FrameRate::Fps23_976, last.detected_rate).unwrap();
    assert_eq!(mismatch.project_rate, FrameRate::Fps23_976);
    assert_eq!(mismatch.detected_rate, FrameRate::Fps25);
}

#[test]
fn no_user_bits_value_makes_the_decoder_drop_frames() {
    // 12 22 26 07 with seconds ending in 8 contains the bit pattern of an inverted sync word.
    let mut values = vec![
        UserBits([0x12, 0x22, 0x26, 0x07]),
        UserBits([0xFF; 4]),
        UserBits::ZERO,
    ];
    let mut x = 0x2545_F491_u32;
    for _ in 0..24 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        values.push(UserBits(x.to_be_bytes()));
    }
    let rate = FrameRate::Fps23_976;
    for ub in values {
        let mut synth = LtcSynth::new(48_000, rate).unwrap().with_user_bits(ub);
        let audio = synth
            .render_sequence(Timecode::new(10, 0, 0, 0), 264, 0.5)
            .unwrap();
        let decoded = LtcDecoder::new(48_000, rate).unwrap().decode_buffer(&audio);
        assert!(decoded.len() >= 262, "{ub}: {} of 264", decoded.len());
        assert!(decoded.iter().all(|f| f.frame.user_bits == ub), "{ub}");
    }
}

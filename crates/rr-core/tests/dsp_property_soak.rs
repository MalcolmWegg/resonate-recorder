//! Continuous Hardening: RT DSP chaos & property soak test for `rr-core`
//! (`DuganAutomixer`, `MixConditioningBank`, `MixSafetyLimiter`, `linear_to_dbfs`, `ToneGenerator`).
//!
//! Proves NaN / +/-Infinity driver glitches never poison IIR filters, envelopes, or meters,
//! and verifies Dugan unity gain-sharing + `-1.0 dBFS` brickwall ceiling across 100k frames.

use rr_core::{
    dbfs_to_linear, linear_to_dbfs, ChannelConditioning, DuganAutomixer, DuganMode,
    MixConditioningBank, MixSafetyLimiter, ToneConfig, ToneGenerator, DEFAULT_LIMITER_CEILING_DBFS,
    FLOOR_DBFS,
};

#[test]
fn dsp_nan_and_infinity_driver_glitches_never_poison_audio_or_meters() {
    // 1. linear_to_dbfs handles NaN, +/-Inf, negative, subnormal cleanly
    assert_eq!(linear_to_dbfs(f32::NAN), FLOOR_DBFS);
    assert_eq!(linear_to_dbfs(f32::NEG_INFINITY), FLOOR_DBFS);
    assert_eq!(linear_to_dbfs(f32::INFINITY), 0.0);
    assert_eq!(linear_to_dbfs(-1.0), FLOOR_DBFS);
    assert_eq!(linear_to_dbfs(1e-40), FLOOR_DBFS);

    // 2. MixConditioningBank HPF + delay recovers immediately after NaN / Inf spikes
    let mut bank = MixConditioningBank::new(4, 48_000).expect("cond bank");
    bank.set_channel(
        0,
        ChannelConditioning {
            polarity_invert: true,
            hpf_hz: 80.0,
            delay_ms: 2.0,
        },
    )
    .expect("set ch 0");
    // Even NaN config params clamp safely without panicking
    bank.set_channel(
        1,
        ChannelConditioning {
            polarity_invert: false,
            hpf_hz: f32::NAN,
            delay_ms: f32::NAN,
        },
    )
    .expect("set ch 1 nan");

    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-42] {
        let out = bank.process_sample(0, bad);
        assert!(out.is_finite(), "HPF+delay emitted non-finite after {bad}");
    }
    // Subsequent valid audio remains finite and non-zero
    let mut valid_energy = 0.0f32;
    for i in 0..512 {
        let s = (i as f32 * 0.1).sin() * 0.5;
        let out = bank.process_sample(0, s);
        assert!(out.is_finite(), "HPF state stayed poisoned at frame {i}");
        valid_energy += out.abs();
    }
    assert!(valid_energy > 10.0, "ch 0 must recover normal signal");

    // 3. MixSafetyLimiter guarantees finite output <= ceiling on EVERY pathological input
    let mut limiter = MixSafetyLimiter::new(48_000);
    limiter.set_ceiling_dbfs(f32::NAN); // safely falls back to -1.0 dBFS
    let ceiling = dbfs_to_linear(DEFAULT_LIMITER_CEILING_DBFS) + 1e-5;
    for &(l, r) in &[
        (f32::NAN, 0.5),
        (0.5, f32::NAN),
        (f32::INFINITY, f32::NEG_INFINITY),
        (1000.0, -1000.0),
        (1e-42, -1e-42),
    ] {
        let (ol, or) = limiter.process_stereo(l, r);
        assert!(ol.is_finite() && or.is_finite());
        assert!(ol.abs() <= ceiling && or.abs() <= ceiling);
        assert!(limiter.gain_reduction_db().is_finite());
    }

    // 4. DuganAutomixer never poisons envelopes or other channels on NaN / Inf spikes
    let mut dugan = DuganAutomixer::new(4, 48_000).expect("dugan");
    dugan.set_enabled(true);
    dugan.set_channel_weight_db(0, f32::NAN);
    for ch in 0..4 {
        dugan.set_channel_mode(ch, DuganMode::Auto);
    }
    let mut gains = [0.0f32; 4];
    dugan.compute_frame_gains(&[f32::NAN, f32::INFINITY, 0.5, -0.5], &mut gains);
    for &g in &gains {
        assert!(g.is_finite() && (0.0..=1.0).contains(&g), "bad gain {g}");
    }
    // Continue 2,000 normal frames: ch 2 speaking loudly should dominate cleanly
    for i in 0..2000 {
        let talk = (i as f32 * 0.08).sin() * 0.6;
        dugan.compute_frame_gains(&[0.001, 0.001, talk, 0.001], &mut gains);
        for (c, &g) in gains.iter().enumerate() {
            assert!(g.is_finite() && (0.0..=1.0).contains(&g));
            assert!(dugan.gain_reduction_db(c).is_finite());
        }
    }
    assert!(
        gains[2] > 0.70,
        "speaking channel 2 must recover cleanly after earlier NaN spike (got {})",
        gains[2]
    );
}

#[test]
fn dugan_and_limiter_100k_frame_soak_preserves_unity_and_ceiling() {
    let mut dugan = DuganAutomixer::new(8, 48_000).expect("dugan 8ch");
    dugan.set_enabled(true);
    for ch in 0..6 {
        dugan.set_channel_mode(ch, DuganMode::Auto);
    }
    dugan.set_channel_mode(6, DuganMode::Manual);
    dugan.set_channel_mode(7, DuganMode::Off);

    let mut limiter = MixSafetyLimiter::new(48_000);
    let mut tone = ToneGenerator::new(48_000, ToneConfig::default());
    tone.set_active(true);

    let ceiling = dbfs_to_linear(DEFAULT_LIMITER_CEILING_DBFS) + 1e-5;
    let mut frame = [0.0f32; 8];
    let mut gains = [0.0f32; 8];

    for i in 0..100_000usize {
        let active_talker = (i / 12_000) % 6;
        let t = tone.next_sample();
        for (ch, sample) in frame.iter_mut().enumerate() {
            *sample = if ch == active_talker { t * 6.0 } else { 0.0005 };
        }
        dugan.compute_frame_gains(&frame, &mut gains);

        // MANUAL always stays 1.0, OFF always stays 0.0 (after initial smoothing settle)
        if i > 10_000 {
            assert!((gains[6] - 1.0).abs() < 1e-3);
            assert!(gains[7] < 1e-3);
            let auto_sum: f32 = gains[..6].iter().sum();
            assert!(
                auto_sum <= 1.15,
                "Dugan AUTO total gain sum exceeded unity bound: {auto_sum} at frame {i}"
            );
        }

        let mut mix_l = 0.0f32;
        let mut mix_r = 0.0f32;
        for ch in 0..8 {
            mix_l += frame[ch] * gains[ch];
            mix_r += frame[ch] * gains[ch] * 0.9;
        }
        let (out_l, out_r) = limiter.process_stereo(mix_l, mix_r);
        assert!(out_l.is_finite() && out_r.is_finite());
        assert!(out_l.abs() <= ceiling && out_r.abs() <= ceiling);
    }
}

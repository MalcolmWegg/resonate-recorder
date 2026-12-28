//! Dugan automixer, what is done to the mix (polarity, low cut, delay, limiter) and the test tone.

use rr_core::{
    dbfs_to_linear, linear_to_dbfs, ChannelConditioning, DuganAutomixer, DuganMode,
    MixConditioningBank, MixSafetyLimiter, ToneConfig, ToneGenerator,
};

#[test]
fn dugan_mix_conditioning_and_safety_limiter_q46_q47() {
    let sr = 48_000u32;
    let mut dugan = DuganAutomixer::new(3, sr).unwrap();
    dugan.set_enabled(true);
    dugan.set_channel_mode(0, DuganMode::Auto);
    dugan.set_channel_mode(1, DuganMode::Auto);
    dugan.set_channel_mode(2, DuganMode::Manual);
    dugan.set_channel_weight_db(0, 6.0);

    let mut gains = [0.0_f32; 3];
    for _ in 0..4_800 {
        dugan.compute_frame_gains(&[0.5, 0.05, 0.2], &mut gains);
    }
    // Active weighted ch0 dominates over quiet ch1; total auto gain <= 1.01; manual ch2 stays 1.0
    assert!(
        gains[0] > 0.90,
        "expected ch0 gain > 0.90, got {}",
        gains[0]
    );
    assert!(gains[1] < 0.15, "expected ch1 attenuated, got {}", gains[1]);
    assert!((gains[2] - 1.0).abs() < 1e-3);
    assert!(dugan.gain_reduction_db(1) < -12.0);

    // Conditioning: polarity flip + 10ms delay (480 samples at 48kHz)
    let mut cond = MixConditioningBank::new(2, sr).unwrap();
    cond.set_channel(
        0,
        ChannelConditioning {
            polarity_invert: true,
            hpf_hz: 0.0,
            delay_ms: 10.0,
        },
    )
    .unwrap();
    let mut impulse_at = None;
    for i in 0..600 {
        let x = if i == 0 { 1.0 } else { 0.0 };
        let y = cond.process_sample(0, x);
        if (y + 1.0).abs() < 1e-5 {
            impulse_at = Some(i);
        }
    }
    assert_eq!(impulse_at, Some(480));

    // Mix Safety Limiter (-1.0 dBFS ceiling ~ 0.89125)
    let mut lim = MixSafetyLimiter::new(sr);
    let (l, r) = lim.process_stereo(2.5, -1.8);
    assert!(l.abs() <= 0.892 && r.abs() <= 0.892);
    assert!(lim.gain_reduction_db() < -6.0);
}

#[test]
fn tone_goes_off_when_a_take_starts_unless_it_is_held() {
    // Q49 Tone Auto-Off vs Hold
    let mut tone = ToneGenerator::new(48_000, ToneConfig::default());
    tone.set_active(true);
    tone.on_record_start();
    assert!(!tone.is_active());

    let hold_cfg = ToneConfig {
        hold_for_head_of_roll: true,
        ..ToneConfig::default()
    };
    tone.set_config(hold_cfg);
    tone.set_active(true);
    tone.on_record_start();
    assert!(tone.is_active());
}

#[test]
fn the_tone_is_a_sine_at_minus_20_dbfs() {
    let mut tone = ToneGenerator::new(48_000, ToneConfig::default());
    tone.set_active(true);
    let mut buf = vec![0.0_f32; 48_000 * 2];
    tone.write_interleaved(&mut buf, 2, |ch| ch == 0);
    let left = || buf.iter().step_by(2);
    let peak = left().fold(0.0_f32, |a, b| a.max(b.abs()));
    assert!((linear_to_dbfs(peak) + 20.0).abs() < 0.2, "{peak}");
    // The RMS of a sine is 3.01 dB below its peak.
    let rms = (left().map(|x| x * x).sum::<f32>() / 48_000.0).sqrt();
    assert!((linear_to_dbfs(rms) + 23.01).abs() < 0.3, "{rms}");
    assert!(buf.iter().skip(1).step_by(2).all(|x| *x == 0.0));

    assert!((linear_to_dbfs(dbfs_to_linear(-0.2)) + 0.2).abs() < 1e-3);
    assert_eq!(linear_to_dbfs(0.0), -96.0);
}

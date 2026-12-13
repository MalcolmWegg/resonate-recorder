//! Integration tests for `rr-core` 60fps metering ballistics, Q13 expanded broadcast scale,
//! Q14 auto-clear clip latch, and Q50 Pre/Post-Fader tap.

use rr_core::{
    broadcast_scale_norm, dbfs_to_linear, linear_to_dbfs, MeterBank, MeterTap, MeterZone,
    ToneConfig, ToneGenerator,
};

#[test]
fn reference_1khz_minus20_dbfs_peak_and_rms_accuracy() {
    let sr = 48_000u32;
    let mut bank = MeterBank::new(4, sr).unwrap();
    let mut tone = ToneGenerator::new(sr, ToneConfig::default());
    tone.set_active(true);

    // Feed 1.5 seconds of 1 kHz @ -20 dBFS sine into channel 0 (amplitude = 0.1)
    let block = 256usize;
    let mut buf = vec![0.0_f32; block * 4];
    for _ in 0..300 {
        buf.fill(0.0);
        tone.write_interleaved(&mut buf, 4, |ch| ch == 0);
        bank.process_interleaved(&buf, block);
    }

    let snap = bank.snapshot_channel(0).unwrap();
    // Peak of -20 dBFS sine is -20.0 dBFS (+/- 0.2 dB)
    assert!(
        (snap.peak_dbfs - (-20.0)).abs() < 0.2,
        "expected peak ~ -20 dBFS, got {}",
        snap.peak_dbfs
    );
    // RMS of sine is peak - 3.01 dB (~ -23.01 dBFS)
    assert!(
        (snap.rms_dbfs - (-23.01)).abs() < 0.3,
        "expected rms ~ -23.01 dBFS, got {}",
        snap.rms_dbfs
    );
    assert!(!snap.clipped);
    assert_eq!(snap.zone, MeterZone::Normal);

    // Silent channel stays at floor
    let silent = bank.snapshot_channel(1).unwrap();
    assert_eq!(silent.peak_dbfs, -96.0);
}

#[test]
fn expanded_broadcast_scale_and_clip_latch_q13_q14_q50() {
    assert!((broadcast_scale_norm(-60.0) - 0.0).abs() < 1e-6);
    assert!((broadcast_scale_norm(-24.0) - 0.40).abs() < 1e-6);
    assert!((broadcast_scale_norm(-12.0) - 0.70).abs() < 1e-6);
    assert!((broadcast_scale_norm(0.0) - 1.0).abs() < 1e-6);

    let mut bank = MeterBank::new(2, 48_000).unwrap();
    assert_eq!(bank.tap(), MeterTap::PreFader);
    bank.set_tap(MeterTap::PostFader);
    assert_eq!(bank.tap(), MeterTap::PostFader);

    // Inject -0.2 dBFS hot sample on ch 0 -> triggers clip latch (> -0.5 dBFS)
    let hot = dbfs_to_linear(-0.2);
    assert!(linear_to_dbfs(hot) > -0.5);
    bank.process_interleaved(&[hot, 0.1, 0.0, 0.0], 2);

    let ch0 = bank.snapshot_channel(0).unwrap();
    assert!(ch0.clipped);
    assert_eq!(ch0.zone, MeterZone::Clip);

    // Q14: Auto-clear on new REC start
    bank.clear_all_clips();
    assert!(!bank.snapshot_channel(0).unwrap().clipped);
}

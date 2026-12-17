use std::f32::consts::PI;

use rr_intelligence::{MixGuardianAnalyzer, MixGuardianConfig, QcIssueKind, QcMarker};

const SR: u32 = 48_000;
const BLOCK: usize = 2048;

fn make_analyzer() -> MixGuardianAnalyzer {
    let mut cfg = MixGuardianConfig::new(
        SR,
        vec![
            "Mix L".into(),
            "Mix R".into(),
            "Boom 1".into(),
            "Lav 1".into(),
        ],
    );
    cfg.boom_channels = vec![2];
    cfg.lav_channels = vec![3];
    cfg.cooldown_secs = 2.0;
    MixGuardianAnalyzer::new(cfg, BLOCK)
}

#[test]
fn detects_rf_wind_hum_phase_and_avoids_clean_speech_false_positives() {
    let mut mg = make_analyzer();
    let mut markers: Vec<QcMarker> = Vec::new();

    // 1. Clean 800 Hz + 1600 Hz speech-like tone in-phase on Boom & Lav -> ZERO false alarms.
    let mut clean = vec![0.0f32; BLOCK * 4];
    for f in 0..BLOCK {
        let t = f as f32 / SR as f32;
        let s = 0.14 * (2.0 * PI * 800.0 * t).sin() + 0.08 * (2.0 * PI * 1600.0 * t).sin();
        clean[f * 4 + 2] = s;
        clean[f * 4 + 3] = s;
    }
    mg.analyze_block(&clean, 0.5, "01:00:00:12", &mut markers);
    assert!(
        markers.is_empty(),
        "clean in-phase speech must emit 0 markers, got {markers:?}"
    );

    // 2. RF Dropout on Lav 1 (abrupt collapse from active speech to digital silence).
    let mut dropout = clean.clone();
    for f in 0..BLOCK {
        dropout[f * 4 + 3] = 0.0;
    }
    mg.analyze_block(&dropout, 3.0, "01:00:03:00", &mut markers);
    assert!(
        markers
            .iter()
            .any(|m| m.channel_index == 3 && m.kind == QcIssueKind::RfDropout),
        "expected RfDropout marker, got {markers:?}"
    );

    // 3. RF Squelch Hit on Lav 1 (extreme impulsive broadband burst).
    let mut squelch = vec![0.0f32; BLOCK * 4];
    for f in 0..BLOCK {
        // Low noise floor with crisp alternating-sign squelch burst spikes.
        squelch[f * 4 + 3] = if f < 24 {
            if f % 2 == 0 {
                0.92
            } else {
                -0.92
            }
        } else if f % 3 == 0 {
            0.002
        } else {
            -0.002
        };
    }
    mg.analyze_block(&squelch, 6.0, "01:00:06:00", &mut markers);
    assert!(
        markers
            .iter()
            .any(|m| m.channel_index == 3 && m.kind == QcIssueKind::RfSquelchHit),
        "expected RfSquelchHit marker, got {markers:?}"
    );

    // 4. 25 Hz Wind Rumble on Boom 1.
    let mut wind = vec![0.0f32; BLOCK * 4];
    for f in 0..BLOCK {
        let t = f as f32 / SR as f32;
        wind[f * 4 + 2] = 0.20 * (2.0 * PI * 25.0 * t).sin();
    }
    mg.analyze_block(&wind, 9.0, "01:00:09:00", &mut markers);
    assert!(
        markers
            .iter()
            .any(|m| m.channel_index == 2 && m.kind == QcIssueKind::WindRumble),
        "expected WindRumble marker, got {markers:?}"
    );

    // 5. 60 Hz HVAC Hum on Mix L and 120 Hz Ballast Hum on Mix R.
    let mut hum = vec![0.0f32; BLOCK * 4];
    for f in 0..BLOCK {
        let t = f as f32 / SR as f32;
        hum[f * 4] = 0.12 * (2.0 * PI * 60.0 * t).sin();
        hum[f * 4 + 1] = 0.12 * (2.0 * PI * 120.0 * t).sin();
    }
    mg.analyze_block(&hum, 12.0, "01:00:12:00", &mut markers);
    assert!(markers
        .iter()
        .any(|m| m.channel_index == 0 && m.kind == QcIssueKind::Hum60Hz));
    assert!(markers
        .iter()
        .any(|m| m.channel_index == 1 && m.kind == QcIssueKind::Hum120Hz));

    // 6. Boom-vs-Lav Phase Cancellation (Ø PHASE) with 1ms acoustic offset + polarity inversion.
    let mut phase = vec![0.0f32; BLOCK * 4];
    let delay = 48usize; // 1.0 ms @ 48kHz
    for f in 0..BLOCK {
        let t = f as f32 / SR as f32;
        let s = 0.18 * (2.0 * PI * 500.0 * t).sin() + 0.09 * (2.0 * PI * 1150.0 * t).sin();
        phase[f * 4 + 2] = s;
        if f + delay < BLOCK {
            phase[(f + delay) * 4 + 3] = -s;
        }
    }
    let before = markers.len();
    mg.analyze_block(&phase, 15.0, "01:00:15:00", &mut markers);
    assert!(
        markers[before..]
            .iter()
            .any(|m| m.channel_index == 3 && m.kind == QcIssueKind::PhaseCancellation),
        "expected PhaseCancellation marker, got {:?}",
        &markers[before..]
    );

    // Cooldown prevents duplicate spam within 2.0s window.
    let after_first_phase = markers.len();
    mg.analyze_block(&phase, 15.5, "01:00:15:12", &mut markers);
    assert_eq!(
        markers.len(),
        after_first_phase,
        "cooldown must prevent duplicate phase alerts"
    );
}

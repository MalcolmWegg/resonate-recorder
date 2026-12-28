//! Integration tests for tempo detection.

use std::f32::consts::TAU;

use rr_playback::detect_bpm;

#[test]
fn a_steady_beat_comes_back_with_its_tempo() {
    let sr = 48_000;
    let target_bpm = 125.0;
    let frames_per_beat = (sr as f64 * 60.0 / target_bpm).round() as usize;
    let total_bars = 8;
    let total_beats = total_bars * 4;
    let total_frames = total_beats * frames_per_beat;

    // Synthesize percussive rhythmic pulses: quiet bars 1..4, loud bars 5..8
    let mut mono = vec![0.0f32; total_frames];
    for beat in 0..total_beats {
        let start = beat * frames_per_beat;
        let amp = if beat < 16 { 0.2 } else { 0.85 };
        for i in 0..1500 {
            if start + i < total_frames {
                let env = (-(i as f32) / 350.0).exp();
                mono[start + i] = amp * env * (TAU * 110.0 * i as f32 / sr as f32).sin();
            }
        }
    }

    let est = detect_bpm(&mono, 1, sr).expect("detect bpm");
    assert!(
        (est.bpm - target_bpm).abs() <= 2.5,
        "expected ~{target_bpm} BPM, detected {:.2} (conf={:.2})",
        est.bpm,
        est.confidence
    );
    assert!(est.confidence > 0.25);
}

/// A steady 1 kHz tone has no beat: it must not come back as a confident tempo.
#[test]
fn steady_tone_reports_no_confident_tempo() {
    let sr = 48_000u32;
    let tone: Vec<f32> = (0..sr as usize * 10)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sr as f32).sin())
        .collect();
    let est = detect_bpm(&tone, 1, sr).expect("detect bpm");
    assert!(
        est.confidence < 0.2,
        "steady tone produced a confident tempo: {est:?}"
    );
}

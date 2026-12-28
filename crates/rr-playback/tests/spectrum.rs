//! Integration tests for the spectrum analyzer and its waterfall.

use std::f32::consts::TAU;

use rr_playback::SpectrumAnalyzer;

#[test]
fn spectrum_analyzer_and_waterfall_accuracy() {
    let sr = 48_000;
    let fft_size = 2048;
    let mut analyzer = SpectrumAnalyzer::new(fft_size, sr, 8).expect("analyzer");

    // Pure 1000 Hz sine at -6 dBFS (amplitude ~= 0.5012)
    let amp = 10.0_f32.powf(-6.0 / 20.0);
    let signal: Vec<f32> = (0..fft_size)
        .map(|i| (TAU * 1000.0 * i as f32 / sr as f32).sin() * amp)
        .collect();

    analyzer.analyze_window(&signal);
    let peak = analyzer.dominant_frequency();
    assert!(
        (peak.freq_hz - 1000.0).abs() <= 25.0,
        "expected 1000 Hz peak, got {} Hz",
        peak.freq_hz
    );
    assert!(
        (peak.magnitude_dbfs - (-6.0)).abs() <= 1.2,
        "expected ~-6 dBFS, got {:.2} dBFS",
        peak.magnitude_dbfs
    );

    // Feed silence next frame: peak hold retains near -6 dBFS minus decay; waterfall stores both
    let silence = vec![0.0f32; fft_size];
    analyzer.analyze_window(&silence);
    assert_eq!(analyzer.waterfall_len(), 2);
    assert!(analyzer.peak_hold_dbfs()[peak.bin] > -8.0);
    assert!(analyzer.waterfall_row(0).expect("newest")[peak.bin] < -100.0);
    assert!(analyzer.waterfall_row(1).expect("previous")[peak.bin] > -8.0);
}

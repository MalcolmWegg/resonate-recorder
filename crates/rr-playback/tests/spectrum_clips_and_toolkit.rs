//! Integration tests for Spectrum Analyzer + Waterfall Spectrogram, Channel-by-Channel Clip Finder,
//! Toolkit Signal/LTC Generator, PIN-Locked Guest Mode, and WildTrax re-exports.

use std::f32::consts::TAU;
use std::path::PathBuf;

use rr_bwf::{
    BextChunk, BwfWriter, IxmlMetadata, SampleFormat, TrackFunction, TrackInfo, WavFormat,
    WriterConfig,
};
use rr_playback::{
    recall_snapshot, scan_bwf_clips, BleDeviceKind, BleTimecodeDevice, BleTimecodeProvider,
    CartAction, GuestModeGuard, MockBleTimecodeProvider, NoteBank, RecallSafeMask, SessionSnapshot,
    SpectrumAnalyzer, ToolkitSignalGenerator, ToolkitSignalMode,
};
use rr_timecode::{FrameRate, LtcDecoder, Timecode};

fn trk(idx: u16, name: &str, function: TrackFunction) -> TrackInfo {
    TrackInfo {
        channel_index: idx,
        interleave_index: idx,
        name: name.to_string(),
        function,
    }
}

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

#[test]
fn bwf_channel_clip_and_peak_finder_with_timecode() {
    let path: PathBuf =
        std::env::temp_dir().join(format!("rr_playback_clips_{}.wav", std::process::id()));
    let sr = 48_000u32;
    let frames = 12_000;
    let fmt = WavFormat::new(4, sr, SampleFormat::Float32).expect("fmt");
    let start_tc = Timecode::new(10, 0, 0, 0);
    let bext = BextChunk {
        time_reference: start_tc
            .to_time_reference(FrameRate::Fps24, sr)
            .expect("tref"),
        ..Default::default()
    };
    let mut ixml = IxmlMetadata::default();
    ixml.speed.timecode_rate = "24/1".into();
    ixml.tracks = vec![
        trk(1, "Mix L", TrackFunction::Mix),
        trk(2, "Boom 1", TrackFunction::Iso),
        trk(3, "Lav 1", TrackFunction::Iso),
        trk(4, "Lav 2", TrackFunction::Iso),
    ];
    let cfg = WriterConfig::new(fmt, bext, ixml);

    let mut w = BwfWriter::create(&path, cfg).expect("create");
    let mut interleaved = vec![0.0f32; frames * 4];
    for f in 0..frames {
        let base = f * 4;
        interleaved[base] = 0.25; // Ch 0 clean (-12 dBFS)
        interleaved[base + 1] = if (4800..4810).contains(&f) { 0.99 } else { 0.1 }; // Ch 1 clip @ +0.1s
        interleaved[base + 2] = 0.20; // Ch 2 clean
                                      // Ch 3 has 2 separate clip regions
        interleaved[base + 3] = if (1000..1005).contains(&f) || (8000..8008).contains(&f) {
            0.98
        } else {
            0.05
        };
    }
    w.write_interleaved_f32(&interleaved).expect("write");
    w.finalize().expect("finalize");

    let report = scan_bwf_clips(&path, None).expect("scan clips");
    assert!(report.has_clips());
    assert_eq!(report.total_clip_events(), 3);
    assert_eq!(report.channels[0].clipped_samples, 0);
    assert_eq!(report.channels[1].track_name, "Boom 1");
    assert_eq!(report.channels[1].clipped_samples, 10);
    assert_eq!(report.channels[1].clip_events.len(), 1);
    assert_eq!(report.channels[1].clip_events[0].start_frame, 4800);
    assert_eq!(report.channels[1].clip_events[0].timecode.hours, 10);
    assert_eq!(report.channels[3].clip_events.len(), 2);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn toolkit_signal_gen_guest_mode_and_wildtrax_surface() {
    let sr = 48_000;
    let mut gen = ToolkitSignalGenerator::new(sr, FrameRate::Fps25).expect("gen");
    let mut fft = SpectrumAnalyzer::new(2048, sr, 2).expect("fft");

    // 1. Default 1 kHz @ -20 dBFS tone
    let tone: Vec<f32> = (0..2048).map(|_| gen.next_sample()).collect();
    fft.analyze_window(&tone);
    let p = fft.dominant_frequency();
    assert!((p.freq_hz - 1000.0).abs() <= 25.0);
    assert!((p.magnitude_dbfs - (-20.0)).abs() <= 1.5);

    // 2. Log sine sweep rises from low to high frequency
    gen.set_mode(ToolkitSignalMode::LogSineSweep {
        start_hz: 100.0,
        end_hz: 4000.0,
        duration_secs: 0.25,
    })
    .expect("sweep");
    let sweep: Vec<f32> = (0..12_000).map(|_| gen.next_sample()).collect();
    fft.analyze_window(&sweep[0..2048]);
    let f_low = fft.dominant_frequency().freq_hz;
    fft.analyze_window(&sweep[9500..9500 + 2048]);
    let f_high = fft.dominant_frequency().freq_hz;
    assert!(
        f_high > f_low * 3.0,
        "sweep did not rise: {f_low} -> {f_high}"
    );

    // 3. Pink noise has more low-band energy than high-band energy
    gen.set_mode(ToolkitSignalMode::PinkNoise).expect("pink");
    let pink: Vec<f32> = (0..2048).map(|_| gen.next_sample()).collect();
    fft.analyze_window(&pink);
    let mags = fft.magnitudes_dbfs();
    let low_avg: f32 = mags[2..20].iter().sum::<f32>() / 18.0;
    let high_avg: f32 = mags[200..600].iter().sum::<f32>() / 400.0;
    assert!(
        low_avg > high_avg,
        "pink noise tilt invalid: low={low_avg}, high={high_avg}"
    );

    // 4. Live SMPTE LTC mode decodes cleanly
    gen.set_mode(ToolkitSignalMode::SmpteLtc {
        rate: FrameRate::Fps25,
    })
    .expect("ltc");
    let ltc_buf: Vec<f32> = (0..sr as usize).map(|_| gen.next_sample()).collect();
    let mut dec = LtcDecoder::new(sr, FrameRate::Fps25).expect("dec");
    let mut frames = 0usize;
    dec.process_samples(&ltc_buf, |_| frames += 1);
    assert!(
        frames >= 20,
        "expected >=20 decoded 25fps LTC frames, got {frames}"
    );

    // 5. PIN-Locked Guest Mode
    let mut guest = GuestModeGuard::new("4821").expect("guest guard");
    assert!(guest.is_action_allowed(CartAction::ModifyConfiguration));
    guest.lock();
    assert!(guest.is_locked());
    assert!(guest.is_action_allowed(CartAction::TransportRollStop));
    assert!(guest.is_action_allowed(CartAction::HeadphoneMonitor));
    assert!(guest.is_action_allowed(CartAction::TakeNotes));
    assert!(!guest.is_action_allowed(CartAction::ModifyConfiguration));
    assert!(!guest.unlock("0000"));
    assert!(guest.unlock("4821"));
    assert!(guest.is_action_allowed(CartAction::ModifyConfiguration));

    // 6. WildTrax re-exports smoke check (NoteBank, Snapshots + Recall Safe, BLE TC)
    let notes = NoteBank::default();
    assert!(!notes.entries.is_empty());
    let mut live = SessionSnapshot {
        id: "live".into(),
        name: "Live".into(),
        track_names: vec!["Boom 1".into()],
        input_routing: vec![Some(0)],
        scene: "12A".into(),
        roll: "S001".into(),
        meter_layout_preset: "List".into(),
    };
    let cast_b = SessionSnapshot {
        id: "cast-b".into(),
        name: "Cast B".into(),
        track_names: vec!["Lav Bob".into()],
        input_routing: vec![Some(3)],
        scene: "99".into(),
        roll: "S009".into(),
        meter_layout_preset: "Grid".into(),
    };
    recall_snapshot(
        &mut live,
        &cast_b,
        RecallSafeMask {
            protect_slate_metadata: true,
            ..RecallSafeMask::default()
        },
    );
    assert_eq!(live.track_names, vec!["Lav Bob"]);
    assert_eq!(live.scene, "12A"); // protected by Recall Safe!

    let mut ble = MockBleTimecodeProvider::new();
    ble.add_device(BleTimecodeDevice {
        id: "tentacle-1".into(),
        name: "Tentacle E #1".into(),
        kind: BleDeviceKind::TentacleSync,
        rssi_dbm: -54,
        battery_percent: Some(92),
        connected: false,
    });
    assert_eq!(ble.scan().expect("scan").len(), 1);
}

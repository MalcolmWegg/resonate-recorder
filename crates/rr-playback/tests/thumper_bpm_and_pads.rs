//! Integration tests for Q16 50Hz Accented Thumper, Auto-BPM + Tap Tempo + BeatGrid + Auto-Sections,
//! Sample Pad Bank, and Sequential Review Playlist.

use std::f32::consts::TAU;

use rr_playback::{
    detect_bpm, detect_song_sections, BeatGrid, PlaylistItem, ReviewPlaylist, SamplePadBank,
    SamplePadSlotConfig, SpectrumAnalyzer, TapTempo, ThumperConfig, ThumperGenerator,
};
use rr_timecode::Timecode;

#[test]
fn q16_thumper_50hz_accented_downbeat_verified_by_fft() {
    let sr = 48_000;
    let grid = BeatGrid::new(120.0, 4, 0.0, sr).expect("120 bpm grid");
    let cfg = ThumperConfig {
        enabled: true,
        freq_hz: 50.0,
        accent_freq_offset_hz: 6.0,
        accent_gain_db: 3.0,
        decay_ms: 140.0,
        ..ThumperConfig::default()
    };
    let mut thumper = ThumperGenerator::new(sr, cfg).expect("thumper");

    // Render 2 full beats (1.0 second = 48,000 samples): Beat 1 at 0, Beat 2 at 24,000
    let mut out = vec![0.0f32; sr as usize];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = thumper.next_sample_for_grid(i as f64, &grid);
    }

    let beat1_peak = out[0..12_000]
        .iter()
        .copied()
        .fold(0.0f32, |a, b| a.max(b.abs()));
    let beat2_peak = out[24_000..36_000]
        .iter()
        .copied()
        .fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(
        beat1_peak > beat2_peak * 1.25,
        "Q16 Beat 1 must be louder than Beat 2 (b1={beat1_peak}, b2={beat2_peak})"
    );

    // Spectral check: Beat 2 peaks near 50 Hz; Beat 1 peaks slightly higher (~56 Hz)
    let mut fft = SpectrumAnalyzer::new(8192, sr, 2).expect("fft");
    fft.analyze_window(&out[0..8192]);
    let f1 = fft.dominant_frequency().freq_hz;
    fft.analyze_window(&out[24_000..24_000 + 8192]);
    let f2 = fft.dominant_frequency().freq_hz;
    assert!(
        (f2 - 50.0).abs() <= 12.0,
        "expected Beat 2 ~50 Hz, got {f2}"
    );
    assert!(
        f1 >= f2,
        "expected accented Beat 1 freq >= Beat 2 ({f1} vs {f2})"
    );
}

#[test]
fn auto_bpm_tap_tempo_beat_grid_and_section_detection() {
    let sr = 48_000;
    let target_bpm = 125.0;
    let frames_per_beat = (sr as f64 * 60.0 / target_bpm).round() as usize;
    let total_bars = 8;
    let total_beats = total_bars * 4;
    let total_frames = total_beats * frames_per_beat;

    // Synthesize percussive rhythmic pulses: quiet bars 1..4 (Intro), loud bars 5..8 (Chorus)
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

    let mut grid = BeatGrid::new(target_bpm, 4, 0.0, sr).expect("grid");
    let sections = detect_song_sections(&mono, 1, &grid);
    assert!(
        sections.len() >= 2,
        "expected Intro + energy shift section, got {:?}",
        sections
    );
    assert_eq!(sections[0].name, "Intro");
    // Second section should land on Bar 5 downbeat
    assert_eq!(sections[1].frame, grid.frame_for_bar_beat(5, 1));

    // BeatGrid snapping & nudging
    let bar2 = grid.frame_for_bar_beat(2, 1);
    assert_eq!(grid.snap_to_bar(bar2 + 400), bar2);
    assert_eq!(
        grid.pre_roll_bars_from(grid.frame_for_bar_beat(4, 1), 2),
        bar2
    );
    grid.nudge_downbeat(0.05);
    assert!((grid.downbeat_offset_secs - 0.05).abs() < 1e-6);

    // Tap Tempo at 120 BPM (0.5s intervals) + timeout reset
    let mut tap = TapTempo::default();
    assert!(tap.tap(0.0).is_none());
    let b1 = tap.tap(0.5).expect("2nd tap");
    assert!((b1 - 120.0).abs() < 0.01);
    let b2 = tap.tap(1.0).expect("3rd tap");
    assert!((b2 - 120.0).abs() < 0.01);
    // Timeout (> 2.5s) resets window cleanly
    assert!(tap.tap(5.0).is_none());
    let b3 = tap.tap(5.4).expect("150 bpm tap");
    assert!((b3 - 150.0).abs() < 0.01);
}

#[test]
fn sample_pad_bank_and_review_playlist() {
    let sr = 48_000;
    let mut bank = SamplePadBank::new(sr, 16).expect("pad bank");

    let pad0_pcm: Vec<f32> = (0..2048).flat_map(|_| [0.4f32, 0.4f32]).collect();
    let pad1_pcm: Vec<f32> = (0..2048).flat_map(|_| [0.2f32, 0.2f32]).collect();
    bank.load_pcm(
        0,
        2,
        pad0_pcm,
        SamplePadSlotConfig {
            name: "Airhorn".into(),
            loop_enabled: true,
            ..SamplePadSlotConfig::default()
        },
    )
    .expect("load pad 0");
    bank.load_pcm(
        1,
        2,
        pad1_pcm,
        SamplePadSlotConfig {
            name: "Room Tone".into(),
            ..SamplePadSlotConfig::default()
        },
    )
    .expect("load pad 1");

    bank.trigger(0).expect("trigger 0");
    bank.trigger(1).expect("trigger 1");
    assert!(bank.is_pad_active(0));
    assert!(bank.is_pad_active(1));

    // Solo pad 1 isolates it from pad 0
    bank.toggle_solo(1).expect("solo pad 1");
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    bank.render_stereo(&mut l, &mut r);
    // After 5ms fade-in (240 samples), only pad 1 (0.2) is audible
    assert!(
        (l[400] - 0.2).abs() < 0.02,
        "expected soloed pad1 ~0.2, got {}",
        l[400]
    );

    // Pad 0 loops past 2048 frames when not muted; panic mute stops all immediately
    for _ in 0..5 {
        bank.render_stereo(&mut l, &mut r);
    }
    assert!(bank.is_pad_active(0), "looping pad 0 should remain active");
    assert!(!bank.is_pad_active(1), "one-shot pad 1 should finish");
    bank.panic_mute_all();
    assert!(!bank.is_pad_active(0));

    // Review Playlist with Q17 per-song LTC offsets + JSON round-trip
    let mut pl = ReviewPlaylist::new("Music Video Shoot Day 1");
    pl.add_item(
        PlaylistItem::new("s1", "Track 1 — Opening", "songs/t1.wav")
            .with_ltc_hour(1)
            .expect("hr 1"),
    );
    pl.add_item(
        PlaylistItem::new("s2", "Track 2 — Dance Break", "songs/t2.wav")
            .with_ltc_hour(2)
            .expect("hr 2"),
    );
    assert_eq!(
        pl.current().expect("cur").ltc_start_offset,
        Timecode::new(1, 0, 0, 0)
    );
    assert_eq!(pl.next_item().expect("next").id, "s2");
    pl.reorder(1, 0).expect("reorder");
    assert_eq!(pl.current().expect("active preserved").id, "s2");

    let json = pl.to_json().expect("json");
    let roundtrip = ReviewPlaylist::from_json(&json).expect("parse json");
    assert_eq!(roundtrip, pl);
}

#[test]
fn sample_pad_wav_disk_load_fade_out_and_marker_bank_nav() {
    use rr_bwf::{BextChunk, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig};
    use rr_playback::{CueMarker, MarkerBank, ShowPlaybackConfig, ShowPlaybackEngine};

    let sr = 48_000u32;
    let path = std::env::temp_dir().join(format!("rr_playback_pad_{}.wav", std::process::id()));
    let fmt = WavFormat::new(2, sr, SampleFormat::Pcm16).expect("fmt");
    let cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
    let mut w = BwfWriter::create(&path, cfg).expect("create");
    let pcm: Vec<f32> = (0..4096).flat_map(|_| [0.5f32, 0.5f32]).collect();
    w.write_interleaved_f32(&pcm).expect("write");
    w.finalize().expect("finalize");

    // SamplePadBank::load_wav + smooth stop_pad fade-out
    let mut bank = SamplePadBank::new(sr, 4).expect("bank");
    bank.load_wav(0, &path, SamplePadSlotConfig::default())
        .expect("load wav");
    bank.trigger(0).expect("trigger");
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    bank.render_stereo(&mut l, &mut r);
    assert!(l[400] > 0.4);
    bank.stop_pad(0).expect("stop fade");
    bank.render_stereo(&mut l, &mut r);
    bank.render_stereo(&mut l, &mut r);
    assert!(!bank.is_pad_active(0));

    // ShowPlaybackEngine::load_bwf_song from disk
    let mut show = ShowPlaybackEngine::new(ShowPlaybackConfig::default()).expect("show");
    let song = show
        .load_bwf_song(&path, "Disk Song", Timecode::new(3, 0, 0, 0))
        .expect("load disk song");
    assert_eq!(song.total_frames, 4096);
    assert_eq!(show.current_ltc().hours, 3);

    // MarkerBank navigation & hotkey lookup
    let mut mb = MarkerBank::default();
    let mut m1 = CueMarker::new("v1", "Verse 1", 48_000);
    m1.hotkey = Some("F1".into());
    let mut m2 = CueMarker::new("c1", "Chorus 1", 96_000);
    m2.hotkey = Some("F2".into());
    mb.upsert(m2);
    mb.upsert(m1);
    assert_eq!(mb.markers()[0].id, "v1");
    assert_eq!(mb.find_by_hotkey("f2").expect("f2").id, "c1");
    assert_eq!(mb.next_after(50_000).expect("next").id, "c1");
    assert_eq!(mb.prev_before(90_000).expect("prev").id, "v1");
    mb.rename("v1", "Verse 1 (Updated)").expect("rename");
    assert_eq!(mb.get("v1").expect("get").name, "Verse 1 (Updated)");
    mb.remove("v1").expect("remove");
    assert_eq!(mb.markers().len(), 1);

    let _ = std::fs::remove_file(&path);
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

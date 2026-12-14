//! Integration tests for Take Review Player (BWF load, waveform scrub, Q11 Exclusive/Additive
//! soloing, and hard Record/Auto-Roll interlock).

use std::f32::consts::TAU;
use std::path::PathBuf;

use rr_bwf::{
    BextChunk, BwfWriter, IxmlMetadata, SampleFormat, TrackFunction, TrackInfo, WavFormat,
    WriterConfig,
};
use rr_core::SoloMode;
use rr_playback::{PlaybackError, TakePlayerState, TakeReviewPlayer};

fn temp_wav_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("rr_playback_{name}_{}.wav", std::process::id()))
}

fn trk(idx: u16, name: &str, function: TrackFunction) -> TrackInfo {
    TrackInfo {
        channel_index: idx,
        interleave_index: idx,
        name: name.to_string(),
        function,
    }
}

fn write_test_poly_bwf(path: &PathBuf, sr: u32, frames: usize) {
    let fmt = WavFormat::new(4, sr, SampleFormat::Pcm24).expect("valid wav format");
    let ixml = IxmlMetadata {
        tracks: vec![
            trk(1, "Mix L", TrackFunction::Mix),
            trk(2, "Mix R", TrackFunction::Mix),
            trk(3, "Boom 1", TrackFunction::Iso),
            trk(4, "Lav Alice", TrackFunction::Iso),
        ],
        ..Default::default()
    };
    let cfg = WriterConfig::new(fmt, BextChunk::default(), ixml);
    let mut w = BwfWriter::create(path, cfg).expect("create bwf");
    let mut interleaved = Vec::with_capacity(frames * 4);
    for f in 0..frames {
        let t = f as f32 / sr as f32;
        interleaved.push((TAU * 220.0 * t).sin() * 0.25); // ch 0: Mix L
        interleaved.push((TAU * 330.0 * t).sin() * 0.25); // ch 1: Mix R
        interleaved.push((TAU * 440.0 * t).sin() * 0.50); // ch 2: Boom 1
        interleaved.push((TAU * 880.0 * t).sin() * 0.75); // ch 3: Lav Alice
    }
    w.write_interleaved_f32(&interleaved).expect("write frames");
    w.finalize().expect("finalize bwf");
}

#[test]
fn bwf_load_scrub_waveform_and_q11_solo_modes() {
    let path = temp_wav_path("take_review");
    let sr = 48_000;
    let frames = 24_000; // 0.5 s
    write_test_poly_bwf(&path, sr, frames);

    let mut player = TakeReviewPlayer::new();
    let info = player.load_bwf(&path).expect("load bwf take");
    assert_eq!(info.sample_rate, sr);
    assert_eq!(info.channels, 4);
    assert_eq!(info.total_frames, frames as u64);

    // Waveform scrub overview
    let peaks = player
        .compute_waveform_peaks(3, 48)
        .expect("waveform peaks");
    assert_eq!(peaks.len(), 48);
    assert!(peaks.iter().all(|&(mn, mx)| mn < -0.6 && mx > 0.6));

    // Seek to 0.25 s
    player.seek_secs(0.25);
    assert_eq!(player.cursor_frame(), 12_000);

    // Q11 Exclusive solo default: solo ch 3 (Lav Alice), then ch 2 replaces it
    player.toggle_solo(3).expect("solo ch 3");
    player.toggle_solo(2).expect("exclusive switch to ch 2");
    player.play().expect("start playback");
    assert_eq!(player.state(), TakePlayerState::Playing);

    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    let rendered = player.render_stereo(&mut l, &mut r);
    assert_eq!(rendered, 512);
    // Ch 2 is centered with amplitude 0.5 -> L and R both ~0.5 * sqrt(0.5) ~= 0.353
    let max_l = l.iter().copied().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(max_l > 0.30 && max_l < 0.42, "exclusive ch2 max_l={max_l}");

    // Switch to Additive solo and add ch 3 -> amplitude increases
    player.set_solo_mode(SoloMode::Additive);
    player.toggle_solo(3).expect("add ch 3");
    player.render_stereo(&mut l, &mut r);
    let max_add = l.iter().copied().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(max_add > 0.60, "additive ch2+ch3 max_add={max_add}");

    // Clear solos + mute all channels -> silence
    player.clear_solos();
    for ch in 0..4 {
        player.set_mute(ch, true).expect("mute ch");
    }
    player.render_stereo(&mut l, &mut r);
    assert!(l.iter().all(|&s| s == 0.0));

    let _ = std::fs::remove_file(&path);
}

#[test]
fn hard_record_interlock_immediately_aborts_and_blocks_take_review() {
    let sr = 48_000;
    let mut pcm = Vec::with_capacity(sr as usize * 2);
    for f in 0..(sr as usize) {
        let s = (TAU * 1000.0 * f as f32 / sr as f32).sin() * 0.5;
        pcm.push(s);
        pcm.push(s);
    }

    let mut player = TakeReviewPlayer::new();
    player.load_pcm(sr, 2, pcm).expect("load pcm");
    player.play().expect("start playback");
    assert_eq!(player.state(), TakePlayerState::Playing);

    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    assert_eq!(player.render_stereo(&mut l, &mut r), 256);
    assert!(l.iter().any(|&s| s.abs() > 0.1));

    // Record / Auto-Roll triggers!
    player.set_record_interlock(true);
    assert!(player.is_record_interlock_active());
    assert_eq!(player.state(), TakePlayerState::Stopped);

    // Output immediately zeroes out and play() is rejected
    let rendered = player.render_stereo(&mut l, &mut r);
    assert_eq!(rendered, 0);
    assert!(l.iter().all(|&s| s == 0.0) && r.iter().all(|&s| s == 0.0));
    assert!(matches!(
        player.play(),
        Err(PlaybackError::RecordInterlockActive)
    ));

    // Releasing interlock restores review playback cleanly
    player.set_record_interlock(false);
    player.play().expect("play after record stop");
    assert_eq!(player.state(), TakePlayerState::Playing);
}

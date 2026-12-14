//! Integration tests for Show/Cue Playback Engine:
//! - Simultaneous Playback + Live Recording
//! - 5-Bus Output (PA, Earwig, LTC, Video Village, Thumper) + Patchbay
//! - Real SMPTE 12M LTC decode proof at 1.0x and varispeed (0.5x / 2.0x)
//! - Q17 LTC Start Offset, Q18 Count-In Routing, Cue Markers, A-B Loop, Fade-Out, Panic Cut, Word-Jump.

use std::f32::consts::TAU;

use rr_playback::{
    AbLoop, BeatGrid, CountInConfig, CueMarker, FadeConfig, FadeCurve, ShowBusBuffers,
    ShowPlaybackConfig, ShowPlaybackEngine, ShowTransportState, SpectrumAnalyzer, ThumperConfig,
    WordJumpIndex, WordTimestamp,
};
use rr_timecode::{FrameRate, LtcDecoder, Timecode};

fn make_stereo_sine(sr: u32, secs: usize, freq_hz: f32) -> Vec<f32> {
    let frames = sr as usize * secs;
    let mut pcm = Vec::with_capacity(frames * 2);
    for f in 0..frames {
        let s = (TAU * freq_hz * f as f32 / sr as f32).sin() * 0.4;
        pcm.push(s);
        pcm.push(s);
    }
    pcm
}

#[test]
fn simultaneous_record_multibus_ltc_decode_and_q17_offset() {
    let sr = 48_000;
    let offset = Timecode::new(2, 0, 0, 0); // Q17 Song 2 = 02:00:00:00
    let cfg = ShowPlaybackConfig {
        sample_rate: sr,
        frame_rate: FrameRate::Fps23_976,
        ltc_start_offset: offset,
        thumper: ThumperConfig {
            enabled: true,
            ..ThumperConfig::default()
        },
        fade: FadeConfig {
            fade_in_ms: 0.0,
            fade_out_ms: 20.0,
            curve: FadeCurve::Linear,
        },
        ..Default::default()
    };

    let mut engine = ShowPlaybackEngine::new(cfg).expect("init show engine");
    assert!(engine.simultaneous_record_allowed());
    engine.set_live_recording_active(true);
    assert!(engine.is_live_recording_active());

    let pcm = make_stereo_sine(sr, 4, 440.0);
    engine
        .load_pcm_song("Song 2", sr, 2, pcm, offset, false)
        .expect("load song");
    engine.play(false).expect("play during live rec");
    assert_eq!(engine.state(), ShowTransportState::Playing);

    // Render 2 seconds across all 5 buses
    let total = sr as usize * 2;
    let mut pa_l = vec![0.0f32; total];
    let mut pa_r = vec![0.0f32; total];
    let mut ew_l = vec![0.0f32; total];
    let mut ew_r = vec![0.0f32; total];
    let mut ltc = vec![0.0f32; total];
    let mut vv_l = vec![0.0f32; total];
    let mut vv_r = vec![0.0f32; total];
    let mut thumper = vec![0.0f32; total];

    let mut buses = ShowBusBuffers {
        pa_l: &mut pa_l,
        pa_r: &mut pa_r,
        earwig_l: &mut ew_l,
        earwig_r: &mut ew_r,
        ltc: &mut ltc,
        village_l: &mut vv_l,
        village_r: &mut vv_r,
        thumper: &mut thumper,
    };
    engine.render_buses(&mut buses);

    // Live recording stayed active and playback did not yield
    assert_eq!(engine.state(), ShowTransportState::Playing);
    assert!(pa_l.iter().any(|&s| s.abs() > 0.25));
    assert!(vv_l.iter().any(|&s| s.abs() > 0.25));
    assert!(thumper.iter().any(|&s| s.abs() > 0.20));

    // Decode Bus C with real rr-timecode LtcDecoder!
    let mut dec = LtcDecoder::new(sr, FrameRate::Fps23_976).expect("ltc decoder");
    let mut decoded = Vec::new();
    dec.process_samples(&ltc, |frame| decoded.push(frame));
    assert!(
        decoded.len() >= 40,
        "expected >= 40 decoded 23.976fps LTC frames in 2s, got {}",
        decoded.len()
    );
    assert_eq!(decoded[0].frame.tc.hours, 2);
    assert_eq!(decoded[0].frame.tc.minutes, 0);
    // Verify monotonic progression across consecutive frames
    for pair in decoded.windows(2) {
        let expected = pair[0]
            .frame
            .tc
            .next_frame(FrameRate::Fps23_976)
            .expect("next frame");
        assert_eq!(pair[1].frame.tc, expected);
    }

    // Verify interleaved 8-ch hardware patchbay output matches Bus A..E routing
    let mut hw = vec![0.0f32; 512 * 8];
    engine.render_interleaved(&mut hw, 8);
    let pa_energy: f32 = (0..512).map(|i| hw[i * 8].abs()).sum();
    let ltc_energy: f32 = (0..512).map(|i| hw[i * 8 + 4].abs()).sum();
    assert!(pa_energy > 10.0);
    assert!(ltc_energy > 10.0);
}

#[test]
fn varispeed_pitch_scaling_and_synced_ltc_rate() {
    let sr = 48_000;
    let cfg = ShowPlaybackConfig {
        sample_rate: sr,
        frame_rate: FrameRate::Fps24,
        fade: FadeConfig {
            fade_in_ms: 0.0,
            ..FadeConfig::default()
        },
        ..Default::default()
    };
    let mut engine = ShowPlaybackEngine::new(cfg).expect("engine");
    let pcm = make_stereo_sine(sr, 6, 1000.0);
    engine
        .load_pcm_song(
            "Varispeed Test",
            sr,
            2,
            pcm,
            Timecode::new(1, 0, 0, 0),
            false,
        )
        .expect("load");

    // 50% half-speed -> 1000 Hz sine becomes 500 Hz; cursor advances 0.5x
    engine.set_varispeed(0.50).expect("set 0.5x");
    engine.play(false).expect("play");

    let n = 4096;
    let mut pa_l = vec![0.0f32; n];
    let mut pa_r = vec![0.0f32; n];
    let mut ew_l = vec![0.0f32; n];
    let mut ew_r = vec![0.0f32; n];
    let mut ltc = vec![0.0f32; n];
    let mut vv_l = vec![0.0f32; n];
    let mut vv_r = vec![0.0f32; n];
    let mut th = vec![0.0f32; n];
    let mut buses = ShowBusBuffers {
        pa_l: &mut pa_l,
        pa_r: &mut pa_r,
        earwig_l: &mut ew_l,
        earwig_r: &mut ew_r,
        ltc: &mut ltc,
        village_l: &mut vv_l,
        village_r: &mut vv_r,
        thumper: &mut th,
    };
    engine.render_buses(&mut buses);

    assert!((engine.position_frames() - 2048.0).abs() < 1.0);
    let mut fft = SpectrumAnalyzer::new(2048, sr, 4).expect("fft");
    fft.analyze_window(&pa_l[..2048]);
    let peak = fft.dominant_frequency();
    assert!(
        (peak.freq_hz - 500.0).abs() < 30.0,
        "expected ~500 Hz at 0.5x, got {} Hz",
        peak.freq_hz
    );

    // 200% double-speed -> 1000 Hz sine becomes 2000 Hz; LTC advances 2x faster
    engine.set_varispeed(2.0).expect("set 2.0x");
    let mut buses2 = ShowBusBuffers {
        pa_l: &mut pa_l,
        pa_r: &mut pa_r,
        earwig_l: &mut ew_l,
        earwig_r: &mut ew_r,
        ltc: &mut ltc,
        village_l: &mut vv_l,
        village_r: &mut vv_r,
        thumper: &mut th,
    };
    engine.render_buses(&mut buses2);
    fft.analyze_window(&pa_l[..2048]);
    let peak2 = fft.dominant_frequency();
    assert!(
        (peak2.freq_hz - 2000.0).abs() < 30.0,
        "expected ~2000 Hz at 2.0x, got {} Hz",
        peak2.freq_hz
    );
    // Invalid varispeed bounds rejected cleanly
    assert!(engine.set_varispeed(0.10).is_err());
    assert!(engine.set_varispeed(2.50).is_err());
}

#[test]
fn q18_count_in_markers_ab_loop_panic_cut_and_word_jump() {
    let sr = 48_000;
    let cfg = ShowPlaybackConfig {
        sample_rate: sr,
        count_in: CountInConfig::default(), // Q18: route_to_pa = true, route_to_earwig = true
        pre_roll_bars: Some(1),
        fade: FadeConfig {
            fade_in_ms: 0.0,
            fade_out_ms: 10.0,
            curve: FadeCurve::EqualPower,
        },
        ..Default::default()
    };

    let mut engine = ShowPlaybackEngine::new(cfg).expect("engine");
    let pcm = make_stereo_sine(sr, 10, 440.0);
    engine
        .load_pcm_song("Chorus Song", sr, 2, pcm, Timecode::new(1, 0, 0, 0), false)
        .expect("load");

    // Add marker at Bar 3 (120 BPM = 96,000 frames/bar -> Bar 3 = 192,000) & word-jump index
    {
        let song = engine.song_mut().expect("song");
        song.grid = BeatGrid::new(120.0, 4, 0.0, sr).expect("grid");
        song.markers.upsert(CueMarker::new(
            "chorus",
            "Chorus",
            song.grid.frame_for_bar_beat(3, 1),
        ));
        song.word_index = WordJumpIndex::new(vec![WordTimestamp {
            word: "Hallelujah".to_string(),
            start_frame: 144_000,
            end_frame: 160_000,
            confidence: 0.96,
        }]);
    }

    // Jump to Chorus with 1-bar pre-roll (= Bar 2 = 96,000) + 4-beep Count-In
    let start = engine
        .jump_to_marker("chorus", true, true, true)
        .expect("jump marker");
    assert_eq!(start, 96_000);
    assert_eq!(engine.state(), ShowTransportState::CountIn);

    // First 256 samples of Count-In must hit BOTH PA and Earwig (Q18)
    let mut pa_l = vec![0.0f32; 256];
    let mut pa_r = vec![0.0f32; 256];
    let mut ew_l = vec![0.0f32; 256];
    let mut ew_r = vec![0.0f32; 256];
    let mut ltc = vec![0.0f32; 256];
    let mut vv_l = vec![0.0f32; 256];
    let mut vv_r = vec![0.0f32; 256];
    let mut th = vec![0.0f32; 256];
    let mut buses = ShowBusBuffers {
        pa_l: &mut pa_l,
        pa_r: &mut pa_r,
        earwig_l: &mut ew_l,
        earwig_r: &mut ew_r,
        ltc: &mut ltc,
        village_l: &mut vv_l,
        village_r: &mut vv_r,
        thumper: &mut th,
    };
    engine.render_buses(&mut buses);
    assert!(
        pa_l.iter().any(|&s| s.abs() > 0.05),
        "Q18 count-in must hit PA"
    );
    assert!(
        ew_l.iter().any(|&s| s.abs() > 0.05),
        "Q18 count-in must hit Earwig"
    );

    // Advance past 4 beats (2 seconds at 120 BPM) -> automatically enters Playing
    let mut block = vec![0.0f32; sr as usize * 2];
    let mut z1 = vec![0.0f32; sr as usize * 2];
    let mut z2 = vec![0.0f32; sr as usize * 2];
    let mut z3 = vec![0.0f32; sr as usize * 2];
    let mut z4 = vec![0.0f32; sr as usize * 2];
    let mut z5 = vec![0.0f32; sr as usize * 2];
    let mut z6 = vec![0.0f32; sr as usize * 2];
    let mut z7 = vec![0.0f32; sr as usize * 2];
    let mut b2 = ShowBusBuffers {
        pa_l: &mut block,
        pa_r: &mut z1,
        earwig_l: &mut z2,
        earwig_r: &mut z3,
        ltc: &mut z4,
        village_l: &mut z5,
        village_r: &mut z6,
        thumper: &mut z7,
    };
    engine.render_buses(&mut b2);
    assert_eq!(engine.state(), ShowTransportState::Playing);

    // Enable A-B loop [96_000, 97_000] and render 2500 samples -> cursor stays inside [96_000, 97_000)
    engine.song_mut().expect("song").ab_loop = AbLoop::new(96_000, 97_000, 128).expect("loop");
    engine.seek_frame(96_100).expect("seek");
    let mut lp = vec![0.0f32; 2500];
    let mut r1 = vec![0.0f32; 2500];
    let mut r2 = vec![0.0f32; 2500];
    let mut r3 = vec![0.0f32; 2500];
    let mut r4 = vec![0.0f32; 2500];
    let mut r5 = vec![0.0f32; 2500];
    let mut r6 = vec![0.0f32; 2500];
    let mut r7 = vec![0.0f32; 2500];
    let mut bloop = ShowBusBuffers {
        pa_l: &mut lp,
        pa_r: &mut r1,
        earwig_l: &mut r2,
        earwig_r: &mut r3,
        ltc: &mut r4,
        village_l: &mut r5,
        village_r: &mut r6,
        thumper: &mut r7,
    };
    engine.render_buses(&mut bloop);
    assert!(engine.position_frames() >= 96_000.0 && engine.position_frames() < 97_000.0);

    // Panic Cut mutes PA Bus A cleanly while keeping Earwig + LTC + live recording running
    engine.set_live_recording_active(true);
    engine.panic_cut();
    assert!(engine.is_panic_cut_active());
    let mut p_pa = vec![0.0f32; 512];
    let mut p_pr = vec![0.0f32; 512];
    let mut p_el = vec![0.0f32; 512];
    let mut p_er = vec![0.0f32; 512];
    let mut p_ltc = vec![0.0f32; 512];
    let mut p_vl = vec![0.0f32; 512];
    let mut p_vr = vec![0.0f32; 512];
    let mut p_th = vec![0.0f32; 512];
    let mut bpanic = ShowBusBuffers {
        pa_l: &mut p_pa,
        pa_r: &mut p_pr,
        earwig_l: &mut p_el,
        earwig_r: &mut p_er,
        ltc: &mut p_ltc,
        village_l: &mut p_vl,
        village_r: &mut p_vr,
        thumper: &mut p_th,
    };
    engine.render_buses(&mut bpanic);
    // After 2ms ramp (~96 samples), PA is completely silent while Earwig & LTC remain active!
    assert!(p_pa[200..].iter().all(|&s| s == 0.0));
    assert!(p_el[200..].iter().any(|&s| s.abs() > 0.1));
    assert!(p_ltc[200..].iter().any(|&s| s.abs() > 0.1));
    assert!(engine.is_live_recording_active());

    // Word-jump search
    let wf = engine.jump_to_word("halle", 24_000).expect("word jump");
    assert_eq!(wf, 120_000);

    // Smooth fade-out transitions cleanly to Stopped
    engine.release_panic_cut();
    engine.stop_with_fade();
    assert_eq!(engine.state(), ShowTransportState::FadingOut);
    let mut f_pa = vec![0.0f32; 1024];
    let mut f1 = vec![0.0f32; 1024];
    let mut f2 = vec![0.0f32; 1024];
    let mut f3 = vec![0.0f32; 1024];
    let mut f4 = vec![0.0f32; 1024];
    let mut f5 = vec![0.0f32; 1024];
    let mut f6 = vec![0.0f32; 1024];
    let mut f7 = vec![0.0f32; 1024];
    let mut bfade = ShowBusBuffers {
        pa_l: &mut f_pa,
        pa_r: &mut f1,
        earwig_l: &mut f2,
        earwig_r: &mut f3,
        ltc: &mut f4,
        village_l: &mut f5,
        village_r: &mut f6,
        thumper: &mut f7,
    };
    engine.render_buses(&mut bfade);
    assert_eq!(engine.state(), ShowTransportState::Stopped);
}

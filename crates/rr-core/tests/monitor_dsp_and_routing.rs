//! Integration tests for 512ch bitset, Monitor Matrix (Solo/PFL/Stereo Link/Q62 PL hard-block),
//! Dugan automixer, Mix-bus conditioning (polarity/HPF/delay/limiter), ASRC, Tone Q49, ASIO SHM,
//! and Virtual LTC -> `rr-timecode::LtcDecoder` end-to-end lock.

use rr_core::{
    AsioSharedRingHeader, AsrcResampler, AtomicChannelBitset, AudioBackend, AudioCallback,
    ChannelBitset, ChannelConditioning, ClockSyncState, CommsState, DuganAutomixer, DuganMode,
    MixConditioningBank, MixSafetyLimiter, MonitorMatrix, Patchbay, SoloMode, StreamConfig,
    ToneConfig, ToneGenerator, VirtualAudioBackend, VirtualBackendConfig, VirtualPacing,
    VirtualSignal, MAX_TRACKS,
};
use rr_timecode::{FrameRate, LtcDecoder, Timecode};

#[test]
fn bitset_512ch_and_atomic_exclusive() {
    let mut bs = ChannelBitset::empty();
    bs.set(0);
    bs.set(63);
    bs.set(64);
    bs.set(511);
    bs.set(999); // safely ignored
    assert_eq!(bs.count_ones(), 4);
    let ones: Vec<usize> = bs.iter_ones().collect();
    assert_eq!(ones, vec![0, 63, 64, 511]);
    assert_eq!(MAX_TRACKS, 512);

    let atomic = AtomicChannelBitset::empty();
    atomic.set(10);
    atomic.set(200);
    assert!(atomic.contains(10) && atomic.contains(200));
    atomic.set_exclusive(300);
    assert!(!atomic.contains(10) && !atomic.contains(200) && atomic.contains(300));
}

#[test]
fn q62_private_line_hard_blocked_from_mix_and_video_village() {
    let mut mm = MonitorMatrix::new(4).unwrap();
    let silence = [0.0_f32; 4];

    // Activate Private Line (PL) with strong talkback mic signal (0.75)
    mm.set_comms(CommsState {
        slate_active: false,
        private_line_active: true,
        print_slate_to_all_armed: false,
    });
    let out = mm.process_frame(&silence, 0.75, None, None, None);

    // INVARIANT: Bit-exact 0.0 on Cart Mix, Video Village, and Headphones!
    assert_eq!(out.cart_mix_l, 0.0);
    assert_eq!(out.cart_mix_r, 0.0);
    assert_eq!(out.video_village_l, 0.0);
    assert_eq!(out.video_village_r, 0.0);
    assert_eq!(out.headphone_l, 0.0);
    assert_eq!(out.headphone_r, 0.0);
    // Routed exclusively to Boom Op / A2 IFB bus
    assert!((out.boom_ifb - 0.75).abs() < 1e-6);

    // Now test SLATE: routes to Mix L/R, Video Village, and HP (dimmed), NOT blocked
    mm.set_comms(CommsState {
        slate_active: true,
        private_line_active: false,
        print_slate_to_all_armed: false,
    });
    let out_slate = mm.process_frame(&silence, 0.5, None, None, None);
    assert!((out_slate.cart_mix_l - 0.5).abs() < 1e-6);
    assert!((out_slate.video_village_r - 0.5).abs() < 1e-6);
    assert!(out_slate.headphone_l > 0.2);
}

#[test]
fn solo_exclusive_vs_additive_pfl_and_stereo_link_q11_q12() {
    let mut mm = MonitorMatrix::new(4).unwrap();
    mm.set_solo_mode(SoloMode::Exclusive);
    mm.set_solo(0, true);
    mm.set_solo(2, true);
    assert_eq!(
        mm.soloed_snapshot().iter_ones().collect::<Vec<_>>(),
        vec![2]
    );

    mm.set_solo_mode(SoloMode::Additive);
    mm.set_solo(1, true);
    assert_eq!(
        mm.soloed_snapshot().iter_ones().collect::<Vec<_>>(),
        vec![1, 2]
    );
    mm.clear_solos();
    assert!(!mm.soloed_snapshot().any());

    // Stereo link ch 0 & 1 -> muting ch 0 mutes ch 1; PFL bypasses mute!
    mm.set_stereo_link(0, true);
    mm.set_mute(0, true);
    let out_muted = mm.process_frame(&[0.5, 0.5, 0.0, 0.0], 0.0, None, None, None);
    assert_eq!(out_muted.cart_mix_l, 0.0);
    assert_eq!(out_muted.cart_mix_r, 0.0);

    mm.set_pfl(0, true);
    let out_pfl = mm.process_frame(&[0.5, 0.5, 0.0, 0.0], 0.0, None, None, None);
    assert!(
        out_pfl.headphone_l > 0.5,
        "PFL must monitor pre-mute signal"
    );
}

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
            hpf_enabled: false,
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
fn asrc_tone_q49_asio_shm_and_dante_name_sync() {
    let mut asrc = AsrcResampler::new(2, 48_000.0, 48_000.0).unwrap();
    asrc.set_drift_ppm(120.0);
    assert!((asrc.drift_ppm() - 120.0).abs() < 0.01);
    assert!(asrc
        .sync_state()
        .badge_label()
        .contains("Not Phase-Coherent"));
    assert!(!asrc.sync_state().is_phase_coherent());
    assert!(ClockSyncState::ClockLocked {
        latency_offset_samples: 0
    }
    .is_phase_coherent());

    let input = vec![0.5_f32; 256 * 2];
    let mut output = vec![0.0_f32; 256 * 2];
    let (consumed, written) = asrc.process_interleaved(&input, &mut output);
    assert!(consumed > 0 && written > 0);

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

    // ASIO shared memory header wire roundtrip
    let hdr = AsioSharedRingHeader::new(64, 48_000, 256, 8);
    let raw = hdr.to_le_bytes();
    assert_eq!(AsioSharedRingHeader::from_le_bytes(&raw).unwrap(), hdr);

    // Q42 Dante Name Sync preserves custom actor names unless overwrite_all=true
    let mut pb = Patchbay::new(4).unwrap();
    pb.sync_external_names(&[(2, "Lav Alice".into())], false);
    assert_eq!(pb.tracks()[2].name, "Lav Alice");
    pb.sync_external_names(&[(2, "Dante Ch 3".into())], false);
    assert_eq!(pb.tracks()[2].name, "Lav Alice");
    pb.sync_external_names(&[(2, "Dante Ch 3".into())], true);
    assert_eq!(pb.tracks()[2].name, "Dante Ch 3");
}

struct LtcCaptureCallback {
    decoder: LtcDecoder,
    decoded_frames: std::sync::Arc<std::sync::Mutex<Vec<Timecode>>>,
}

impl AudioCallback for LtcCaptureCallback {
    fn process(&mut self, input: &[f32], _output: &mut [f32], frames: usize) {
        for &s in &input[..frames] {
            if let Some(dec) = self.decoder.process_sample(s) {
                if let Ok(mut guard) = self.decoded_frames.try_lock() {
                    guard.push(dec.frame.tc);
                }
            }
        }
    }
}

#[test]
fn virtual_backend_ltc_locks_in_rr_timecode_decoder() {
    let start_tc = Timecode::validated(1, 0, 0, 0, FrameRate::Fps23_976).unwrap();
    let backend = VirtualAudioBackend::new(VirtualBackendConfig {
        default_signal: VirtualSignal::Ltc {
            fps: FrameRate::Fps23_976,
            start_tc,
        },
        channel_overrides: vec![],
        pacing: VirtualPacing::Accelerated,
        fault_mode: Default::default(),
        max_callbacks: Some(200), // 200 * 256 = 51,200 samples (~25 LTC frames)
    });
    let decoded = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let cb = LtcCaptureCallback {
        decoder: LtcDecoder::new(48_000, FrameRate::Fps23_976).unwrap(),
        decoded_frames: std::sync::Arc::clone(&decoded),
    };
    let cfg = StreamConfig {
        device_id: "virtual-64ch".into(),
        sample_rate: 48_000,
        input_channels: 1,
        output_channels: 0,
        buffer_frames: 256,
        exclusive_mode: false,
    };
    let mut stream = backend.open_stream(&cfg, Box::new(cb)).unwrap();
    stream.start().unwrap();
    while stream.is_running() {
        std::thread::sleep(Duration::from_millis(1));
    }
    stream.stop().unwrap();

    let frames = decoded.lock().unwrap();
    assert!(
        frames.len() >= 15,
        "expected >= 15 decoded LTC frames from VirtualAudioBackend, got {}",
        frames.len()
    );
    assert_eq!(frames[0].hours, 1);
}
use std::time::Duration;

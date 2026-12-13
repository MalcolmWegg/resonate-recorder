//! Integration tests for `rr-core` RAM budget math, `rtrb` pre-roll continuity,
//! contiguous armed Poly WAV packing, LTC exclusion, and Virtual 64ch capture.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rr_core::{
    create_audio_ring, AudioBackend, AudioCallback, AudioRingProducer, Patchbay, PreRollConfig,
    StreamConfig, VirtualAudioBackend, VirtualBackendConfig, VirtualPacing, VirtualSignal,
};

#[test]
fn ram_budget_matches_audio_pipeline_spec() {
    // 64ch * 48kHz * 10s * 4 bytes * 2 = 245,760,000 B
    let cfg_48k = PreRollConfig::new(64, 48_000, 10).unwrap();
    assert_eq!(cfg_48k.ram_budget_bytes(), 245_760_000);

    // 64ch * 192kHz * 10s * 4 bytes * 2 = 983,040,000 B
    let cfg_192k = PreRollConfig::new(64, 192_000, 10).unwrap();
    assert_eq!(cfg_192k.ram_budget_bytes(), 983_040_000);
}

#[test]
fn rolling_pre_roll_preserves_exact_chronological_window() {
    // 2ch, 48kHz, 3s pre-roll => 144,000 frames; use smaller custom 1s test at 44.1kHz
    let mut cfg = PreRollConfig::new(2, 44_100, 1).unwrap();
    cfg.safety_factor = 2;
    let (mut prod, mut cons) = create_audio_ring(cfg).unwrap();

    // Push 60,000 frames with monotonically increasing frame indices (wraps 44,100-frame history)
    let total_frames = 60_000usize;
    let block = 256usize;
    let mut tmp = vec![0.0_f32; block * 2];
    let mut scratch = vec![0.0_f32; 1024 * 2];

    let mut frame_id = 0usize;
    while frame_id < total_frames {
        let n = (total_frames - frame_id).min(block);
        for f in 0..n {
            let v = (frame_id + f) as f32;
            tmp[f * 2] = v;
            tmp[f * 2 + 1] = -v;
        }
        assert_eq!(prod.push_interleaved(&tmp[..n * 2]), n);
        cons.pump_idle_pre_roll(&mut scratch);
        frame_id += n;
    }

    assert_eq!(prod.stats().frames_dropped(), 0);
    assert_eq!(cons.pre_roll_buffered_frames(), 44_100);

    let mut extracted = Vec::new();
    let count = cons.take_pre_roll_into(&mut extracted);
    assert_eq!(count, 44_100);
    assert_eq!(extracted.len(), 44_100 * 2);

    let expected_first = (total_frames - 44_100) as f32;
    for f in 0..count {
        let exp = expected_first + f as f32;
        assert_eq!(extracted[f * 2], exp);
        assert_eq!(extracted[f * 2 + 1], -exp);
    }
    assert_eq!(cons.pre_roll_buffered_frames(), 0);
}

struct RingPushCallback {
    producer: AudioRingProducer,
}

impl AudioCallback for RingPushCallback {
    fn process(&mut self, input: &[f32], _output: &mut [f32], _frames: usize) {
        self.producer.push_interleaved(input);
    }
}

#[test]
fn virtual_64ch_stream_captures_zero_drops() {
    let ch = 64usize;
    let frames_per_block = 256usize;
    let target_blocks = 200u64; // 51,200 frames (~1.07s of 64ch audio)

    let ring_cfg = PreRollConfig::new(ch, 48_000, 3).unwrap();
    let (prod, mut cons) = create_audio_ring(ring_cfg).unwrap();
    let stats = prod.stats();

    let backend = VirtualAudioBackend::new(VirtualBackendConfig {
        default_signal: VirtualSignal::Sine {
            freq_hz: 1_000.0,
            amplitude: 0.1,
        },
        channel_overrides: vec![],
        pacing: VirtualPacing::Accelerated,
        fault_mode: Default::default(),
        max_callbacks: Some(target_blocks),
    });

    let devices = backend.enumerate_devices().unwrap();
    assert_eq!(devices.len(), 1);

    let mut stream_cfg = StreamConfig::default_cart(&devices[0].id);
    stream_cfg.input_channels = ch;
    stream_cfg.buffer_frames = frames_per_block;

    let mut stream = backend
        .open_stream(&stream_cfg, Box::new(RingPushCallback { producer: prod }))
        .unwrap();
    stream.start().unwrap();

    let received = Arc::new(Mutex::new(0u64));
    let mut drain_buf = vec![0.0_f32; 2048 * ch];
    let deadline = Instant::now() + Duration::from_secs(10);
    let expected_frames = target_blocks * frames_per_block as u64;

    while *received.lock().unwrap() < expected_frames {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for virtual stream"
        );
        let n = cons.pop_interleaved(&mut drain_buf);
        if n > 0 {
            *received.lock().unwrap() += n as u64;
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    stream.stop().unwrap();
    assert_eq!(stats.frames_dropped(), 0);
    assert_eq!(stats.frames_pushed(), expected_frames);
    assert_eq!(stats.frames_popped(), expected_frames);
}

#[test]
fn patchbay_contiguous_poly_packing_and_ltc_exclusion() {
    let mut pb = Patchbay::new(8).unwrap();
    // Disarm tracks 2 and 5 (0-based indices 1 and 4)
    pb.set_armed(1, false).unwrap();
    pb.set_armed(4, false).unwrap();
    // Assign physical input 7 (Track 8) as LTC timecode input -> auto-excluded from recording!
    pb.set_ltc_input_channel(Some(7));

    assert!(pb.is_input_ltc_muted(7));
    assert!(!pb.is_input_ltc_muted(0));

    let layout = pb.compile_armed_layout();
    // 8 tracks - 2 disarmed - 1 LTC excluded = 5 contiguous packed channels
    assert_eq!(layout.armed_count(), 5);
    let ch_indices: Vec<u16> = layout.entries.iter().map(|e| e.channel_index).collect();
    let interleave_indices: Vec<u16> = layout.entries.iter().map(|e| e.interleave_index).collect();
    assert_eq!(ch_indices, vec![1, 3, 4, 6, 7]);
    assert_eq!(interleave_indices, vec![1, 2, 3, 4, 5]);

    // Pack 2 frames of 8-channel input
    let raw: Vec<f32> = (0..16).map(|i| i as f32).collect();
    let mut packed = vec![0.0_f32; 2 * 5];
    assert_eq!(layout.pack_interleaved(&raw, 8, &mut packed), 2);
    assert_eq!(&packed[0..5], &[0.0, 2.0, 3.0, 5.0, 6.0]);
    assert_eq!(&packed[5..10], &[8.0, 10.0, 11.0, 13.0, 14.0]);

    // Explicit Aux override allows recording LTC channel
    pb.set_allow_record_ltc_aux(true);
    assert_eq!(pb.compile_armed_layout().armed_count(), 6);
}

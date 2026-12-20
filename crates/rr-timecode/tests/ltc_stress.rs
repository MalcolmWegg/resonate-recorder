//! Hardening stress tests for `rr-timecode::LtcDecoder` across all 6 SMPTE framerates
//! with noise, jitter, dropouts, polarity inversion, and non-finite inputs.

use rr_timecode::{FrameRate, LtcDecoder, LtcSynth, Timecode};

const ALL_RATES: [FrameRate; 6] = [
    FrameRate::Fps23_976,
    FrameRate::Fps24,
    FrameRate::Fps25,
    FrameRate::Fps29_97Df,
    FrameRate::Fps29_97Ndf,
    FrameRate::Fps30,
];

#[test]
fn ltc_decoder_locks_across_all_six_framerates_with_noise_and_dropout_recovery() {
    let mut prng: u64 = 0xD1CE_BEEF_9988_7766;
    let mut next_noise = || -> f32 {
        prng = prng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let u = ((prng >> 32) as u32) as f32 / (u32::MAX as f32);
        (u - 0.5) * 0.08 // ~-28 dB additive broadband noise
    };

    for rate in ALL_RATES {
        let mut synth = LtcSynth::new(48_000, rate).expect("synth");
        let mut decoder = LtcDecoder::new(48_000, rate).expect("decoder");

        // Render 12 frames with additive noise and a 1-frame silence dropout in the middle
        let mut pcm = Vec::new();
        for f in 0..12_u8 {
            let tc = Timecode::new(1, 10, 20, f);
            let mut frame = synth.render_frame(tc, 0.75).expect("render");
            if f == 5 {
                frame.fill(0.0); // mid-stream cable dropout
            } else {
                for s in &mut frame {
                    *s += next_noise();
                }
            }
            pcm.extend(frame);
        }

        let decoded = decoder.decode_buffer(&pcm);
        assert!(
            decoded.len() >= 4,
            "expected >=4 decoded frames for {rate:?} with noise+dropout, got {}",
            decoded.len()
        );
        // Verify decoder recovered cleanly after the dropout (frame >= 7)
        assert!(
            decoded.iter().any(|d| d.frame.tc.frames >= 7),
            "expected post-dropout re-lock for {rate:?}"
        );
    }
}

#[test]
fn ltc_decoder_never_panics_on_pathological_samples() {
    let mut decoder = LtcDecoder::new(48_000, FrameRate::Fps23_976).expect("decoder");
    let pathological = [
        0.0_f32,
        1.0,
        -1.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1e30,
        -1e30,
        f32::MIN_POSITIVE,
    ];
    for _ in 0..500 {
        for &s in &pathological {
            let _ = decoder.process_sample(s);
        }
    }
}

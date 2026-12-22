use super::*;
use rr_timecode::{DecodedLtcFrame, LtcDecoder};

const SR: u32 = 48_000;

fn target(tc: Timecode, rate: FrameRate, at: Instant, running: bool) -> LtcTarget {
    LtcTarget {
        tr: tc.to_time_reference(rate, SR).expect("tr") as f64,
        sample_rate: SR,
        at,
        rate,
        user_bits: UserBits([0x12, 0x22, 0x26, 0x07]),
        running,
    }
}

/// Render `blocks` of 480 samples with an output clock `ppm` fast and jittery callbacks.
fn render(
    out: &mut LtcOut,
    t0: Instant,
    from: u64,
    blocks: u64,
    ppm: f64,
    latency: Duration,
) -> Vec<f32> {
    let mut v = Vec::with_capacity(blocks as usize * 480);
    for b in from..from + blocks {
        let real = b as f64 * 0.01 / (1.0 + ppm * 1e-6);
        let jitter = [0.0, 0.0011, 0.0004, 0.0018][(b % 4) as usize];
        out.begin_block(t0 + Duration::from_secs_f64(real + jitter), latency);
        v.extend((0..480).map(|_| out.next_sample()));
    }
    v
}

fn decode(rate: FrameRate, samples: &[f32]) -> Vec<DecodedLtcFrame> {
    let mut d = LtcDecoder::new(SR, rate).expect("decoder");
    d.decode_buffer(samples)
}

#[test]
fn stays_within_a_tenth_of_a_frame_of_the_cart_clock() {
    for rate in [
        FrameRate::Fps23_976,
        FrameRate::Fps25,
        FrameRate::Fps29_97Df,
        FrameRate::Fps30,
    ] {
        for ppm in [-150.0, 0.0, 150.0] {
            let t0 = Instant::now();
            let latency = Duration::from_millis(20);
            let mut out = LtcOut::new(SR, rate);
            let start = Timecode::new(10, 0, 0, 0);
            out.set_target(target(start, rate, t0, true));
            let blocks = 6000;
            let s = render(&mut out, t0, 0, blocks, ppm, latency);
            let got = decode(rate, &s);
            let fps = rate.exact_fps_f64();
            assert!(
                got.len() as f64 > 60.0 * fps - 12.0,
                "{rate:?} {}",
                got.len()
            );
            let base = start.to_frame_count(rate).expect("fc") as f64;
            for f in &got {
                assert_eq!(f.frame.user_bits.to_compact_hex(), "12222607");
                let real = f.frame_start_sample as f64 / f64::from(SR) / (1.0 + ppm * 1e-6);
                let want = base + (real + latency.as_secs_f64()) * fps;
                let have = f.frame.tc.to_frame_count(rate).expect("fc") as f64;
                assert!(
                    (want - have).abs() < 0.1,
                    "{rate:?} {ppm} ppm: off by {:.3} frames",
                    want - have
                );
            }
            // No number skipped or repeated once running.
            for w in got.windows(2) {
                assert_eq!(w[0].frame.tc.next_frame(rate).expect("next"), w[1].frame.tc);
            }
        }
    }
}

#[test]
fn jumps_land_on_the_new_timecode_and_stopped_tc_holds_still() {
    let rate = FrameRate::Fps23_976;
    let t0 = Instant::now();
    let mut out = LtcOut::new(SR, rate);
    out.set_target(target(Timecode::new(1, 0, 0, 0), rate, t0, true));
    render(&mut out, t0, 0, 100, 0.0, Duration::ZERO);
    out.set_target(target(Timecode::new(23, 59, 58, 0), rate, t0, true));
    let s = render(&mut out, t0, 100, 200, 0.0, Duration::ZERO);
    let got = decode(rate, &s);
    let last = got.last().expect("frames").frame.tc;
    assert_eq!(
        (last.hours, last.minutes, last.seconds),
        (0, 0, 0),
        "{last:?}"
    );

    let held = Timecode::new(3, 4, 5, 6);
    out.set_target(target(held, rate, t0, false));
    let s = render(&mut out, t0, 300, 100, 0.0, Duration::ZERO);
    let got = decode(rate, &s[4004..]);
    assert!(got.len() > 15);
    assert!(got.iter().all(|f| f.frame.tc == held));
}

/// Seen live: another program opens the sound card and the reported latency is wrong for a
/// moment. A lasting change is followed, once.
#[test]
fn a_brief_latency_glitch_is_ignored_and_a_lasting_change_is_followed_once() {
    let rate = FrameRate::Fps23_976;
    let ms = Duration::from_millis;
    let t0 = Instant::now();
    let mut out = LtcOut::new(SR, rate);
    out.set_target(target(Timecode::new(1, 0, 0, 0), rate, t0, true));
    let mut s = render(&mut out, t0, 0, 200, 0.0, ms(20));
    s.extend(render(&mut out, t0, 200, 15, 0.0, ms(190)));
    s.extend(render(&mut out, t0, 215, 5, 0.0, ms(0)));
    s.extend(render(&mut out, t0, 220, 15, 0.0, ms(250)));
    s.extend(render(&mut out, t0, 235, 200, 0.0, ms(20)));
    let breaks = |s: &[f32]| {
        decode(rate, s)
            .windows(2)
            .filter(|w| w[0].frame.tc.next_frame(rate).expect("next") != w[1].frame.tc)
            .count()
    };
    assert_eq!(breaks(&s), 0);

    s.extend(render(&mut out, t0, 435, 300, 0.0, ms(120)));
    assert_eq!(breaks(&s), 1);
    let last = *decode(rate, &s).last().expect("frames");
    let real = last.frame_start_sample as f64 / f64::from(SR) + 0.12;
    let have = last.frame.tc.to_frame_count(rate).expect("fc") as f64 - 86_400.0;
    assert!((real * rate.exact_fps_f64() - have).abs() < 0.2);
}

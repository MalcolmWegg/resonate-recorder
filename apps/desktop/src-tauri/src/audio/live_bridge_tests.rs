//! Input and output driven like real sound cards: own clocks, own block sizes, late wake-ups.

use std::f64::consts::TAU;

use super::*;

struct Run {
    /// Output samples after the start (channel 1).
    out: Vec<f32>,
    /// Silent output frames after the start.
    holes: usize,
    most_waiting: usize,
}

/// `secs` of a 440 Hz tone. `late(i)` = how late (ms) output block `i` runs; a late sound card
/// asks for everything it missed at once, as ALSA does.
fn run(
    secs: f64,
    (in_block, in_hz, in_rate): (usize, f64, u32),
    (out_block, out_hz, out_rate): (usize, f64, u32),
    late: impl Fn(usize) -> f64,
) -> Run {
    let mut b = LiveBridge::new(out_rate);
    let mut got = Run {
        out: Vec::new(),
        holes: 0,
        most_waiting: 0,
    };
    let (mut pushed, mut played, mut block) = (0usize, 0usize, 0usize);
    let mut frame = [0.0; MAX_LIVE_IN_CHANNELS];
    while (played as f64) < secs * out_hz {
        let due = (played + out_block) as f64 / out_hz;
        let now = due + late(block) / 1000.0;
        while (pushed + in_block) as f64 / in_hz <= now {
            let tone: Vec<f32> = (pushed..pushed + in_block)
                .flat_map(|n| {
                    let v = (TAU * 440.0 * n as f64 / f64::from(in_rate)).sin() as f32 * 0.5;
                    [v, -v]
                })
                .collect();
            b.push(&tone, 2, in_rate);
            pushed += in_block;
        }
        let frames = ((now * out_hz) as usize - played).max(out_block);
        b.begin_block(frames);
        for _ in 0..frames {
            if b.next_frame(&mut frame) {
                assert_eq!(frame[0], -frame[1], "channels stay in step");
                got.out.push(frame[0]);
            } else if !got.out.is_empty() {
                got.holes += 1;
            }
        }
        b.end_block(frames);
        if played as f64 > secs * out_hz / 2.0 {
            got.most_waiting = got.most_waiting.max(b.waiting());
        }
        played += frames;
        block += 1;
    }
    got
}

/// Largest step between two neighbouring samples; a click is far above the tone's own.
fn roughest(out: &[f32]) -> f32 {
    out.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

const TONE_STEP: f32 = 0.5 * 2.0 * 3.15 * 440.0 / 48_000.0 * 1.02;

#[test]
fn devices_with_their_own_clocks_never_click() {
    // Long enough for the slower clock to fall a whole block behind at least twice.
    for (ppm, secs) in [
        (-200.0, 120.0),
        (-60.0, 340.0),
        (60.0, 340.0),
        (200.0, 120.0),
    ] {
        let r = run(
            secs,
            (480, 48_000.0 * (1.0 + ppm / 1e6), 48_000),
            (480, 48_000.0, 48_000),
            |_| 0.0,
        );
        assert_eq!(r.holes, 0, "{ppm} ppm");
        assert!(
            roughest(&r.out[2_400..]) < TONE_STEP,
            "{ppm} ppm: {}",
            roughest(&r.out[2_400..])
        );
        assert!(
            r.most_waiting < 2_400,
            "{ppm} ppm: {} waiting",
            r.most_waiting
        );
    }
}

#[test]
fn big_blocks_and_late_wake_ups_settle_without_holes() {
    // What ALSA did in the test machine: 50 ms in, 25 ms out, often a block late.
    let late = |i: usize| [0.0, 0.0, 4.0, 1.0, 24.0, 0.0, 3.0][i % 7];
    let r = run(
        120.0,
        (2_400, 48_000.0, 48_000),
        (1_200, 48_000.0, 48_000),
        late,
    );
    let settled = &r.out[10 * 48_000..];
    assert!(r.holes < 9_600, "only while settling: {}", r.holes);
    assert!(roughest(settled) < TONE_STEP, "{}", roughest(settled));
}

#[test]
fn equal_clocks_pass_the_sound_untouched() {
    // Also after an early hiccup had to be worked off.
    let mut r = run(
        100.0,
        (480, 48_000.0, 48_000),
        (480, 48_000.0, 48_000),
        |i| if i < 50 { (i % 3) as f64 * 6.0 } else { 0.0 },
    );
    r.out.drain(..80 * 48_000);
    let first = (0..4_800)
        .min_by(|a, b| {
            let off = |n: usize| {
                ((TAU * 440.0 * n as f64 / 48_000.0).sin() as f32 * 0.5 - r.out[0]).abs()
                    + ((TAU * 440.0 * (n + 1) as f64 / 48_000.0).sin() as f32 * 0.5 - r.out[1])
                        .abs()
            };
            off(*a).total_cmp(&off(*b))
        })
        .expect("start");
    for (i, v) in r.out.iter().take(480_000).enumerate() {
        let want = (TAU * 440.0 * (first + i) as f64 / 48_000.0).sin() as f32 * 0.5;
        assert!((v - want).abs() < 1e-6, "sample {i}");
    }
}

#[test]
fn different_rates_are_converted() {
    let r = run(
        60.0,
        (441, 44_100.0, 44_100),
        (480, 48_000.0, 48_000),
        |_| 0.0,
    );
    assert_eq!(r.holes, 0);
    let ups = r
        .out
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    let hz = ups as f64 / (r.out.len() as f64 / 48_000.0);
    assert!((hz - 440.0).abs() < 0.5, "{hz} Hz");
    assert!(roughest(&r.out[2_400..]) < TONE_STEP);
}

#[test]
fn the_widest_and_fastest_input_still_starts() {
    let mut b = LiveBridge::new(192_000);
    let block = vec![0.25_f32; 11_520 * MAX_LIVE_IN_CHANNELS];
    let mut frame = [0.0; MAX_LIVE_IN_CHANNELS];
    let mut heard = false;
    for _ in 0..8 {
        b.push(&block, MAX_LIVE_IN_CHANNELS, 192_000);
        b.begin_block(11_520);
        for _ in 0..11_520 {
            heard |= b.next_frame(&mut frame) && frame[MAX_LIVE_IN_CHANNELS - 1] == 0.25;
        }
        b.end_block(11_520);
    }
    assert!(heard);
}

#[test]
fn an_output_stall_does_not_leave_the_headphones_late() {
    // One block comes a second late; what piled up meanwhile must not stay as delay.
    let late = |i: usize| if i == 500 { 1_000.0 } else { 0.0 };
    let r = run(60.0, (480, 48_000.0, 48_000), (480, 48_000.0, 48_000), late);
    assert!(r.most_waiting < 2_600, "{} waiting", r.most_waiting);
}

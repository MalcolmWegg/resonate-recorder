use super::*;

const SR: u32 = 48_000;
type Sound = fn(i64) -> f32;

/// Something like a voice: a buzz with changing pitch and loudness.
fn voice(n: i64) -> f32 {
    let t = n as f32 / SR as f32;
    let pitch = 130.0 * t + 6.0 * (t * 5.0).sin();
    let loud = 0.15 + 0.1 * (t * 9.0).sin();
    let part = |k: f32| (std::f32::consts::TAU * pitch * k).sin() / (k * k);
    loud * (1..12).map(|k| part(k as f32)).sum::<f32>()
}

fn hum(n: i64) -> f32 {
    0.02 * (std::f32::consts::TAU * 100.0 * n as f32 / SR as f32).sin()
}

/// A square wave with bits of 24 samples, as timecode at 25 frames per second has it.
fn timecode(n: i64) -> f32 {
    let bit = n.div_euclid(24);
    let ones = bit.wrapping_mul(2_654_435_761).rem_euclid(97) < 48;
    let half = bit + i64::from(ones && n.rem_euclid(24) >= 12);
    [0.3, -0.3][half.rem_euclid(2) as usize]
}

fn tone(n: i64) -> f32 {
    0.1 * (std::f32::consts::TAU * 1_000.0 * n as f32 / SR as f32).sin()
}

/// A spark every 480 samples, as a dimmer makes them.
fn dimmer(n: i64) -> f32 {
    voice(n) * 0.1 + if n.rem_euclid(480) < 3 { 0.2 } else { 0.0 }
}

fn silence(_: i64) -> f32 {
    0.0
}

/// 20 s of sound, a spike after 10 s. `at(n, i)`: the sample the driver hands over at place `i`
/// of a block for sample `n`. Returns the block in which it was found out of step.
fn find(block: i64, sound: &[Sound], spikes: bool, at: impl Fn(i64, i64) -> i64) -> Option<i64> {
    let mut t = Tear::new(sound.len(), block as u32, SR);
    let middle = 10 * i64::from(SR) / block;
    (0..2 * middle).find(|b| {
        if spikes && *b == middle {
            t.spike();
        }
        let samples: Vec<f32> = (0..block)
            .flat_map(|i| {
                let n = b * block + i;
                let n = if *b >= middle { at(n, i) } else { n };
                sound.iter().map(move |s| s(n))
            })
            .collect();
        t.is_out_of_step(&samples)
    })
}

#[test]
fn a_torn_block_is_found_within_a_second() {
    let mixes: [&[Sound]; 4] = [
        &[voice],
        &[voice, silence, silence],
        &[timecode, voice, hum],
        &[tone, voice],
    ];
    for block in [64, 256, 480, 1_024, 2_048] {
        for sound in mixes {
            for new in [1, block / 3, block - 5] {
                let torn = |n: i64, i: i64| if i < new { n } else { n - 2 * block };
                let found = find(block, sound, true, torn).map(|b| b * block);
                let since = found.map(|n| n - 10 * i64::from(SR));
                assert!(
                    since.is_some_and(|n| (0..i64::from(SR)).contains(&n)),
                    "{block} {new} {since:?}"
                );
            }
        }
    }
}

#[test]
fn sound_that_is_whole_is_left_alone() {
    let mixes: [&[Sound]; 6] = [
        &[voice],
        &[timecode],
        &[tone],
        &[hum, dimmer],
        &[silence],
        &[timecode, voice, silence],
    ];
    for block in [64, 480, 1_024] {
        for sound in mixes {
            assert_eq!(find(block, sound, true, |n, _| n), None, "a spike");
            // Blocks were lost, and all is well again.
            assert_eq!(find(block, sound, true, |n, _| n + 5 * block), None);
            assert_eq!(find(block, sound, false, |n, _| n), None, "no spike");
        }
    }
}

/// Nobody noticed a spike: then it takes a little longer.
#[test]
fn a_tear_without_a_spike_is_found_too() {
    let torn = |n: i64, i: i64| if i < 160 { n } else { n - 960 };
    let found = find(480, &[voice, timecode], false, torn);
    assert!(
        found.is_some_and(|b| (1_150..1_250).contains(&b)),
        "{found:?}"
    );
}

/// Timecode is plugged in, or a tone starts, right after a spike.
#[test]
fn another_sound_is_not_a_tear() {
    let mut t = Tear::new(1, 480, SR);
    for (from, sound) in [(0, voice as Sound), (500, timecode), (1_000, tone)] {
        t.spike();
        for b in from..from + 500 {
            let samples: Vec<f32> = (0..480).map(|i| sound(b * 480 + i)).collect();
            assert!(!t.is_out_of_step(&samples), "{b}");
        }
    }
}

/// A dimmer is switched on whose sparks come almost as often as blocks do.
#[test]
fn sparks_are_not_a_tear() {
    for drift in [0.05, 0.2, -0.2, 1.0] {
        let mut t = Tear::new(2, 480, SR);
        for b in 0..20_000_i64 {
            let samples: Vec<f32> = (0..480)
                .flat_map(|i| {
                    let n = b * 480 + i;
                    let phase = (n as f64 * (1.0 + drift / 480.0)).rem_euclid(480.0);
                    let spark = if b > 500 && phase < 3.0 { 0.2 } else { 0.0 };
                    [voice(n), hum(n) + spark]
                })
                .collect();
            assert!(!t.is_out_of_step(&samples), "{drift} {b}");
        }
    }
}

/// The race between the driver and its interface is never won at the same place twice.
#[test]
fn a_tear_that_moves_is_found() {
    let torn = |n: i64, i: i64| {
        let at = 200 + (n / 480).wrapping_mul(7_919).rem_euclid(150);
        if i < at {
            n
        } else {
            n - 960
        }
    };
    for spike in [true, false] {
        assert!(find(480, &[voice, silence], spike, torn).is_some_and(|b| b > 1_000));
    }
}

/// A look half of which is torn must not be taken for what is usual.
#[test]
fn it_does_not_matter_when_a_tear_begins() {
    for start in 1_000..1_030 {
        for spike in [None, Some(start), Some(start - 7)] {
            let mut t = Tear::new(1, 480, SR);
            let found = (0..1_500_i64).find(|b| {
                if Some(*b) == spike {
                    t.spike();
                }
                let old = |i: i64| if *b >= start && i >= 200 { 960 } else { 0 };
                let block: Vec<f32> = (0..480).map(|i| voice(b * 480 + i - old(i))).collect();
                t.is_out_of_step(&block)
            });
            assert!(
                found.is_some_and(|b| b < start + 250),
                "{start} {spike:?} {found:?}"
            );
        }
    }
}

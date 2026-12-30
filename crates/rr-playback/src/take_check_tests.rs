use super::*;

const RATE: u32 = 48_000;

/// Noise that is always the same.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// A room (-60 dBFS) with bursts of something like speech in it, changing in pitch.
fn talk(secs: usize, seed: u32) -> Vec<f32> {
    let (mut noise, mut phase, mut shape) = (Noise(seed), 0.0f32, 0.0f32);
    (0..secs * RATE as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let pause = t % 6.0 > 3.5;
            let word = ((t * 1.3 + seed as f32).sin() * (t * 7.1).sin()).max(0.0);
            let word = if pause { 0.0 } else { word };
            phase += (110.0 + 40.0 * (t * 2.3).sin()) / RATE as f32;
            shape += 0.2 * (noise.next() - shape);
            word * 0.2 * ((phase.fract() * 2.0 - 1.0) + shape) + 0.0017 * noise.next()
        })
        .collect()
}

fn check(tracks: &[Vec<f32>]) -> Vec<Found> {
    let mut c = TakeCheck::new(tracks.len(), RATE, 0.95, 50);
    let mixed: Vec<f32> = (0..tracks[0].len())
        .flat_map(|i| tracks.iter().map(move |t| t[i]))
        .collect();
    // Blocks of an odd size: where one ends must not matter.
    mixed.chunks(1777 * tracks.len()).for_each(|b| c.push(b));
    c.end();
    c.found().0
}

fn at(f: &Found) -> f64 {
    f.start as f64 / f64::from(RATE)
}

#[test]
fn a_good_take_has_nothing() {
    assert_eq!(check(&[talk(30, 7), talk(30, 9)]), []);
}

#[test]
fn a_short_dropout_is_found_where_it_is() {
    for ms in [15, 60, 700] {
        let mut t = talk(20, 7);
        let from = 9 * RATE as usize;
        t[from..from + ms * 48].fill(0.0);
        let found = check(&[talk(20, 9), t]);
        assert_eq!(found.len(), 1, "{ms} ms: {found:?}");
        assert_eq!((found[0].track, found[0].what), (1, Trouble::Dropout));
        assert!((at(&found[0]) - 9.0).abs() < 0.02, "{found:?}");
        let long = (found[0].end - found[0].start) as f64 / 48.0;
        assert!((long - ms as f64).abs() < 12.0, "{ms} ms: {long}");
    }
}

#[test]
fn a_radio_that_stays_away_is_lost_once() {
    let mut t = talk(40, 7);
    t[8 * RATE as usize..].fill(0.0);
    let found = check(&[t]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].what, Trouble::Lost);
    assert!((at(&found[0]) - 8.0).abs() < 0.02);
}

#[test]
fn a_track_nobody_uses_is_not_lost() {
    assert_eq!(check(&[vec![0.0; 20 * RATE as usize]]), []);
}

#[test]
fn hum_is_found_under_a_voice_and_the_voice_alone_is_no_hum() {
    for hz in [50.0f32, 60.0] {
        let mut t = talk(30, 7);
        for (i, s) in t.iter_mut().enumerate() {
            *s += 0.004 * (std::f32::consts::TAU * 2.0 * hz * i as f32 / RATE as f32).sin();
        }
        let found = check(&[t]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(matches!(found[0].what, Trouble::Hum(h, db) if h == hz && (db + 51.0).abs() < 1.5));
    }
}

/// Timecode as it comes over a cable: a level change at each bit, and one more inside a 1.
fn timecode(fps: f64, secs: usize, hour: u32, user: u64) -> Vec<f32> {
    let nominal = fps.ceil() as u32;
    let bit = |n: u64| -> bool {
        let (frame, b) = ((n / 80) as u32, n % 80);
        let (secs, f) = (frame / nominal + hour * 3600, frame % nominal);
        let bcd = |v: u32| u64::from(v % 10) | u64::from(v / 10) << 8;
        let (s, m, h) = (secs % 60, secs / 60 % 60, secs / 3600);
        let time = bcd(f) | bcd(s) << 16 | bcd(m) << 32 | bcd(h) << 48;
        if b < 64 {
            (time | user) >> b & 1 == 1
        } else {
            0b1011_1111_1111_1100u32 >> (b - 64) & 1 == 1
        }
    };
    let (mut level, mut slow, mut last) = (0.3f32, 0.0f32, 0u64);
    let rate = f64::from(RATE);
    (0..secs * RATE as usize)
        .map(|i| {
            let half = (i as f64 / rate * fps * 160.0) as u64;
            if half != last && (half.is_multiple_of(2) || bit(half / 2)) {
                level = -level;
            }
            last = half;
            slow += 0.5 * (level - slow);
            slow
        })
        .collect()
}

#[test]
fn timecode_is_no_hum_at_any_rate() {
    for fps in [24.0 / 1.001, 24.0, 25.0, 30.0 / 1.001, 30.0] {
        for (hour, user) in [(1, 0), (17, 0xA0B0_10C0_20D0_7000)] {
            let found = check(&[timecode(fps, 20, hour, user)]);
            assert_eq!(found, [], "{fps} fps");
        }
    }
}

#[test]
fn hum_after_timecode_on_the_same_track_is_found() {
    let mut t = timecode(25.0, 10, 1, 0);
    t.extend(talk(20, 7));
    for (i, s) in t.iter_mut().enumerate().skip(10 * RATE as usize) {
        *s += 0.004 * (std::f32::consts::TAU * 100.0 * i as f32 / RATE as f32).sin();
    }
    let found = check(&[t]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(matches!(found[0].what, Trouble::Hum(50.0, _)));
    assert!(at(&found[0]) > 9.0, "{found:?}");
}

#[test]
fn wind_is_one_find_from_where_it_begins() {
    let mut t = talk(30, 7);
    let (mut noise, mut low) = (Noise(3), [0.0f32; 2]);
    for s in &mut t[10 * RATE as usize..16 * RATE as usize] {
        low[0] += 0.003 * (noise.next() * 9.0 - low[0]);
        low[1] += 0.003 * (low[0] - low[1]);
        *s += low[1];
    }
    let found = check(&[t]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(matches!(found[0].what, Trouble::Rumble(_)));
    assert!((at(&found[0]) - 10.0).abs() < 1.0, "{found:?}");
}

#[test]
fn a_mic_the_wrong_way_round_is_found_at_any_distance() {
    let boom = talk(30, 7);
    let lav = |ms: usize, sign: f32| -> Vec<f32> {
        let mut noise = Noise(11);
        let from = |i: usize| i.checked_sub(ms * 48).map_or(0.0, |i| boom[i]);
        (0..boom.len())
            .map(|i| sign * from(i) + 0.001 * noise.next())
            .collect()
    };
    for ms in [0, 3, 9] {
        assert_eq!(check(&[boom.clone(), lav(ms, 0.7)]), [], "{ms} ms");
        let found = check(&[boom.clone(), lav(ms, -0.7)]);
        assert_eq!(found.len(), 1, "{ms} ms: {found:?}");
        assert_eq!((found[0].track, found[0].what), (1, Trouble::Reversed(0)));
    }
}

#[test]
fn a_clip_is_among_them() {
    let mut t = talk(5, 7);
    t[100_000] = 0.99;
    let found = check(&[t]);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].start, found[0].what),
        (100_000, Trouble::Clip(0.99))
    );
}

#[test]
fn a_take_full_of_holes_is_counted_in_full() {
    let mut t = talk(80, 7);
    for i in 0..70 {
        let from = (5 + i) * RATE as usize;
        t[from..from + 4000].fill(0.0);
    }
    let mut c = TakeCheck::new(1, RATE, 0.95, 50);
    c.push(&t);
    let (found, more) = c.found();
    assert_eq!((found.len(), more), (50, 20));
}

fn speech() -> Vec<(String, Vec<f32>)> {
    let dir = std::env::var("RR_SPEECH").expect("RR_SPEECH");
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .expect("dir")
        .flatten()
        .map(|f| {
            let bytes = std::fs::read(f.path()).expect("read");
            let four = bytes.as_chunks::<4>().0.iter();
            let t = four.map(|b| f32::from_le_bytes(*b));
            (f.file_name().to_string_lossy().into_owned(), t.collect())
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// Real recordings: `RR_SPEECH=folder of .f32 files (48 kHz, mono)`.
#[test]
#[ignore = "needs recordings of real speech"]
fn how_much_real_speech_sets_it_off() {
    let secs = |t: &Vec<f32>| t.len() / RATE as usize;
    let count =
        |all: &[Found], is: fn(&Trouble) -> bool| all.iter().filter(|f| is(&f.what)).count();
    let (mut total, mut takes) = (0, 0);
    let (mut hums, mut drops, mut put, mut right, mut wrong) = (0, 0, 0, 0, 0);
    for (name, t) in speech() {
        (total, takes) = (total + secs(&t), takes + 1);
        for x in check(std::slice::from_ref(&t)) {
            let long = (x.end - x.start) as f64 / 48e3;
            println!("{name} {:.2}s {long:.3}s {:?}", at(&x), x.what);
        }
        // Hum at -50 dBFS and a hole of 20 ms every 15 s.
        let mut bad = t.clone();
        for (i, s) in bad.iter_mut().enumerate() {
            *s += 0.0045 * (std::f32::consts::TAU * 120.0 * i as f32 / RATE as f32).sin();
        }
        for at in (7..secs(&t)).step_by(15) {
            let from = at * RATE as usize;
            bad[from..from + 960].fill(0.0);
            put += 1;
        }
        let found = check(&[bad]);
        hums += count(&found, |w| matches!(w, Trouble::Hum(..))).min(1);
        drops += count(&found, |w| matches!(w, Trouble::Dropout));
        // A boom 2 m away in a room, and the lav.
        let mut random = Noise(t.len() as u32 | 1);
        let echoes: Vec<(usize, f32)> = (0..40)
            .map(|i| {
                (
                    400 + i * 90 + (random.next().abs() * 80.0) as usize,
                    random.next() * 0.35,
                )
            })
            .collect();
        let boom: Vec<f32> = (0..t.len())
            .map(|i| {
                let from = |ago: usize| i.checked_sub(ago).map_or(0.0, |i| t[i]);
                let room: f32 = echoes.iter().map(|(ago, g)| g * from(*ago)).sum();
                0.5 * from(280) + 0.5 * room + 0.0005 * random.next()
            })
            .collect();
        let is = |w: &Trouble| matches!(w, Trouble::Reversed(_));
        wrong += count(&check(&[t.clone(), boom.clone()]), is);
        let upside_down = boom.iter().map(|s| -s).collect();
        right += count(&check(&[t, upside_down]), is);
    }
    println!("{total} s in {takes} takes. Hum found in {hums}, {drops} of {put} holes");
    println!("Reversed: found in {right}, false alarms {wrong}");
}

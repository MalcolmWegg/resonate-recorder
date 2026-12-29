use super::*;
use std::sync::mpsc;

fn steady(value: i16, frames: usize) -> Arc<Pcm> {
    Arc::new(Pcm {
        data: [value, value / 2].repeat(frames),
        channels: 2,
        rate: 48_000,
    })
}

fn how(ways: &[Way]) -> How {
    How {
        speed: 1.0,
        ways: ways.to_vec(),
        ..How::default()
    }
}

#[test]
fn a_song_is_added_to_its_outputs_only_and_ends() {
    let mut mix = PlayMix::default();
    mix.play("song", steady(16384, 1000), how(&[(0, 2), (1, 3)]));
    let mut out = [0.1_f32; 4 * 600];
    mix.add_to(&mut out, 4, 48_000);
    assert!(out[2] < 0.12, "it fades in");
    let last = &out[4 * 599..];
    assert_eq!(last[..2], [0.1, 0.1], "the mix is as it was");
    assert!((last[2] - 0.6).abs() < 1e-3 && (last[3] - 0.35).abs() < 1e-3);
    assert!((mix.playing()[0].pos_secs - 0.0125).abs() < 1e-6);
    mix.add_to(&mut out, 4, 48_000);
    assert!(mix.playing().is_empty(), "over");
    let mut out = [0.0_f32; 4];
    mix.add_to(&mut out, 4, 48_000);
    assert_eq!(out, [0.0; 4]);
}

#[test]
fn speed_place_and_loop() {
    let ramp = Arc::new(Pcm {
        data: (0..4800).map(|n| n as i16).collect(),
        channels: 1,
        rate: 48_000,
    });
    let mut mix = PlayMix::default();
    let mut half = how(&[(0, 0), (1, 1)]);
    (half.speed, half.from_secs) = (0.5, 0.05);
    mix.play("a", Arc::clone(&ramp), half);
    let mut out = vec![0.0_f32; 2 * 1000];
    mix.add_to(&mut out, 2, 48_000);
    let pos = mix.playing()[0].pos_secs;
    assert!((pos - (0.05 + 500.0 / 48_000.0)).abs() < 1e-6, "{pos}");
    assert!(
        (out[1998] * 32768.0 - 2899.5).abs() < 0.1,
        "between two samples"
    );
    assert!(
        (out[1998] - out[1999]).abs() < 1e-9,
        "one channel, both sides"
    );
    // 44.1 kHz on a 48 kHz output runs at its own speed; a loop goes round.
    let mut round = how(&[(0, 0)]);
    round.repeat_secs = Some((0.02, 0.04));
    let slow = Arc::new(Pcm {
        data: vec![0; 44_100],
        channels: 1,
        rate: 44_100,
    });
    mix.play("a", slow, round);
    let mut second = vec![0.0_f32; 2 * 48_000 / 10];
    mix.add_to(&mut second, 2, 48_000);
    let pos = mix.playing()[0].pos_secs;
    assert!((0.02..0.0401).contains(&pos), "{pos}");
    // A loop without a length does not hang.
    let mut none = how(&[(0, 0)]);
    none.repeat_secs = Some((0.03, 0.03));
    mix.play("a", ramp, none);
    mix.add_to(&mut second, 2, 48_000);
    mix.add_to(&mut second, 2, 48_000);
    assert!(mix.playing().is_empty());
}

#[test]
fn stop_fades_out_and_the_next_song_can_begin_at_once() {
    let mut mix = PlayMix::default();
    mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
    let mut out = vec![0.0_f32; 480];
    mix.add_to(&mut out, 1, 48_000);
    mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
    assert_eq!(mix.playing().len(), 1);
    let mut out = vec![0.0_f32; 480];
    mix.add_to(&mut out, 1, 48_000);
    let step = out
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(step < 0.01, "no click: {step}");
    mix.stop("song");
    assert!(mix.playing().is_empty());
    mix.add_to(&mut out, 1, 48_000);
    mix.stop("song");
    assert!(mix.voices.is_empty());
}

fn level_after(mix: &mut PlayMix, frames: usize) -> f32 {
    let mut out = vec![0.0_f32; frames];
    mix.add_to(&mut out, 1, 48_000);
    out[frames - 1]
}

#[test]
fn long_fades_and_a_panic_in_the_middle_of_one() {
    let mut mix = PlayMix::default();
    let slow = How {
        fade_in_secs: 1.0,
        ..how(&[(0, 0)])
    };
    mix.play("song", steady(16384, 480_000), slow);
    assert!((level_after(&mut mix, 24_000) - 0.125).abs() < 1e-3);
    assert!((level_after(&mut mix, 24_000) - 0.5).abs() < 1e-3);
    mix.fade_out("song", 2.0);
    assert!(mix.playing().is_empty(), "for the screen it has stopped");
    assert!((level_after(&mut mix, 48_000) - 0.125).abs() < 1e-3);
    // Pressed again with another fade: it does not take longer now.
    mix.fade_out("song", 10.0);
    assert!((level_after(&mut mix, 24_000) - 0.031).abs() < 1e-3);
    mix.stop_sounds();
    assert_eq!(level_after(&mut mix, 480), 0.0);
    mix.stop("song");
    assert!(mix.voices.is_empty());
}

#[test]
fn timecode_goes_with_the_song_from_before_it_begins_and_round_the_loop() {
    let rate = FrameRate::Fps25;
    let mut mix = PlayMix::default();
    let with_tc = How {
        from_secs: -1.0,
        speed: 0.8,
        repeat_secs: Some((0.0, 2.0)),
        tc: Some(SongTc {
            start: 90_000.0,
            rate,
            output: 2,
        }),
        ..how(&[(0, 0), (1, 1)])
    };
    mix.play("song", steady(16384, 480_000), with_tc);
    let mut out = vec![0.0_f32; 3 * 48_000 * 5];
    mix.add_to(&mut out, 3, 48_000);
    let song = out.as_chunks::<3>().0.iter().position(|f| f[0] != 0.0);
    assert!(song.is_some_and(|n| n.abs_diff(60_000) < 3), "{song:?}");
    let mut dec = rr_timecode::LtcDecoder::new(48_000, rate).expect("decoder");
    let read = out
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|f| dec.process_sample(f[2]));
    let all: Vec<_> = read
        .map(|f| (f.frame.tc.format(rate), f.frame_start_sample))
        .collect();
    let at = |tc: &str| all.iter().find(|(t, _)| t == tc).map(|(_, at)| *at);
    // One second before the song, at 80 % that is 1.25 s.
    assert!(all.iter().any(|(tc, _)| tc.starts_with("00:59:59")));
    assert!(at("01:00:00:00").is_some_and(|n| n.abs_diff(60_000) < 6));
    // The loop ends at 2 s of the song, and the timecode is back at its start with it.
    let round = all.iter().filter(|(tc, _)| tc.as_str() == "01:00:00:05");
    assert_eq!(round.count(), 2);
    assert!(all.iter().all(|(tc, _)| !tc.starts_with("01:00:02")));
    // Stopped: quiet at once, no torn frame over the next song.
    mix.stop("song");
    let mut out = [1.0_f32; 3 * 10];
    out.fill(0.0);
    mix.add_to(&mut out, 3, 48_000);
    assert!(out
        .as_chunks::<3>()
        .0
        .iter()
        .all(|f| f[2] == 0.0 && f[0] > 0.0));
}

#[test]
fn a_stream_waits_for_a_slow_drive_and_says_when_it_ends() {
    let (tx, rx) = mpsc::sync_channel(4);
    let ended = Arc::new(AtomicBool::new(false));
    let mut mix = PlayMix::default();
    mix.stream("take", rx, Arc::clone(&ended));
    let mut out = vec![0.0_f32; 2 * 480];
    mix.add_to(&mut out, 2, 48_000);
    assert!(out.iter().all(|s| *s == 0.0) && !ended.load(Ordering::Relaxed));
    assert!(tx.send(vec![0.25; 2 * 100]).is_ok());
    mix.add_to(&mut out, 2, 48_000);
    assert_eq!((out[199], out[200]), (0.25, 0.0));
    drop(tx);
    mix.add_to(&mut out, 2, 48_000);
    assert!(ended.load(Ordering::Relaxed));
    let (_tx, rx) = mpsc::sync_channel(1);
    ended.store(false, Ordering::Relaxed);
    mix.stream("take", rx, Arc::clone(&ended));
    mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
    mix.stop_sounds();
    assert!(mix.playing().is_empty() && !ended.load(Ordering::Relaxed));
    mix.play("song", steady(16384, 48_000), how(&[(0, 0)]));
    mix.end_streams();
    assert!(ended.load(Ordering::Relaxed), "made for the outputs before");
    assert_eq!(mix.playing().len(), 1);
    mix.clear();
    assert!(mix.playing().is_empty(), "the outputs were closed");
}

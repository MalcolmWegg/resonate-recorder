use super::*;

const SR: f32 = 48_000.0;

fn settled(t: &mut Talkback, slate: bool, private: bool, mic: Option<f32>) -> TalkFrame {
    let mut f = t.next(slate, private, mic, SR);
    for _ in 0..480 {
        f = t.next(slate, private, mic, SR);
    }
    f
}

fn keep(mic: &TalkbackInput, block: &[f32], ch: usize) -> Vec<f32> {
    let mut gate = SlateGate::default();
    let mut kept = block.to_vec();
    mic.clean(&mut kept, ch, 48_000, Duration::ZERO, &mut gate);
    kept
}

#[test]
fn only_the_mic_is_silenced_for_recording() {
    let block: Vec<f32> = (1..=6).map(|v| v as f32).collect();
    let mic = TalkbackInput::default();
    assert_eq!(keep(&mic, &block, 3), block);
    mic.set(Some(1));
    for (slate, private) in [(false, false), (true, false), (false, true), (true, true)] {
        mic.open(slate, private);
        let kept = keep(&mic, &block, 3);
        assert_eq!(kept, [1.0, 0.0, 3.0, 4.0, 0.0, 6.0], "no track is chosen");
    }
    mic.set(Some(3));
    assert_eq!(keep(&mic, &block, 3), block, "no such input");
}

/// The mic is spoken into all the time. Its channel of what is kept, for one second in blocks
/// of 10 ms, while `keys` works the keys.
fn spoken(mic: &TalkbackInput, behind: Duration, keys: impl Fn(usize)) -> Vec<f32> {
    let mut gate = SlateGate::default();
    let block = vec![0.5_f32; 480 * 2];
    let mut out = Vec::new();
    for n in 0..100 {
        keys(n);
        let mut kept = block.clone();
        mic.clean(&mut kept, 2, 48_000, behind, &mut gate);
        assert!(kept.iter().step_by(2).all(|s| *s == 0.5), "the other input");
        out.extend(kept.iter().skip(1).step_by(2));
    }
    out
}

#[test]
fn the_slate_track_has_slate_and_silence_at_all_other_times() {
    let mic = TalkbackInput::default();
    mic.set(Some(1));
    mic.keep_slate(true);
    let got = spoken(&mic, Duration::ZERO, |n| {
        mic.open((20..60).contains(&n), false)
    });
    let at = |block: usize| &got[block * 480..(block + 1) * 480];
    assert!(at(19).iter().chain(at(61)).all(|s| *s == 0.0));
    assert!(at(21).iter().chain(at(59)).all(|s| *s == 0.5));
    let steps = got.windows(2).map(|w| (w[1] - w[0]).abs());
    assert!(steps.fold(0.0, f32::max) < 0.003, "a click");
}

#[test]
fn a_private_line_never_gets_onto_the_slate_track() {
    let mic = TalkbackInput::default();
    mic.set(Some(1));
    mic.keep_slate(true);
    // From SLATE straight to PRIVATE LINE: not one sample more, not even the fade.
    let got = spoken(&mic, Duration::ZERO, |n| mic.open(n < 50, n >= 50));
    assert!(got[49 * 480..50 * 480].iter().all(|s| *s == 0.5));
    assert!(got[50 * 480..].iter().all(|s| *s == 0.0));
    // Both at once cannot be, and if it were, the private line counts.
    mic.open(true, true);
    assert!(!mic.slate_is_kept(Duration::ZERO));
    // The other way round: its last words may still be on their way, longer on a computer that
    // was busy.
    mic.open(false, true);
    mic.open(true, false);
    assert!(!mic.slate_is_kept(Duration::ZERO));
    std::thread::sleep(PRIVATE_TAIL + Duration::from_millis(20));
    assert!(mic.slate_is_kept(Duration::ZERO));
    assert!(!mic.slate_is_kept(Duration::from_secs(2)));
}

#[test]
fn a_private_line_is_added_to_ifb_2_alone() {
    let f = settled(&mut Talkback::default(), false, true, Some(0.5));
    assert_eq!((f.mix, f.phones, f.phones_dim), (0.0, 0.0, 1.0));
    assert_eq!(f.ifb1, (0.0, 1.0));
    assert_eq!(f.ifb2.0, 0.5);
    assert!((f.ifb2.1 - 0.1).abs() < 1e-6, "programme 20 dB down");
}

#[test]
fn a_slate_is_heard_by_everyone_and_dims_the_phones() {
    let f = settled(&mut Talkback::default(), true, false, Some(0.5));
    assert_eq!((f.mix, f.phones, f.ifb1.0, f.ifb2.0), (0.5, 0.25, 0.5, 0.5));
    for programme in [f.phones_dim, f.ifb1.1, f.ifb2.1] {
        assert!((programme - 0.1).abs() < 1e-6);
    }
}

#[test]
fn without_a_mic_slate_is_a_tone_and_private_line_is_nothing() {
    let mut t = Talkback::default();
    let loudest = (0..4_800).fold(0.0_f32, |p, _| p.max(t.next(true, false, None, SR).mix));
    assert!((loudest - 0.09).abs() < 0.002, "{loudest}");
    let f = settled(&mut Talkback::default(), false, true, None);
    assert_eq!((f.mix, f.ifb1, f.ifb2), (0.0, (0.0, 1.0), (0.0, 1.0)));
}

#[test]
fn the_mic_opens_and_closes_without_a_step_and_closes_fully() {
    let mut t = Talkback::default();
    let mut last = 0.0;
    for i in 0..960 {
        let v = t.next(false, i < 480, Some(1.0), SR).ifb2.0;
        assert!((v - last).abs() < 0.005, "step at {i}");
        last = v;
    }
    assert_eq!(last, 0.0);
}

/// Three inputs: a boom, the talkback mic, timecode. 10 ms blocks; `keys` works the keys.
fn all_kept(mic: &TalkbackInput, keys: impl Fn(usize)) -> [Vec<f32>; 3] {
    let mut gate = SlateGate::default();
    let block = [0.25_f32, 0.5, 0.125].repeat(480);
    let mut out: [Vec<f32>; 3] = Default::default();
    for n in 0..100 {
        keys(n);
        let mut kept = block.to_vec();
        mic.clean(&mut kept, 3, 48_000, Duration::ZERO, &mut gate);
        for frame in kept.as_chunks::<3>().0 {
            for (all, s) in out.iter_mut().zip(frame) {
                all.push(*s);
            }
        }
    }
    out
}

#[test]
fn slate_on_all_tracks_leaves_timecode_alone_and_lets_no_private_word_through() {
    let mic = TalkbackInput::default();
    mic.set(Some(1));
    mic.slate_on_all(true);
    mic.keep_timecode_clean(Some(2));
    let [boom, own, ltc] = all_kept(&mic, |n| mic.open((20..60).contains(&n), n >= 60));
    assert!(boom[..20 * 480].iter().all(|s| *s == 0.25));
    assert!(boom[21 * 480..60 * 480].iter().all(|s| *s == 0.75));
    assert!(
        boom[60 * 480..].iter().all(|s| *s == 0.25),
        "not one sample of PRIVATE LINE"
    );
    assert!(own.iter().all(|s| *s == 0.0), "no slate track is chosen");
    assert!(ltc.iter().all(|s| *s == 0.125));
    // Not asked for: only the track that is.
    let mic = TalkbackInput::default();
    mic.set(Some(1));
    mic.keep_slate(true);
    let [boom, own, _] = all_kept(&mic, |_| mic.open(true, false));
    assert!(boom.iter().all(|s| *s == 0.25) && own.ends_with(&[0.5]));
}

#[test]
fn without_a_mic_the_tone_goes_on_all_tracks() {
    let mic = TalkbackInput::default();
    mic.slate_on_all(true);
    mic.keep_timecode_clean(Some(2));
    let [boom, _, ltc] = all_kept(&mic, |n| mic.open((20..60).contains(&n), false));
    let top = |part: &[f32]| part.iter().fold(0.0_f32, |t, s| t.max((s - 0.25).abs()));
    assert_eq!(top(&boom[..20 * 480]), 0.0);
    assert!((top(&boom[30 * 480..50 * 480]) - TONE_LEVEL).abs() < 0.002);
    assert_eq!(top(&boom[61 * 480..]), 0.0);
    assert!(ltc.iter().all(|s| *s == 0.125));
}

#[test]
fn the_sync_beep_is_a_frame_long_on_every_track_and_in_every_ear() {
    let mic = TalkbackInput::default();
    mic.set(Some(1));
    mic.keep_timecode_clean(Some(2));
    // Also while PRIVATE LINE is open, of which nothing gets through with it.
    let [boom, own, ltc] = all_kept(&mic, |n| {
        mic.open(false, true);
        if n == 10 || n == 50 {
            mic.beep();
        }
    });
    let first = boom.iter().position(|s| (s - 0.25).abs() > 0.01);
    assert!(
        first.is_some_and(|n| (4_800..4_820).contains(&n)),
        "{first:?}"
    );
    let long = boom[..24_000].iter().filter(|s| **s != 0.25).count();
    assert!((1_800..1_925).contains(&long), "{long} samples");
    assert!(boom[24_000..].iter().any(|s| *s > 0.4), "the second one");
    let louder = boom
        .iter()
        .zip(&own)
        .all(|(b, o)| (b - 0.25 - o).abs() < 1e-6);
    assert!(louder, "the same beep, without the mic");
    assert!(ltc.iter().all(|s| *s == 0.125));

    let mut t = Talkback::default();
    t.beep();
    let all: Vec<_> = (0..4_800).map(|_| t.next(false, false, None, SR)).collect();
    let top = |f: fn(&TalkFrame) -> f32| all.iter().fold(0.0_f32, |t, x| t.max(f(x)));
    let tops = [
        top(|f| f.mix),
        top(|f| f.phones),
        top(|f| f.ifb1.0),
        top(|f| f.ifb2.0),
    ];
    assert!(
        tops.iter().all(|t| (t - BEEP_LEVEL).abs() < 0.01),
        "{tops:?}"
    );
    assert!(all[2_000..].iter().all(|f| f.mix == 0.0));
}

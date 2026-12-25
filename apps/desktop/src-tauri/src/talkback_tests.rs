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
    mic.kept(block, ch, 48_000, Duration::ZERO, &mut gate)
        .into_owned()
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
        let kept = mic.kept(&block, 2, 48_000, behind, &mut gate);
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

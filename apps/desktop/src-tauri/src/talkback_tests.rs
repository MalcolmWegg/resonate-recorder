use super::*;

const SR: f32 = 48_000.0;

fn settled(t: &mut Talkback, slate: bool, private: bool, mic: Option<f32>) -> TalkFrame {
    let mut f = t.next(slate, private, mic, SR);
    for _ in 0..480 {
        f = t.next(slate, private, mic, SR);
    }
    f
}

#[test]
fn only_the_mic_is_silenced_for_recording() {
    let block: Vec<f32> = (1..=6).map(|v| v as f32).collect();
    let mic = TalkbackInput::default();
    assert!(matches!(mic.silenced(&block, 3), Cow::Borrowed(b) if b == block));
    mic.set(Some(1));
    assert_eq!(*mic.silenced(&block, 3), [1.0, 0.0, 3.0, 4.0, 0.0, 6.0]);
    mic.set(Some(3));
    assert_eq!(
        *mic.silenced(&block, 3),
        block,
        "this interface has no such input"
    );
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

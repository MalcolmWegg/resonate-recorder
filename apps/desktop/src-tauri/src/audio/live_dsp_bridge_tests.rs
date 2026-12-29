use super::*;
use rr_timecode::LtcSynth;

#[test]
fn decodes_live_ltc_with_absolute_anchor_and_drains_preroll_ring() {
    let tap = LiveDspTap::new(Some(0));
    tap.configure_stream(1, 48_000);
    let mut synth = LtcSynth::new(48_000, FrameRate::Fps23_976).expect("synth");
    let mut samples = Vec::new();
    for f in 0..8 {
        let tc = Timecode::new(1, 2, 3, f);
        samples.extend(synth.render_frame(tc, 0.8).expect("render"));
    }
    for chunk in samples.chunks(512) {
        tap.push_block(chunk);
    }
    let snap = tap.ltc_snapshot();
    assert!(snap.locked, "expected live LTC lock");
    let anchor = snap.anchor.expect("anchor");
    assert_eq!(
        (anchor.tc.hours, anchor.tc.minutes, anchor.tc.seconds),
        (1, 2, 3)
    );
    // 48 kHz @ 23.976 = 2002 samples per frame; anchor sits on that frame's start.
    let expected = u64::from(anchor.tc.frames) * 2002;
    assert!(
        anchor.abs_frame.abs_diff(expected) <= 64,
        "anchor {} vs expected {expected}",
        anchor.abs_frame
    );
    let (buf, ch, sr) = tap.snapshot_last_secs(2);
    assert_eq!(ch, 1);
    assert_eq!(sr, 48_000);
    assert_eq!(buf.len(), samples.len());
}

#[test]
fn ltc_at_another_rate_than_the_project_is_named() {
    use FrameRate::*;
    for (project, ltc) in [
        (Fps23_976, Fps24),
        (Fps24, Fps23_976),
        (Fps23_976, Fps25),
        (Fps25, Fps24),
        (Fps24, Fps30),
        (Fps30, Fps29_97Ndf),
        (Fps29_97Ndf, Fps29_97Df),
        (Fps25, Fps25),
        (Fps29_97Df, Fps29_97Df),
    ] {
        let tap = LiveDspTap::new(Some(0));
        tap.configure_stream(1, 48_000);
        tap.set_frame_rate(project);
        let mut synth = LtcSynth::new(48_000, ltc).expect("synth");
        let mut tc = Timecode::new(1, 0, 0, 0);
        for _ in 0..120 {
            tap.push_block(&synth.render_frame(tc, 0.8).expect("render"));
            tc = tc.next_frame(ltc).expect("next");
        }
        let seen = tap.ltc_snapshot().rate.expect("measured");
        let named = seen.other_than(project);
        assert_eq!(named, (ltc != project).then_some(ltc), "{seen:?}");
    }
}

#[test]
fn ring_is_capped_and_snapshot_is_frame_aligned() {
    let tap = LiveDspTap::new(None);
    tap.configure_stream(3, 8_000);
    let block = vec![0.25_f32; 3 * 8_000];
    for _ in 0..70 {
        tap.push_block(&block);
    }
    let (buf, ch, _) = tap.snapshot_last_secs(120);
    assert_eq!(ch, 3);
    assert_eq!(buf.len(), 3 * 8_000 * MAX_RING_SECS);
    assert_eq!(buf.len() % 3, 0);
    assert_eq!(tap.abs_frames(), 70 * 8_000);
}

/// The decoder has faults for a while, and the lock is poisoned: the count and the pre-roll
/// miss nothing, and the LTC after it is placed exactly where it lies.
#[test]
fn a_fault_in_the_ltc_moves_neither_the_count_nor_the_timecode() {
    let tap = LiveDspTap::new(Some(0));
    tap.configure_stream(1, 48_000);
    tap.set_frame_rate(FrameRate::Fps25);
    let mut synth = LtcSynth::new(48_000, FrameRate::Fps25).expect("synth");
    let mut tc = Timecode::new(1, 0, 0, 0);
    let mut works = Vec::new();
    let mut last = Vec::new();
    for n in 0..500u64 {
        if n == 75 {
            tap.poison();
        }
        tap.break_ltc((75..125).contains(&n)); // two seconds
        last = synth.render_frame(tc, 0.8).expect("render");
        for part in last.chunks(441) {
            works.push(tap.push_block(part).1);
        }
        tc = tc.next_frame(FrameRate::Fps25).expect("next");
        assert_eq!(tap.abs_frames(), (n + 1) * 1920);
    }
    assert!(works.contains(&false) && works.ends_with(&[true]));
    let snap = tap.ltc_snapshot();
    let a = snap.anchor.expect("it reads again");
    let number = u64::from(a.tc.seconds) * 25 + u64::from(a.tc.frames);
    assert!(snap.locked && number >= 498, "{a:?}");
    assert!(a.abs_frame.abs_diff(number * 1920) <= 64, "{a:?}");
    assert_eq!(tap.snapshot_last(1920), (last, 500 * 1920));
}

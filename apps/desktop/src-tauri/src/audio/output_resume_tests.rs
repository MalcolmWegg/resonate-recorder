use super::*;
use crate::timecode::tc_settings::{SavedTc, TcMode, TcSettings};

const LATER: Duration = Duration::from_secs(60);

fn waiting() -> DesktopEngine {
    let mut e = DesktopEngine::new();
    e.audio_out.ltc_waiting = true;
    e
}

#[test]
fn timecode_waits_for_the_input_but_not_for_ever() {
    let mut e = waiting();
    assert!(matches!(e.next_for_ltc(true, Duration::ZERO), Next::Wait));
    assert!(matches!(e.next_for_ltc(true, LATER), Next::Open(None)));
    assert!(matches!(
        e.next_for_ltc(false, Duration::ZERO),
        Next::Open(None)
    ));
    e.audio.opening = true;
    assert!(matches!(e.next_for_ltc(false, LATER), Next::Wait));
}

#[test]
fn a_rolling_take_is_never_disturbed() {
    let mut e = waiting();
    e.state.transport = crate::cart::types::UiTransportState::Recording;
    assert!(matches!(e.next_for_ltc(false, LATER), Next::Wait));
}

#[test]
fn time_of_day_never_goes_out_in_place_of_lost_ltc() {
    let mut e = waiting();
    let old = |from_ltc| TcSettings {
        mode: TcMode::JamOnce,
        saved: Some(SavedTc {
            tc_us: 5,
            unix_us: 0, // 1970: far too long ago
            fps: "25".into(),
            from_ltc,
        }),
        ..TcSettings::default()
    };
    e.tc.restore(old(true), rr_timecode::FrameRate::Fps25, u64::MAX / 2);
    assert!(matches!(e.next_for_ltc(false, LATER), Next::Wait));
    assert!(e.state.banners.iter().any(|b| b.code == BANNER_LTC_OUT));
    let kept = e.tc.saved("25", u64::MAX / 2).is_some_and(|s| s.from_ltc);
    assert!(kept, "a second restart still knows");

    // It was time of day before the restart too: nothing is missing.
    e.tc.restore(old(false), rr_timecode::FrameRate::Fps25, u64::MAX / 2);
    assert!(matches!(e.next_for_ltc(false, LATER), Next::Open(None)));
}

#[test]
fn switching_ltc_out_or_hw_out_off_ends_the_wait() {
    let mut e = waiting();
    e.push_banner("WARNING", BANNER_LTC_OUT, "waiting");
    e.stop_resumed_ltc();
    assert!(matches!(e.next_for_ltc(false, LATER), Next::Done));
    assert!(e.state.banners.iter().all(|b| b.code != BANNER_LTC_OUT));
    let mut e = waiting();
    e.audio_out.turn_off();
    assert!(matches!(e.next_for_ltc(false, LATER), Next::Done));
}

#[test]
fn only_timecode_sounds_until_the_operator_turns_the_outputs_on() {
    let e = DesktopEngine::new();
    let mut m = e.audio_out.mixer.lock().expect("mixer");
    m.state.ltc_only = true;
    m.state.ltc_out_enabled = true;
    m.state.thumper_out_enabled = true;
    m.state.slate_active = true;
    let mut out = vec![0.0_f32; 4_800 * 8];
    let mut levels = |m: &mut crate::audio::bus_matrix::OutputBusMixer| {
        for _ in 0..8 {
            m.push_live_input(&[0.5; 1_200], 2);
        }
        m.render_live_block(&mut out, 8, 48_000);
        let mut l = [0.0_f32; 8];
        for f in out.as_chunks::<8>().0 {
            for (l, s) in l.iter_mut().zip(f) {
                *l = l.max(s.abs());
            }
        }
        l
    };
    let l = levels(&mut m);
    assert!(l[..7].iter().all(|v| *v == 0.0) && l[7] > 0.3, "{l:?}");
    m.state.enabled = true;
    m.state.ltc_only = false;
    let l = levels(&mut m);
    assert!(l.iter().all(|v| *v > 0.05), "{l:?}");
}

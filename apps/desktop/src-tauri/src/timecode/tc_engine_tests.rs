use super::*;
use crate::timecode::tc_settings::{TcMode, TcSettings};

const SR: u32 = 48_000;
const R: FrameRate = FrameRate::Fps23_976;
/// Samples per frame at 23.976 / 48 kHz.
const SPF: u64 = 2002;

struct Rig {
    e: TcEngine,
    t0: Instant,
    ms: u64,
    abs: u64,
    generation: u32,
    live: bool,
    rate: FrameRate,
    /// How far the computer clock has been moved since the start.
    tod_ahead_ms: f64,
}

impl Rig {
    fn new(mode: TcMode) -> Self {
        let s = TcSettings {
            mode,
            ..TcSettings::default()
        };
        Self {
            e: TcEngine::new(s, R),
            t0: Instant::now(),
            ms: 0,
            abs: 0,
            generation: 1,
            live: true,
            rate: R,
            tod_ahead_ms: 0.0,
        }
    }

    /// 10:00:00 local time of day at the start of the test.
    fn tod(&self) -> f64 {
        (36_000.0 + (self.ms as f64 + self.tod_ahead_ms) / 1000.0) * f64::from(SR)
    }

    fn tick(&mut self, ltc: Option<LtcAnchor>) -> TcReading {
        let at = self.t0 + Duration::from_millis(self.ms);
        self.e.tick(&TcInput {
            pos: TapPos {
                live: self.live,
                generation: self.generation,
                abs: self.abs,
                at,
                sample_rate: SR,
            },
            ltc: ltc.as_ref(),
            ltc_channel: Some(15),
            rate: self.rate,
            tod: self.tod(),
            now: at,
        })
    }

    fn run(&mut self, ms: u64, ltc: Option<LtcAnchor>) -> TcReading {
        for _ in 0..ms / 10 {
            self.ms += 10;
            if self.live {
                self.abs += 480;
            }
            self.tick(ltc);
        }
        self.tick(ltc)
    }
}

fn anchor(tc: Timecode, abs_frame: u64) -> LtcAnchor {
    LtcAnchor {
        tc,
        rate: R,
        abs_frame,
        user_bits: UserBits([0xAB, 0xCD, 0, 1]),
    }
}

fn frames(tc: &str, rate: FrameRate) -> i64 {
    let tc = Timecode::parse(tc, rate).expect("tc");
    tc.to_frame_count(rate).expect("frames") as i64
}

#[test]
fn ltc_loss_keeps_counting_from_the_last_good_frame() {
    let mut r = Rig::new(TcMode::FollowLtc);
    assert_eq!(r.tick(None).status, "NO LTC");
    let a = anchor(Timecode::new(1, 0, 0, 0), 0);
    let on = r.run(1000, Some(a));
    assert_eq!((on.status, on.locked), ("TC LOCKED", true));
    assert_eq!(on.source, "LTC IN 16");
    assert_eq!(on.timecode, "01:00:00:23");
    let off = r.run(10_010, None);
    assert_eq!((off.status, off.locked), ("LTC LOST", false));
    // 11.01 s after 01:00:00:00, not the 10:00 time of day.
    assert_eq!(off.timecode, "01:00:10:23");
    assert_eq!(r.e.ltc_user_bits(), Some(a.user_bits));
    // A take started now is stamped from the same clock.
    let hour = 86_400 * SPF;
    assert_eq!(r.e.take_started(r.abs), hour + r.abs);
}

#[test]
fn loss_is_noted_only_if_it_happens_while_rolling() {
    let mut r = Rig::new(TcMode::FollowLtc);
    let a = anchor(Timecode::new(1, 0, 0, 0), 0);
    r.run(100, Some(a));
    r.e.take_started(r.abs);
    r.run(100, Some(a));
    assert!(!r.e.lost_in_take);
    r.run(100, None);
    assert!(r.e.lost_in_take && !r.e.back_in_take);
    // It comes back: a hole in the take, not its end.
    let b = anchor(Timecode::new(1, 0, 0, 0), 0);
    r.run(100, Some(b));
    assert!(r.e.lost_in_take && r.e.back_in_take);
    r.e.take_ended(0);
    r.e.take_started(r.abs);
    assert!(!r.e.lost_in_take && !r.e.back_in_take);
}

#[test]
fn jam_once_ignores_later_ltc_and_waits_for_the_cut() {
    let mut r = Rig::new(TcMode::JamOnce);
    assert_eq!(r.tick(None).status, "WAITING LTC");
    r.run(100, Some(anchor(Timecode::new(2, 0, 0, 0), 0)));
    let other = anchor(Timecode::new(5, 0, 0, 0), 0);
    let j = r.run(1000, Some(other));
    assert_eq!((j.status, j.locked), ("JAMMED", true));
    assert!(j.timecode.starts_with("02:00:01"), "{}", j.timecode);
    r.e.take_started(r.abs);
    r.e.jam();
    assert!(r.run(100, Some(other)).timecode.starts_with("02:"));
    r.e.take_ended(0);
    assert!(r.run(100, Some(other)).timecode.starts_with("05:"));
}

#[test]
fn custom_tc_survives_interface_changes_and_midnight() {
    let mut r = Rig::new(TcMode::TimeOfDay);
    r.tick(None);
    r.e.set_timecode(Timecode::new(23, 59, 50, 0)).expect("set");
    assert_eq!(r.e.settings.mode, TcMode::FreeRun);
    assert_eq!(r.tick(None).timecode, "23:59:50:00");
    r.run(5000, None);
    // Unplugged for 2 s, then a new stream whose sample counter starts from zero.
    r.live = false;
    r.run(2000, None);
    (r.live, r.generation, r.abs) = (true, 2, 0);
    let t = r.run(5010, None).timecode;
    let passed = (frames(&t, R) - frames("23:59:50:00", R)).rem_euclid(24 * 86_400);
    assert!(
        (287..=288).contains(&passed),
        "{t}: {passed} frames in 12.01 s"
    );
    assert!(t.starts_with("00:00:0"), "{t}");
}

#[test]
fn a_stalled_input_does_not_freeze_the_clock() {
    let mut r = Rig::new(TcMode::FreeRun);
    r.tick(None);
    r.e.set_timecode(Timecode::new(1, 0, 0, 0)).expect("set");
    r.run(1000, None);
    let at = r.t0 + Duration::from_millis(r.ms);
    let stalled = TapPos {
        live: true,
        generation: 1,
        abs: r.abs,
        at,
        sample_rate: SR,
    };
    let later = r.e.tick(&TcInput {
        pos: stalled,
        ltc: None,
        ltc_channel: None,
        rate: R,
        tod: 0.0,
        now: at + Duration::from_millis(3010),
    });
    assert_eq!(later.timecode, "01:00:04:00");
}

#[test]
fn record_run_only_counts_recorded_audio() {
    let mut r = Rig::new(TcMode::RecRun);
    r.tick(None);
    r.e.set_timecode(Timecode::new(3, 0, 0, 0)).expect("set");
    let idle = r.run(4000, None);
    assert_eq!(
        (idle.timecode.as_str(), idle.running),
        ("03:00:00:00", false)
    );
    // First sample in the file is one second of pre-roll ago and carries 03:00:00:00.
    let base = 3 * 86_400 * SPF;
    let start = r.abs - 48_000;
    assert_eq!(r.e.take_started(start), base);
    let rolling = r.run(1000, None);
    assert!(rolling.running);
    assert!(
        rolling.timecode.starts_with("03:00:01:2"),
        "{}",
        rolling.timecode
    );
    // Ends 10 samples into frame 48, so the next take starts on frame 49.
    r.e.take_ended(48 * SPF + 10);
    r.run(5000, None);
    assert_eq!(r.tick(None).timecode, "03:00:02:01");
    assert_eq!(r.e.take_started(r.abs), base + 49 * SPF);
    r.e.take_ended(24 * SPF);
    assert_eq!(r.tick(None).timecode, "03:00:03:01");
}

#[test]
fn set_to_wall_clock_nudge_and_bad_values() {
    let mut r = Rig::new(TcMode::TimeOfDay);
    r.run(500, None);
    r.e.set_to_wall_clock().expect("now");
    assert_eq!(r.tick(None).timecode, "10:00:00:12");
    r.e.nudge(-13).expect("nudge");
    assert_eq!(r.tick(None).timecode, "09:59:59:23");
    assert!(r.e.set_timecode(Timecode::new(1, 0, 0, 24)).is_err());
    r.e.set_mode(TcMode::TimeOfDay);
    assert!(r.e.nudge(1).is_err());
}

#[test]
fn changing_frame_rate_keeps_the_digits() {
    let mut r = Rig::new(TcMode::FreeRun);
    r.tick(None);
    r.e.set_timecode(Timecode::new(20, 1, 0, 0)).expect("set");
    for rate in [
        FrameRate::Fps25,
        FrameRate::Fps29_97Df,
        FrameRate::Fps30,
        FrameRate::Fps24,
    ] {
        r.rate = rate;
        let t = r.tick(None).timecode;
        assert!(t.starts_with("20:01:00"), "{rate:?}: {t}");
    }
}

#[test]
fn restart_brings_the_clock_back_running() {
    let mut r = Rig::new(TcMode::FreeRun);
    r.tick(None);
    r.e.set_timecode(Timecode::new(4, 0, 0, 0)).expect("set");
    r.tick(None);
    let mut s = r.e.settings.clone();
    s.saved = r.e.saved("23.976", 1_000_000);
    let restored = |s: &TcSettings, away_s: u64| {
        let mut n = Rig::new(TcMode::FollowLtc);
        n.e.restore(s.clone(), R, 1_000_000 + away_s * 1_000_000);
        n.live = false;
        n.t0 = Instant::now();
        n.tick(None)
    };
    let back = restored(&s, 1001);
    assert_eq!(back.source, "CUSTOM (after restart)");
    let gone = frames(&back.timecode, R) - frames("04:00:00:00", R);
    assert!((24_000..=24_001).contains(&gone), "{gone}");

    // A held LTC clock comes back flagged for a re-jam, and never from another day.
    s.mode = TcMode::FollowLtc;
    if let Some(v) = s.saved.as_mut() {
        v.from_ltc = true;
    }
    let ltc = restored(&s, 60);
    assert_eq!((ltc.status, ltc.locked), ("RE-JAM", false));
    assert_eq!(restored(&s, 13 * 3600).status, "NO LTC");
}

#[test]
fn moved_flag_fires_on_jumps_and_waits_for_the_cut() {
    let mut r = Rig::new(TcMode::FollowLtc);
    r.run(100, None);
    assert!(!r.e.take_moved());
    let a = anchor(Timecode::new(1, 0, 0, 0), 0);
    r.run(1000, Some(a));
    assert!(r.e.take_moved());
    r.run(1000, Some(a));
    assert!(!r.e.take_moved(), "steady LTC is not a jump");
    r.e.take_started(r.abs);
    r.run(100, Some(anchor(Timecode::new(2, 0, 0, 0), 0)));
    assert!(!r.e.take_moved());
    r.e.take_ended(0);
    assert!(r.e.take_moved());
}

#[test]
fn time_of_day_counts_the_same_samples_as_the_file() {
    let mut r = Rig::new(TcMode::TimeOfDay);
    let start = r.tick(None);
    let file = r.e.take_started(r.abs);
    assert!((start.tr - file as f64).abs() < 1.0);
    // The computer clock is set 2 s forward while the take rolls.
    r.tod_ahead_ms = 2_000.0;
    let later = r.run(20_000, None);
    assert_eq!(
        later.tr - start.tr,
        960_000.0,
        "display and LTC OUT leave the file"
    );
    assert_eq!(r.e.position_at(r.abs) - file, 960_000);
    r.e.take_ended(960_000);
    r.e.take_moved();
    // Between takes it goes over to the corrected clock by itself.
    assert_eq!(r.run(5_000, None).tr - start.tr, 25.0 * 48_000.0);
    assert_eq!((r.run(6_000, None).tr - start.tr).round(), 33.0 * 48_000.0);
    assert!(r.e.take_moved(), "Always-Record has to be stamped again");
}

#[test]
fn time_of_day_can_be_set_again_at_once() {
    let mut r = Rig::new(TcMode::TimeOfDay);
    let before = r.run(1_000, None).tr;
    r.tod_ahead_ms = -30_000.0;
    assert_eq!(r.tick(None).tr, before, "not by itself");
    r.e.rejam_tod();
    assert!(r.tick(None).timecode.starts_with("09:59:31"));
    assert!(r.e.take_moved());
}

#[test]
fn a_sound_card_that_drifts_does_not_pull_time_of_day_away() {
    // 100 ppm between the two clocks: 2.9 s in a shooting day of 8 hours.
    let mut r = Rig::new(TcMode::TimeOfDay);
    r.tick(None);
    // The digits were those of the wall clock at the start; from there on real time counts.
    let start = r.tod() - r.e.position_at(r.abs) as f64;
    let mut most = 0.0_f64;
    let mut moves = 0;
    for _ in 0..8 * 360 {
        r.tod_ahead_ms += 1.0;
        r.ms += 9_800;
        r.abs += 9_800 * 48;
        r.run(200, None);
        let off = r.tod() - r.e.position_at(r.abs) as f64 - start;
        most = most.max(off.abs());
        moves += u32::from(r.e.take_moved());
    }
    assert!(
        most < 2.0 * SPF as f64,
        "{most} samples from the computer clock"
    );
    assert!((60..80).contains(&moves), "a frame at a time: {moves}");
    // A clock that is only late now and then does not move it.
    r.run(20_000, None);
    let _ = r.e.take_moved();
    for n in 0..200 {
        r.tod_ahead_ms += if n % 2 == 0 { 90.0 } else { -90.0 };
        r.run(100, None);
    }
    assert!(!r.e.take_moved());
}

#[test]
fn a_new_frame_rate_stamps_always_record_again() {
    let mut r = Rig::new(TcMode::FreeRun);
    r.tick(None);
    r.e.set_timecode(Timecode::new(10, 0, 0, 0)).expect("set");
    r.tick(None);
    assert!(r.e.take_moved());
    let before = r.e.position_at(r.abs);
    assert_eq!(r.rate, FrameRate::Fps23_976);
    r.rate = FrameRate::Fps24;
    assert_eq!(r.tick(None).timecode, "10:00:00:00");
    // The same digits lie 36 s earlier in samples since midnight.
    assert_eq!(r.e.position_at(r.abs).abs_diff(before), 36 * 48_000);
    assert!(r.e.take_moved(), "Always-Record would keep the old stamp");
}

#[test]
fn ltc_that_moves_the_clock_during_a_take_is_noted() {
    // Rolling on time of day when the sync box is plugged in.
    let mut r = Rig::new(TcMode::FollowLtc);
    r.run(100, None);
    let file = r.e.take_started(r.abs);
    let from = r.abs;
    let a = anchor(Timecode::new(1, 0, 0, 0), r.abs);
    assert!(r.run(1000, Some(a)).timecode.starts_with("01:00:00"));
    r.run(3000, Some(a));
    assert!(r.e.jumped_in_take(3), "the file still counts from 10:00");
    assert_ne!(r.e.position_at(from), file);
    r.e.take_ended(0);
    r.e.take_started(r.abs);
    r.run(1000, Some(a));
    assert!(!r.e.jumped_in_take(0), "steady LTC is fine");
}

/// The input stops for `gap_ms` (unplugged, or the computer slept) and comes back. The missing
/// sound is known 200 ms later; then silence takes its place, or never (`filled`).
fn after_a_gap(gap_ms: u64, filled: bool) -> f64 {
    let mut r = Rig::new(TcMode::FreeRun);
    r.tick(None);
    r.e.set_timecode(Timecode::new(1, 0, 0, 0)).expect("set");
    r.run(1000, None);
    let begin = (r.tick(None).tr, r.ms);
    r.ms += gap_ms;
    r.run(200, None);
    if filled {
        // It is written in pieces, with ticks in between.
        for _ in 0..4 {
            r.abs += gap_ms * 48 / 4;
            r.run(10, None);
        }
    }
    let end = r.run(8000, None);
    let real = (r.ms - begin.1) as f64 / 1000.0;
    (end.tr - begin.0) / f64::from(SR) - real
}

/// The sound after a gap comes in a burst, so for a moment the clock of the input is ahead of
/// the time and then set back. The digits must end up where the samples of the file are.
#[test]
fn a_burst_after_a_gap_leaves_the_clock_on_the_samples_of_the_file() {
    let mut r = Rig::new(TcMode::FreeRun);
    r.tick(None);
    r.e.set_timecode(Timecode::new(1, 0, 0, 0)).expect("set");
    r.run(1000, None);
    let begin = (r.tick(None).tr, r.abs);
    for _ in 0..3 {
        r.ms += 5_000;
        r.run(50, None);
        r.ms += 180;
        r.run(10, None);
        r.ms -= 180;
        r.run(100, None);
        r.abs += 5_000 * 48;
        r.run(8_000, None);
    }
    let end = r.tick(None).tr;
    let off = (end - begin.0) - (r.abs - begin.1) as f64;
    assert!(off.abs() < 1.0, "{} s off", off / f64::from(SR));
}

#[test]
fn a_gap_in_the_input_is_counted_once() {
    for gap in [300, 1_000, 11_000, 76_000] {
        let off = after_a_gap(gap, true);
        assert!(
            off.abs() < 0.001,
            "{gap} ms, silence filled in: {off} s off"
        );
        let off = after_a_gap(gap, false);
        assert!(off.abs() < 0.001, "{gap} ms, never filled: {off} s off");
    }
}

#[test]
fn lost_sound_that_was_replaced_is_not_called_a_jump_of_the_ltc() {
    let mut r = Rig::new(TcMode::FollowLtc);
    let a = anchor(Timecode::new(1, 0, 0, 0), 0);
    r.run(500, Some(a));
    r.e.take_started(r.abs);
    r.run(500, Some(a));
    // A third of a second of sound is missing: the LTC runs ahead of the samples ...
    let gap = anchor(Timecode::new(1, 0, 0, 8), 0);
    r.run(1000, Some(gap));
    assert!(!r.e.jumped_in_take(3), "too early to tell");
    assert!(r.e.jumped_in_take(0), "a STOP now would still say so");
    // ... until silence has filled the gap.
    r.run(5000, Some(a));
    assert!(!r.e.jumped_in_take(0), "file and LTC agree again");
}

#[test]
fn ltc_over_midnight_is_not_a_jump() {
    let mut r = Rig::new(TcMode::FollowLtc);
    let a = anchor(Timecode::new(23, 59, 59, 0), 0);
    r.run(500, Some(a));
    assert!(r.e.take_moved());
    assert!(r.run(1000, Some(a)).timecode.starts_with("00:00:00"));
    assert!(!r.e.take_moved(), "restarts Always-Record");
}

/// The computer slept for longer than is ever filled with silence. Always-Record counts in
/// samples from the time it was armed, so it has to be stamped again, in every mode.
#[test]
fn a_gap_that_stays_open_moves_the_time_of_always_record() {
    for mode in [TcMode::TimeOfDay, TcMode::FreeRun, TcMode::FollowLtc] {
        for (gap_ms, filled) in [(1_800_000, false), (76_000, true)] {
            let mut r = Rig::new(mode);
            r.tick(None);
            let from = Timecode::new(1, 0, 0, 0);
            if mode == TcMode::FreeRun {
                r.e.set_timecode(from).expect("set");
            }
            let ltc = |at: u64| (mode == TcMode::FollowLtc).then(|| anchor(from, at));
            r.run(1000, ltc(0));
            r.e.take_moved();
            r.ms += gap_ms;
            r.run(200, None);
            if filled {
                r.abs += gap_ms * 48;
            }
            r.run(8000, None);
            assert_eq!(r.e.take_moved(), !filled, "{mode:?} {gap_ms} ms");
            r.run(8000, None);
            assert!(!r.e.take_moved(), "{mode:?}: once is enough");
        }
    }
}

/// Two hours against LTC whose clock is `ppm` faster than the sound card.
fn drifting(ppm: f64, secs: u64) -> TcEngine {
    let mut r = Rig::new(TcMode::FollowLtc);
    let start = Timecode::new(23, 30, 0, 0);
    r.run(500, Some(anchor(start, 0)));
    r.e.take_started(r.abs);
    let from = start.to_frame_count(R).expect("frames");
    for _ in 0..secs * 2 {
        r.ms += 500;
        r.abs += 24_000;
        // The last frame that has begun, and where in the sound.
        let speed = 1.0 + ppm * 1e-6;
        let frames = (r.abs as f64 * speed / SPF as f64).floor();
        let tc = Timecode::from_frame_count(from + frames as u64, R);
        r.tick(Some(anchor(
            tc,
            (frames * SPF as f64 / speed).round() as u64,
        )));
    }
    r.e
}

#[test]
fn ltc_that_slowly_runs_away_is_told_with_how_far() {
    assert_eq!(drifting(0.0, 7_200).drift_in_take(), None);
    // A good sync box: 2 ppm are a third of a frame in two hours.
    assert_eq!(drifting(2.0, 3_600).drift_in_take(), None);
    let e = drifting(20.0, 7_200);
    let d = e.drift_in_take().expect("drift");
    assert!((d.frames - 3.45).abs() < 0.02, "{d:?}");
    assert!((d.ppm - 20.0).abs() < 0.1, "{d:?}");
    assert_eq!(d.in_words(), "3 frames ahead");
    assert!(
        !e.jumped_in_take(0) && !e.lost_in_take,
        "one thing, told once"
    );
    let d = drifting(-20.0, 1_200).drift_in_take().expect("drift");
    assert_eq!(d.in_words(), "½ frame behind");
}

#[test]
fn a_new_take_begins_without_the_drift_of_the_last_one() {
    let mut e = drifting(20.0, 7_200);
    e.take_ended(0);
    assert!(e.drift_in_take().is_some(), "for the note");
    e.take_started(0);
    assert_eq!(e.drift_in_take(), None);
}

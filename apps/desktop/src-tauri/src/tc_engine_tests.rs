use super::*;
use crate::tc_settings::{TcMode, TcSettings};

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
        }
    }

    /// 10:00:00 local time of day at the start of the test.
    fn tod(&self) -> f64 {
        (36_000.0 + self.ms as f64 / 1000.0) * f64::from(SR)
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
    assert!(r.e.lost_in_take);
    r.e.take_ended(0);
    r.e.take_started(r.abs);
    assert!(!r.e.lost_in_take);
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

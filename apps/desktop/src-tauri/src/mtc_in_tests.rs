use super::*;
use rr_timecode::mtc::quarter_frames;

const R: FrameRate = FrameRate::Fps25;
const SR: u32 = 48_000;

/// Sends timecode from `from` on, each message late by up to 4 ms.
struct Desk {
    m: MtcIn,
    t0: Instant,
    seed: u32,
}

impl Desk {
    fn new() -> Self {
        let mut m = MtcIn::default();
        m.switch(true);
        m.as_ltc(R, None);
        // The timecode has to be fresh by the real clock.
        let t0 = m.zero;
        Self { m, t0, seed: 7 }
    }

    fn late(&mut self) -> f64 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        f64::from(self.seed >> 16 & 0xFFF) / 4096.0 * 0.004
    }

    /// `sets` of eight, the first one `at` seconds after the start. Returns when the next is due.
    fn send(&mut self, tc: &str, at: f64, sets: u64) -> f64 {
        let from = Timecode::parse(tc, R)
            .and_then(|t| t.to_frame_count(R))
            .expect("tc");
        for set in 0..sets {
            let tc = Timecode::from_frame_count(from + 2 * set, R);
            for (i, message) in (0u32..).zip(quarter_frames(tc, R)) {
                let due = at + set as f64 * 0.08 + f64::from(i) * 0.01 + self.late();
                self.m
                    .message(&message, self.t0 + Duration::from_secs_f64(due));
            }
        }
        at + sets as f64 * 0.08
    }

    /// Seconds after the start at which the timecode was 00:00:00:00, seen at `now`.
    fn zero_at(&mut self, now: f64) -> Option<f64> {
        let pos = TapPos {
            live: true,
            generation: 1,
            abs: 1_000_000 + (now * f64::from(SR)) as u64,
            at: self.t0 + Duration::from_secs_f64(now),
            sample_rate: SR,
        };
        let a = self.m.as_ltc(R, Some(pos)).anchor?;
        let tc = a.tc.to_time_reference(R, SR).expect("position") as f64;
        Some((a.abs_frame as f64 - 1_000_000.0 - tc) / f64::from(SR))
    }
}

#[test]
fn late_messages_do_not_move_the_timecode() {
    let mut d = Desk::new();
    let mut at = d.send("10:00:00:00", 0.5, 25);
    for block in 1..20u64 {
        let tc = Timecode::from_frame_count(36_000 * 25 + block * 50, R).format(R);
        at = d.send(&tc, at, 25);
        let zero = d.zero_at(at).expect("timecode") + 36_000.0;
        assert!((0.4999..0.5005).contains(&zero), "{zero}");
    }
}

#[test]
fn a_new_place_is_taken_at_once_and_a_pause_too() {
    let mut d = Desk::new();
    let at = d.send("10:00:00:00", 0.0, 30);
    let end = d.send("02:00:00:00", at, 1);
    let zero = d.zero_at(end).expect("timecode") + 7_200.0;
    assert!((zero - at).abs() < 0.005, "{zero} {at}");
    // Stopped for a second, then on from the next frame.
    let end = d.send("02:00:00:02", end + 1.0, 1);
    let zero = d.zero_at(end).expect("timecode") + 7_200.08;
    assert!((zero - (end - 0.08)).abs() < 0.005, "{zero}");
}

#[test]
fn over_midnight_it_is_the_same_run() {
    let mut d = Desk::new();
    let end = d.send("23:59:59:01", 0.0, 24);
    assert_eq!(d.m.count, 46);
    assert!(d.m.anchor.is_none());
    assert!(d.zero_at(end).is_some());
    assert_eq!(
        d.m.last.map(|(t, _)| t.tc),
        Some(Timecode::new(0, 0, 0, 22))
    );
}

#[test]
fn another_rate_is_told_and_silence_is_no_timecode() {
    let mut d = Desk::new();
    assert!(d.zero_at(0.1).is_none());
    assert!(d.m.heard(d.t0).is_none());
    let end = d.send("10:00:00:00", 0.0, 3);
    let seen = d.m.as_ltc(R, None);
    assert!(seen.anchor.is_none(), "no interface, no place in the sound");
    assert_eq!(seen.rate.and_then(|r| r.other_than(R)), None);
    assert!(d.zero_at(end).is_some());
    let heard = d.m.heard(d.t0 + Duration::from_secs_f64(end));
    assert_eq!(heard.as_deref(), Some("10:00:00:04 at 25"));
    assert!(d.m.heard(d.t0 + Duration::from_secs(9)).is_none());
    // The project changes: it has to come again, and is then not the project's rate.
    d.m.as_ltc(FrameRate::Fps23_976, None);
    d.send("10:00:00:06", end, 1);
    let rate = d.m.as_ltc(FrameRate::Fps23_976, None).rate;
    assert_eq!(
        rate.and_then(|r| r.other_than(FrameRate::Fps23_976)),
        Some(R)
    );
    d.m.switch(false);
    assert!(!d.m.is_on() && d.m.last.is_none());
}

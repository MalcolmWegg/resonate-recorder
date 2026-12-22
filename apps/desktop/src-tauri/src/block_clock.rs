//! When did capture sample N really happen? Blocks reach us late, and in bunches, whenever the
//! computer is busy, so their raw arrival time must never steer the timecode.

use std::time::{Duration, Instant};

/// A block this far off is a hiccup in delivery, not clock drift.
const HICCUP: f64 = 0.010;
/// A hiccup lasting this much audio is a real shift (samples were lost).
const HOLD_SECS: f64 = 0.5;
/// Further off than this the input really stopped: start over at once.
const RESTART: f64 = 0.25;

/// Smoothed arrival time of the newest capture sample.
#[derive(Debug, Default)]
pub struct BlockClock {
    at: Option<Instant>,
    off_secs: f64,
}

impl BlockClock {
    /// A block of `secs` of audio was delivered at `now`.
    pub fn push(&mut self, secs: f64, now: Instant) {
        let due = self.at.map(|t| t + Duration::from_secs_f64(secs));
        let Some(due) = due else {
            self.at = Some(now);
            return;
        };
        let err = if now >= due {
            (now - due).as_secs_f64()
        } else {
            -(due - now).as_secs_f64()
        };
        if err.abs() <= HICCUP {
            self.off_secs = 0.0;
            // Follows sound-card drift with a one second time constant.
            let by = err * secs.min(1.0);
            self.at = Some(if by >= 0.0 {
                due + Duration::from_secs_f64(by)
            } else {
                due - Duration::from_secs_f64(-by)
            });
            return;
        }
        self.off_secs += secs;
        if err.abs() >= RESTART || self.off_secs >= HOLD_SECS {
            self.off_secs = 0.0;
            self.at = Some(now);
        } else {
            self.at = Some(due);
        }
    }

    pub fn at(&self) -> Option<Instant> {
        self.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: f64 = 0.01;

    /// Feed blocks `from..to`; `late(i)` is the delivery delay. Returns the worst error (s).
    fn feed(
        c: &mut BlockClock,
        t0: Instant,
        from: u32,
        to: u32,
        ppm: f64,
        late: impl Fn(u32) -> f64,
    ) -> f64 {
        let mut worst = 0.0_f64;
        for i in from..to {
            let real = 1.0 + f64::from(i) * BLOCK * (1.0 + ppm * 1e-6);
            c.push(BLOCK, t0 + Duration::from_secs_f64(real + late(i)));
            let at = (c.at().expect("at") - t0).as_secs_f64();
            worst = worst.max((at - real).abs());
        }
        worst
    }

    #[test]
    fn follows_drift_and_ignores_late_bunched_blocks() {
        for ppm in [-200.0, 200.0] {
            let mut c = BlockClock::default();
            // Every 3 s the computer stops for 170 ms and then delivers the backlog at once.
            let late = |i: u32| match i % 300 {
                r @ 100..=116 => 0.17 - f64::from(r - 100) * BLOCK,
                r => f64::from(r % 3) * 0.0005,
            };
            let worst = feed(&mut c, Instant::now(), 0, 60_000, ppm, late);
            assert!(worst < 0.003, "{ppm} ppm: {worst}");
        }
    }

    #[test]
    fn lost_audio_is_followed_after_half_a_second_and_a_stopped_input_at_once() {
        let t0 = Instant::now();
        let mut c = BlockClock::default();
        feed(&mut c, t0, 0, 100, 0.0, |_| 0.0);
        let err = |c: &BlockClock, i: u32, shift: f64| {
            (c.at().expect("at") - t0).as_secs_f64() - 1.0 - f64::from(i) * BLOCK - shift
        };
        feed(&mut c, t0, 100, 140, 0.0, |_| 0.1);
        assert!(err(&c, 139, 0.0).abs() < 1e-3);
        feed(&mut c, t0, 140, 160, 0.0, |_| 0.1);
        assert!(err(&c, 159, 0.1).abs() < 1e-3);
        feed(&mut c, t0, 160, 161, 0.0, |_| 2.0);
        assert!(err(&c, 160, 2.0).abs() < 1e-3);
    }
}

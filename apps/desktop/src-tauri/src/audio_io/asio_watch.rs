//! When a driver's process has to go, and how soon the next one may come.

use std::time::{Duration, Instant};

/// How long one look for a new block takes at most.
pub const LOOK: Duration = Duration::from_millis(50);
/// A driver that delivers nothing for this long hangs.
const HANGS: Duration = Duration::from_millis(600);

/// Notices that no blocks come any more. It counts looks, not time: a computer that stood still
/// is not a driver that hangs.
pub struct Quiet {
    looks: u32,
    limit: u32,
    started: bool,
}

impl Quiet {
    pub fn new(block: Duration) -> Self {
        let longest = HANGS.max(block * 4);
        Self {
            looks: 0,
            limit: (longest.as_secs_f64() / LOOK.as_secs_f64()).ceil() as u32,
            started: false,
        }
    }

    /// After every look: did blocks come? True when the driver hangs. One that has never
    /// delivered anything is only waiting for its interface.
    pub fn hangs(&mut self, came: bool) -> bool {
        self.started |= came;
        self.looks = if came { 0 } else { self.looks + 1 };
        self.started && self.looks >= self.limit
    }
}

/// A process that lived this long was not brought down by its start.
const LIVED: Duration = Duration::from_secs(5);
/// Before the first, second, ... start in a row after a crash.
const WAITS: [u64; 4] = [0, 1, 2, 5];

/// Holds back a driver that crashes again and again.
#[derive(Default)]
pub struct Restarts {
    in_a_row: usize,
    not_before: Option<Instant>,
}

impl Restarts {
    /// The process ended by itself at `now`, after it had run for `lived`.
    pub fn died(&mut self, lived: Duration, now: Instant) {
        if lived >= LIVED {
            self.in_a_row = 0;
        }
        let wait = WAITS[self.in_a_row.min(WAITS.len() - 1)];
        self.in_a_row += 1;
        self.not_before = Some(now + Duration::from_secs(wait));
    }

    /// How much longer to wait before the next start.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let left = self.not_before?.saturating_duration_since(now);
        (!left.is_zero()).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_driver_is_ended_and_a_slow_or_unstarted_one_is_not() {
        let mut q = Quiet::new(Duration::from_millis(10));
        assert!((0..1_000).all(|_| !q.hangs(false)), "not started yet");
        assert!((0..1_000).all(|i| !q.hangs(i % 11 == 0)), "slow");
        assert!(!q.hangs(true));
        assert_eq!((0..100).position(|_| q.hangs(false)), Some(11), "0.6 s");
        // A block of 0.68 s: 32768 samples at 48 kHz.
        let mut q = Quiet::new(Duration::from_secs_f64(32_768.0 / 48_000.0));
        assert!(!q.hangs(true));
        assert_eq!((0..100).position(|_| q.hangs(false)), Some(54), "2.7 s");
    }

    #[test]
    fn one_crash_costs_no_wait_and_many_in_a_row_do() {
        let (mut r, t0) = (Restarts::default(), Instant::now());
        assert_eq!(r.wait(t0), None);
        let short = Duration::from_secs(1);
        let waits: Vec<u64> = (0..6)
            .map(|_| {
                r.died(short, t0);
                r.wait(t0).map_or(0, |w| w.as_secs())
            })
            .collect();
        assert_eq!(waits, [0, 1, 2, 5, 5, 5]);
        assert_eq!(r.wait(t0 + Duration::from_secs(5)), None);
        r.died(Duration::from_secs(60), t0);
        assert_eq!(r.wait(t0), None, "it had been fine for a minute");
    }
}

//! Notices an interface that runs at another rate than its driver says. Windows or another program
//! can change the rate behind the driver's back: the sound becomes too low or too high, has holes
//! or sounds like a robot, until the driver is started again.

const WINDOW_NS: u64 = 500_000_000;
const WINDOW_BLOCKS: u32 = 32;
/// This far off is another rate. The closest two, 44.1 and 48 kHz, are 8 % apart.
const OFF: f64 = 0.03;
/// Another rate is always off by the same. Blocks that got lost are not.
const ALIKE: f64 = 0.01;
/// Windows in a row until it is certain.
const SURE: u32 = 4;
const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    Right,
    /// It ran at the right rate until now: a new start may help.
    Changed,
    /// It has never run at the right one, but at about this.
    Wrong(u32),
}

pub struct PaceWatch {
    block_ns: f64,
    rate: f64,
    from: Option<u64>,
    blocks: u32,
    last: f64,
    alike: u32,
    was_right: bool,
    now: Pace,
}

impl PaceWatch {
    pub fn new(block: u32, rate: u32) -> Self {
        let rate = f64::from(rate.max(1));
        Self {
            block_ns: f64::from(block) * 1e9 / rate,
            rate,
            from: None,
            blocks: 0,
            last: 0.0,
            alike: 0,
            was_right: false,
            now: Pace::Right,
        }
    }

    /// A block came at `time` (nanoseconds), after `skipped` that are known to be lost.
    pub fn block(&mut self, time: u64, skipped: u32) -> Pace {
        let Some(from) = self.from else {
            self.from = Some(time);
            return self.now;
        };
        self.blocks += 1 + skipped;
        let took = time.saturating_sub(from);
        if took < WINDOW_NS || self.blocks < WINDOW_BLOCKS {
            return self.now;
        }
        let pace = f64::from(self.blocks) * self.block_ns / took as f64;
        (self.from, self.blocks) = (Some(time), 0);
        let same = (pace - self.last).abs() < ALIKE;
        self.last = pace;
        if (pace - 1.0).abs() < OFF {
            // One good window may be the moment in which the rate changes.
            self.was_right |= same;
            (self.alike, self.now) = (0, Pace::Right);
            return self.now;
        }
        self.alike = if same { self.alike + 1 } else { 1 };
        if self.alike >= SURE {
            self.now = if self.was_right {
                Pace::Changed
            } else {
                Pace::Wrong(near(self.rate * pace))
            };
        }
        self.now
    }
}

/// The usual rate that is meant.
fn near(rate: f64) -> u32 {
    let close = |r: &u32| (rate / f64::from(*r) - 1.0).abs() < OFF;
    let usual = RATES.into_iter().find(close);
    usual.unwrap_or((rate / 100.0).round() as u32 * 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 20 s: what is first said other than `Right`, and when in seconds. `at(b)`: the time of a
    /// block in blocks, and how many were lost before it.
    fn watch(block: u32, at: impl Fn(u32) -> (f64, u32)) -> Option<(Pace, u64)> {
        let mut w = PaceWatch::new(block, 48_000);
        let len = f64::from(block) / 48_000.0;
        (0..(20.0 / len) as u32).find_map(|b| {
            let (t, lost) = at(b);
            let time = (t * len * 1e9) as u64;
            let p = w.block(time, lost);
            (p != Pace::Right).then_some((p, time / 1_000_000_000))
        })
    }

    #[test]
    fn another_rate_is_noticed() {
        for block in [64, 480, 2_048] {
            for (rate, slow) in [(44_100, 48.0 / 44.1), (96_000, 0.5), (88_200, 48.0 / 88.2)] {
                let whole = watch(block, |b| (f64::from(b) * slow, 0));
                assert!(
                    matches!(whole, Some((Pace::Wrong(r), _)) if r == rate),
                    "{whole:?}"
                );
                // After 5 s of the right one.
                let five = 5 * 48_000 / block;
                let since = |b: u32| f64::from(b.saturating_sub(five)) * slow;
                let late = watch(block, |b| (f64::from(b.min(five)) + since(b), 0));
                assert!(matches!(late, Some((Pace::Changed, 6..=13))), "{late:?}");
            }
        }
    }

    #[test]
    fn a_driver_under_load_keeps_its_rate() {
        for block in [64, 480, 2_048] {
            let far = 0.02 * 48_000.0 / f64::from(block);
            // Never on time, and four at once.
            let uneven = |b: u32| far * f64::from(b.wrapping_mul(7_919) % 97) / 97.0;
            assert_eq!(watch(block, |b| (f64::from(b) + uneven(b), 0)), None);
            assert_eq!(watch(block, |b| (f64::from(b / 4 * 4), 0)), None);
            // Every third block is lost, and known to be.
            assert_eq!(
                watch(block, |b| (f64::from(b + b / 3), u32::from(b % 3 == 0))),
                None
            );
        }
        // Nobody knows of these: 0 to 40 blocks lost here and there.
        let lost = |b: u32| (0..b / 60).map(|i| i.wrapping_mul(31) % 41).sum::<u32>();
        assert_eq!(watch(480, |b| (f64::from(b + lost(b)), 0)), None);
        // The computer slept.
        assert_eq!(
            watch(480, |b| (f64::from(b) + if b > 900 { 9e5 } else { 0.0 }, 0)),
            None
        );
    }
}

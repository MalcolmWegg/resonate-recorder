//! Blocks a driver has lost, by its own count of samples. After a DPC spike the interface has gone
//! on without us. A driver that counts the samples of its hardware tells how many are gone with
//! the very next block; without that only the time shows it, two seconds later.

/// So many blocks in a row must fit before a count is believed.
const TRUST: u32 = 50;
/// A count cannot run ahead of the clock by more than this.
const AHEAD_SECS: f64 = 0.005;
/// The most a sound card's clock is off.
const DRIFT: f64 = 0.003;

pub struct OwnCount {
    block: i64,
    rate: f64,
    last: Option<i64>,
    fits: u32,
    /// The earliest a block has come, against its place in the driver's count, in seconds.
    earliest: f64,
}

impl OwnCount {
    pub fn new(block: u32, rate: u32) -> Self {
        Self {
            block: i64::from(block.max(1)),
            rate: f64::from(rate.max(1)),
            last: None,
            fits: 0,
            earliest: f64::INFINITY,
        }
    }

    /// Blocks lost before the one that has just come. `position`: the driver's count, if it has
    /// one; `now`: nanoseconds. A driver that only counts its calls, or counts nonsense, never
    /// tells anything here.
    pub fn lost_before(&mut self, position: Option<i64>, now: u64) -> u32 {
        let Some(position) = position else {
            (self.last, self.fits) = (None, 0);
            return 0;
        };
        let offset = now as f64 / 1e9 - position as f64 / self.rate;
        let Some(last) = self.last.replace(position) else {
            self.earliest = offset;
            return 0;
        };
        let step = position.saturating_sub(last);
        if step == self.block {
            self.fits = self.fits.saturating_add(1);
            self.earliest += DRIFT * self.block as f64 / self.rate;
            self.earliest = self.earliest.min(offset);
            return 0;
        }
        let whole = step > 0 && step % self.block == 0;
        if self.fits < TRUST || !whole || offset < self.earliest - AHEAD_SECS {
            (self.fits, self.earliest) = (0, offset);
            return 0;
        }
        u32::try_from(step / self.block - 1).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// 500 blocks of 480 at 48 kHz; `place(i)`: the driver's count, `time(i)`: when it comes.
    fn run(place: impl Fn(i64) -> i64, time: impl Fn(i64) -> u64) -> Vec<(i64, u32)> {
        let mut c = OwnCount::new(480, 48_000);
        (0..500)
            .map(|i| (i, c.lost_before(Some(place(i)), time(i))))
            .filter(|(_, lost)| *lost > 0)
            .collect()
    }

    #[test]
    fn a_spike_is_known_with_the_next_block() {
        let gone = |i: i64| i + if i >= 200 { 5 } else { 0 } + if i >= 203 { 1 } else { 0 };
        let time = |i: i64| gone(i) as u64 * 10 * MS + (i % 3) as u64 * MS;
        assert_eq!(run(|i| gone(i) * 480, time), [(200, 5), (203, 1)]);
        // The call before the spike was itself held up by it.
        let late = |i: i64| time(i) + if i == 199 { 48 * MS } else { 0 };
        assert_eq!(run(|i| gone(i) * 480, late), [(200, 5), (203, 1)]);
    }

    #[test]
    fn nothing_is_made_up() {
        let time = |i: i64| i as u64 * 10 * MS;
        assert_eq!(run(|i| i * 480, time), [], "all is well");
        assert_eq!(run(|i| i * 480, |i| time(i / 4 * 4)), [], "four at once");
        // Counts that jump although no time went by, that go back, or are never the same.
        assert_eq!(run(|i| (i + i64::from(i >= 200) * 5) * 480, time), []);
        assert_eq!(run(|i| (i % 100) * 480, time), []);
        assert_eq!(run(|i| i * 480 + i % 7, time), []);
        let mut c = OwnCount::new(480, 48_000);
        assert!((0..500).all(|i| c.lost_before(None, time(i)) == 0));
        assert_eq!(c.lost_before(Some(i64::MAX), 0), 0);
        assert_eq!(c.lost_before(Some(i64::MIN), 0), 0);
    }
}

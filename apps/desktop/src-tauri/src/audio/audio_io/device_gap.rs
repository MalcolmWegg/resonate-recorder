//! Finds audio that was thrown away before we got it.
//!
//! Sound systems discard samples when a program is late to collect them, and `cpal` hides the
//! flags that say so. But if the packets no longer add up to the time that went by, samples are
//! missing. Audio can come late but never early, so the earliest packets mark the true clock.

/// A shift larger than this is lost audio; normal packet timing stays within 1 ms.
const LOST_SECS: f64 = 0.004;
/// Every packet must be late for this long, and at least this many of them.
const CONFIRM_SECS: f64 = 0.19;
const CONFIRM_PACKETS: u32 = 6;
/// ASIO has no time stamps, only the moment a block arrives. A driver that also plays may hand
/// over its blocks late for a second and then catch up, with nothing lost.
const CONFIRM_ASIO_SECS: f64 = 2.0;
/// ASIO drivers drop whole blocks. Allow for this much of one in the timing.
const PART_OF_BLOCK: f64 = 0.2;
/// Late by less than a block: only follow what the clock of the card can explain. Taking the
/// whole shift would hide a block lost in the same moment.
const ASIO_SLOW: f64 = 0.0002;
/// The slowest sound card to expect: 0.1 % pull-down, with room to spare.
const MAX_SLOW: f64 = 0.003;
/// Share of an early packet to believe, so that one wrong time stamp does little harm.
const EARLY: f64 = 0.2;

#[derive(Debug, Default)]
pub struct DeviceGap {
    delivered_secs: f64,
    base: Option<f64>,
    pending_secs: f64,
    pending: u32,
    shift: f64,
    asio: bool,
    /// The driver was started again: what is missing before its first block is certain.
    resumed: bool,
}

impl DeviceGap {
    /// For blocks timed by their arrival, all of one size.
    pub fn for_asio() -> Self {
        Self {
            asio: true,
            ..Self::default()
        }
    }

    /// These frames are known to be lost: they are not to be found a second time.
    #[cfg(any(test, all(windows, feature = "asio")))]
    pub fn skipped(&mut self, frames: u64, sample_rate: u32) {
        self.delivered_secs += frames as f64 / f64::from(sample_rate.max(1));
    }

    /// The driver has been started again. The hole goes in front of its first block, instead
    /// of behind the two seconds it takes to be sure of a dropped one.
    pub fn resumed(&mut self) {
        self.resumed = true;
    }

    /// A packet of `frames` whose first sample was captured at `at` seconds. Returns frames now
    /// known to be lost.
    pub fn packet(&mut self, at: f64, frames: usize, sample_rate: u32) -> u64 {
        let hz = f64::from(sample_rate.max(1));
        let secs = frames as f64 / hz;
        let offset = at - self.delivered_secs;
        self.delivered_secs += secs;
        let Some(base) = self.base else {
            self.base = Some(offset);
            return 0;
        };
        let late = offset - base;
        if std::mem::take(&mut self.resumed) && late > LOST_SECS {
            self.pending = 0;
            self.base = Some(offset);
            return (late * hz).round() as u64;
        }
        if late <= LOST_SECS {
            self.pending = 0;
            self.base = Some(if late < 0.0 {
                base + EARLY * late
            } else {
                base + late.min(MAX_SLOW * secs)
            });
            return 0;
        }
        if self.pending == 0 {
            (self.pending_secs, self.shift) = (0.0, late);
        }
        self.pending += 1;
        self.pending_secs += secs;
        self.shift = self.shift.min(late);
        let wait = if self.asio {
            CONFIRM_ASIO_SECS
        } else {
            CONFIRM_SECS
        };
        if self.pending < CONFIRM_PACKETS || self.pending_secs < wait {
            return 0;
        }
        self.pending = 0;
        if self.asio {
            let blocks = (self.shift / secs.max(1e-6) + PART_OF_BLOCK).floor();
            let by = if blocks >= 1.0 {
                blocks * secs
            } else {
                self.shift.min(ASIO_SLOW * self.pending_secs)
            };
            self.base = Some(base + by);
            return blocks as u64 * frames as u64;
        }
        self.base = Some(base + self.shift);
        (self.shift * hz).round() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    /// Ten minutes of packets of `frames(i)`, with jitter, on a card `ppm` slow. `skip(i)`
    /// frames vanish before packet `i`; `glitch(i)` seconds are added to its time stamp.
    /// Returns everything reported as lost.
    fn feed(
        frames: impl Fn(u32) -> u32,
        ppm: f64,
        skip: impl Fn(u32) -> u32,
        glitch: impl Fn(u32) -> f64,
    ) -> u64 {
        let mut g = DeviceGap::default();
        let (mut card, mut lost, mut i) = (0.0, 0, 0);
        while card < 600.0 {
            card += f64::from(skip(i)) / f64::from(SR);
            let at = card * (1.0 + ppm * 1e-6) + f64::from(i % 3) * 0.0005 + glitch(i);
            lost += g.packet(at, frames(i) as usize, SR);
            card += f64::from(frames(i)) / f64::from(SR);
            i += 1;
        }
        lost
    }

    #[test]
    fn healthy_sound_cards_never_report_a_loss() {
        // Slow and fast clocks, tiny and huge or uneven packets, and wrong time stamps.
        let glitch = |i: u32| match i % 500 {
            0..=4 => 0.03,
            250 => -0.005,
            _ => 0.0,
        };
        for ppm in [-1_100.0, -50.0, 0.0, 50.0, 1_100.0] {
            for size in [64, 480, 1_200, 2_048] {
                assert_eq!(feed(|_| size, ppm, |_| 0, glitch), 0, "{ppm} {size}");
            }
            let uneven = |i: u32| if i.is_multiple_of(7) { 2_400 } else { 1_200 };
            assert_eq!(feed(uneven, ppm, |_| 0, |_| 0.0), 0, "{ppm}");
        }
    }

    /// Measured on an ASIO driver that recorded and played: for up to a second and a half every
    /// block came 4 to 8 ms late, then on time again. The sound was complete.
    #[test]
    fn asio_blocks_that_come_late_for_a_while_are_not_lost_but_dropped_blocks_are() {
        let run = |mut g: DeviceGap, dropped: u32, ppm: f64| {
            let (mut card, mut lost) = (0.0, 0);
            for i in 0..6_000_u32 {
                if i == 3_333 {
                    card += f64::from(dropped * 480) / f64::from(SR);
                }
                let late = if i % 400 < 150 { 0.0068 } else { 0.0 };
                lost += g.packet(card * (1.0 + ppm * 1e-6) + late, 480, SR);
                card += 0.01;
            }
            lost
        };
        for ppm in [-150.0, 0.0, 150.0] {
            for blocks in [0, 1, 2, 9] {
                let lost = run(DeviceGap::for_asio(), blocks, ppm);
                assert_eq!(lost, u64::from(blocks) * 480, "{blocks} {ppm}");
            }
        }
        assert!(run(DeviceGap::default(), 0, 0.0) > 0, "the case itself");
        // A driver whose delay grows for good, by less than a block.
        let mut g = DeviceGap::for_asio();
        let shifted = |i: u32| f64::from(i) * 0.01 + if i > 500 { 0.007 } else { 0.0 };
        assert_eq!(
            (0..2_000)
                .map(|i| g.packet(shifted(i), 480, SR))
                .sum::<u64>(),
            0
        );
    }

    /// A driver that crashed and was started again 1.234 s later: the hole is known with the
    /// first block, to the sample, and is not found again. Blocks this program had no room for
    /// are known without looking at the time.
    #[test]
    fn after_a_restart_the_hole_is_placed_at_once() {
        let mut g = DeviceGap::for_asio();
        let block = |i: u32| f64::from(i) * 0.01;
        assert_eq!(
            (0..500).map(|i| g.packet(block(i), 480, SR)).sum::<u64>(),
            0
        );
        g.resumed();
        let lost: Vec<u64> = (500..1_500)
            .map(|i| g.packet(block(i) + 1.234, 480, SR))
            .collect();
        assert_eq!((lost[0], lost.iter().sum::<u64>()), (59_232, 59_232));
        g.skipped(5 * 480, SR);
        let after = (1_505..2_500).map(|i| g.packet(block(i) + 1.234, 480, SR));
        assert_eq!(after.sum::<u64>(), 0);
        // Restarted without a loss: nothing is made up.
        g.resumed();
        let after = (2_500..3_000).map(|i| g.packet(block(i) + 1.234, 480, SR));
        assert_eq!(after.sum::<u64>(), 0);
    }

    #[test]
    fn lost_audio_is_counted_to_within_a_millisecond() {
        for ppm in [-200.0, 0.0, 200.0] {
            let holes = std::cell::Cell::new(0);
            let skip = |i: u32| {
                if i % 1_000 == 500 {
                    holes.set(holes.get() + 1);
                    1_344
                } else {
                    0
                }
            };
            let lost = feed(|_| 480, ppm, skip, |_| 0.0);
            let real = holes.get() * 1_344;
            assert!(lost.abs_diff(real) < holes.get() * 48, "{lost} {real}");
        }
    }
}

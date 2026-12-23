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
}

impl DeviceGap {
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
        if self.pending < CONFIRM_PACKETS || self.pending_secs < CONFIRM_SECS {
            return 0;
        }
        self.pending = 0;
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

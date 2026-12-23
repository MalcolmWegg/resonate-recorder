//! Finds audio Windows threw away before we got it.
//!
//! WASAPI discards samples when a program is late to collect them. `cpal` hides the flag that
//! says so, but it does pass on when each packet was captured: if the packets no longer add up
//! to the time that went by, samples are missing.

/// A shift larger than this is lost audio; normal packet timing is far steadier.
const LOST_SECS: f64 = 0.004;
/// How long packets must keep arriving late, so a few badly timed ones are not reported.
const CONFIRM_SECS: f64 = 0.095;

#[derive(Debug, Default)]
pub struct DeviceGap {
    delivered_secs: f64,
    base: Option<f64>,
    pending: f64,
    shift: f64,
}

impl DeviceGap {
    /// A packet of `frames`, captured at `at` seconds. Returns frames now known to be lost.
    pub fn packet(&mut self, at: f64, frames: usize, sample_rate: u32) -> u64 {
        let hz = f64::from(sample_rate.max(1));
        let offset = at - self.delivered_secs;
        self.delivered_secs += frames as f64 / hz;
        let Some(base) = self.base else {
            self.base = Some(offset);
            return 0;
        };
        let late = offset - base;
        if late <= LOST_SECS {
            self.pending = 0.0;
            // Follow the small speed difference between sound card and computer clock.
            self.base = Some(base + 0.02 * late);
            return 0;
        }
        self.shift = if self.pending == 0.0 {
            late
        } else {
            self.shift.min(late)
        };
        self.pending += frames as f64 / hz;
        if self.pending < CONFIRM_SECS {
            return 0;
        }
        self.pending = 0.0;
        self.base = Some(base + self.shift);
        (self.shift * hz).round() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    /// 480-frame packets with 1 ms jitter and a 200 ppm fast clock; `skip(i)` frames vanish
    /// before packet `i`. Returns everything reported as lost.
    fn feed(n: u32, skip: impl Fn(u32) -> u32, glitch: impl Fn(u32) -> f64) -> u64 {
        let mut g = DeviceGap::default();
        let mut card = 0.0;
        let mut lost = 0;
        for i in 0..n {
            card += f64::from(skip(i)) / f64::from(SR);
            let at = card * 1.0002 + f64::from(i % 3) * 0.0005 + glitch(i);
            lost += g.packet(at, 480, SR);
            card += 0.01;
        }
        lost
    }

    #[test]
    fn steady_audio_and_single_late_time_stamps_report_nothing() {
        let glitch = |i: u32| if i % 50 < 4 { 0.03 } else { 0.0 };
        assert_eq!(feed(60_000, |_| 0, glitch), 0);
    }

    #[test]
    fn lost_audio_is_counted() {
        let lost = feed(6_000, |i| if i % 1000 == 500 { 1_344 } else { 0 }, |_| 0.0);
        assert!(lost.abs_diff(6 * 1_344) < 6 * 60, "{lost}");
    }
}

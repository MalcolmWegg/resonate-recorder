//! Time-of-day timecode that starts on the wall clock.
//!
//! At 23.976 and 29.97 NDF the frame numbers run 0.1 % slower than real time, so counting them
//! from midnight reads over a minute behind a watch by evening. Like other recorders, the cart
//! sets the digits from the clock once and then lets them run.

use rr_timecode::{FrameRate, Timecode};

#[derive(Debug, Default)]
pub struct TodRun {
    state: Option<State>,
}

#[derive(Debug, Clone, Copy)]
struct State {
    /// TC position in samples since 00:00:00:00.
    tr: f64,
    /// Computer clock (samples since local midnight) at the same moment.
    raw: f64,
    rate: FrameRate,
    sr: u32,
}

impl TodRun {
    /// Set the digits from the clock again at the next [`Self::step`].
    pub fn rejam(&mut self) {
        self.state = None;
    }

    /// Position now, given the computer clock in samples since local midnight.
    pub fn step(&mut self, raw: f64, rate: FrameRate, sr: u32) -> f64 {
        let hz = f64::from(sr.max(1));
        let tr = match self.state {
            Some(s) if s.rate == rate => {
                let scale = hz / f64::from(s.sr.max(1));
                let mut ran = raw - s.raw * scale;
                if ran < -43_200.0 * hz {
                    ran += 86_400.0 * hz; // past midnight
                }
                s.tr * scale + ran
            }
            _ => wall_position(raw / hz, rate, sr).unwrap_or(raw),
        };
        self.state = Some(State { tr, raw, rate, sr });
        tr
    }
}

/// TC position whose digits read `secs` since midnight.
fn wall_position(secs: f64, rate: FrameRate, sr: u32) -> Option<f64> {
    let whole = secs.max(0.0) as u64 % 86_400;
    let (h, m, s) = (whole / 3600, whole / 60 % 60, whole % 60);
    let tc = Timecode::new(h as u8, m as u8, s as u8, 0);
    // The first second of most minutes has no frame 00 in drop frame.
    let tc = if tc.is_valid_for(rate) {
        tc
    } else {
        Timecode::new(h as u8, m as u8, s as u8, 2)
    };
    let start = tc.to_time_reference(rate, sr).ok()? as f64;
    Some(start + secs.max(0.0).fract() * f64::from(sr))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn digits(tr: f64, rate: FrameRate) -> (u8, u8, u8) {
        let spf = rate.samples_per_frame_f64(SR).expect("spf");
        let day = rate.frames_per_day();
        let tc = Timecode::from_frame_count(((tr + 0.51) / spf) as u64 % day, rate);
        (tc.hours, tc.minutes, tc.seconds)
    }

    #[test]
    fn starts_on_the_wall_clock_at_every_rate_then_runs_in_real_time() {
        for rate in [
            FrameRate::Fps23_976,
            FrameRate::Fps24,
            FrameRate::Fps25,
            FrameRate::Fps29_97Df,
            FrameRate::Fps29_97Ndf,
            FrameRate::Fps30,
        ] {
            let mut t = TodRun::default();
            let wall = (20.0 * 3600.0 + 42.0 * 60.0 + 19.5) * f64::from(SR);
            let first = t.step(wall, rate, SR);
            assert_eq!(digits(first, rate), (20, 42, 19), "{rate:?}");
            assert_eq!(t.step(wall + 4_800.0, rate, SR), first + 4_800.0);
        }
    }

    #[test]
    fn runs_through_midnight_and_sets_itself_again_when_asked() {
        let (rate, hz) = (FrameRate::Fps23_976, f64::from(SR));
        let mut t = TodRun::default();
        let first = t.step(86_399.0 * hz, rate, SR);
        assert_eq!(t.step(2.0 * hz, rate, SR), first + 3.0 * hz);
        // An hour later the digits have fallen 3.6 s behind; asking again fixes that.
        assert_eq!(digits(t.step(3_602.0 * hz, rate, SR), rate), (0, 59, 58));
        t.rejam();
        assert_eq!(digits(t.step(3_602.0 * hz, rate, SR), rate), (1, 0, 2));
    }
}

//! LTC as a shape: the level at any place in the timecode. For timecode that follows a song: it
//! can jump, go round in a loop, and run at any speed, and is always where the song is.

use crate::framerate::FrameRate;
use crate::ltc_frame::{get_bit, LtcFrame};
use crate::ltc_synth::DEFAULT_SLEW_SAMPLES;
use crate::types::{Timecode, UserBits};

/// Two halves for each of the 80 bits.
const HALVES: usize = 160;

#[derive(Debug, Clone)]
pub struct LtcShape {
    rate: FrameRate,
    frame: Option<u64>,
    /// Up or down, in each half of a bit. A frame ends as it began: down.
    up: [bool; HALVES],
}

impl LtcShape {
    pub fn new(rate: FrameRate) -> Self {
        Self {
            rate,
            frame: None,
            up: [false; HALVES],
        }
    }

    fn draw(&mut self, frame: u64) {
        self.frame = Some(frame);
        let tc = Timecode::from_frame_count(frame, self.rate);
        let bits = LtcFrame::new(tc, self.rate, UserBits::ZERO)
            .and_then(|f| f.encode_bits(self.rate))
            .unwrap_or_default();
        let mut up = false;
        for (bit, halves) in self.up.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            up = !up;
            halves[0] = up;
            up ^= get_bit(&bits, bit) == 1;
            halves[1] = up;
        }
    }

    /// -1..1 at `place` (frames since 00:00:00:00). `step`: frames from one sample to the next.
    /// Nothing is allocated.
    pub fn at(&mut self, place: f64, step: f64) -> f32 {
        let place = place.rem_euclid(self.rate.frames_per_day() as f64);
        let frame = place as u64;
        if self.frame != Some(frame) {
            self.draw(frame);
        }
        let halves = place.fract() * HALVES as f64;
        let half = (halves as usize).min(HALVES - 1);
        let level = |up: bool| if up { 1.0 } else { -1.0 };
        let now = level(self.up[half]);
        let before = level(half > 0 && self.up[half - 1]);
        // No edge is steeper than a cable and a tape can take.
        let slew = (DEFAULT_SLEW_SAMPLES as f64 * step.abs() * HALVES as f64).clamp(1e-9, 0.5);
        let gone = ((halves - half as f64) / slew).min(1.0);
        (before + (now - before) * gone) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ltc_decode::LtcDecoder;

    /// Reads `secs` of it at 48 kHz: all timecodes, and the sample each one began at.
    fn read(rate: FrameRate, from: f64, speed: f64, secs: f64) -> Vec<(Timecode, u64)> {
        let mut shape = LtcShape::new(rate);
        let mut dec = LtcDecoder::new(48_000, rate).expect("decoder");
        let step = speed * rate.exact_fps_f64() / 48_000.0;
        let place = |n: usize| from + n as f64 * step;
        (0..(secs * 48_000.0) as usize)
            .filter_map(|n| dec.process_sample(shape.at(place(n), step) * 0.35))
            .map(|f| (f.frame.tc, f.frame_start_sample))
            .collect()
    }

    #[test]
    fn every_rate_is_read_back_where_it_was_put_at_every_speed() {
        for rate in FrameRate::ALL {
            for speed in [0.8, 1.0, 1.2] {
                let from = 3_600.0 * rate.exact_fps_f64().ceil();
                let all = read(rate, from, speed, 2.0);
                assert!(all.len() > 30, "{rate:?} at {speed}: {}", all.len());
                for (tc, at) in all {
                    let frame = tc.to_frame_count(rate).expect("tc") as f64;
                    let due = (frame - from) / (speed * rate.exact_fps_f64()) * 48_000.0;
                    let off = (due - at as f64).abs();
                    assert!(off < 6.0, "{rate:?} at {speed}: {off} samples off");
                }
            }
        }
    }

    #[test]
    fn before_midnight_goes_on_after_it() {
        // Half a second before the song begins at 00:00:00:00.
        let all = read(FrameRate::Fps25, -12.5, 1.0, 1.0);
        let first = all.first().map(|(tc, _)| (tc.hours, tc.seconds));
        assert_eq!(first, Some((23, 59)));
        assert_eq!(all.last().map(|(tc, _)| tc.hours), Some(0));
    }
}

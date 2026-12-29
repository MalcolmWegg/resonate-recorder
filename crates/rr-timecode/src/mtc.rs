//! MIDI timecode (MTC): quarter frames, eight of which carry one timecode.

use crate::framerate::FrameRate;
use crate::types::Timecode;

/// What a set of eight quarter frames says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MtcTime {
    /// The timecode at the moment the FIRST of the eight was sent.
    pub tc: Timecode,
    pub rate: FrameRate,
}

/// The frame rate on the wire. It does not tell 23.976 from 24, nor 29.97 NDF from 30: there
/// the project's rate counts.
fn rate_of(code: u8, project: FrameRate) -> FrameRate {
    match (code & 3, project) {
        (0, FrameRate::Fps23_976) => FrameRate::Fps23_976,
        (0, _) => FrameRate::Fps24,
        (1, _) => FrameRate::Fps25,
        (2, _) => FrameRate::Fps29_97Df,
        (_, FrameRate::Fps29_97Ndf) => FrameRate::Fps29_97Ndf,
        _ => FrameRate::Fps30,
    }
}

/// Puts quarter frames together. Backwards, or with one missing, they say nothing.
#[derive(Debug, Clone, Default)]
pub struct MtcReader {
    nibbles: [u8; 8],
    next: u8,
}

impl MtcReader {
    /// One MIDI message. Returns which quarter frame of the set it was, if it was one that fits.
    pub fn read(&mut self, message: &[u8]) -> Option<u8> {
        let [0xF1, data @ 0..=0x7F] = *message else {
            return None;
        };
        let piece = data >> 4;
        if piece != self.next && piece != 0 {
            self.next = 0;
            return None;
        }
        self.nibbles[usize::from(piece)] = data & 0x0F;
        self.next = (piece + 1) % 8;
        Some(piece)
    }

    /// The timecode, right after the eighth quarter frame. `None` for one that does not exist.
    pub fn time(&self, project: FrameRate) -> Option<MtcTime> {
        let n = &self.nibbles;
        let two = |low: usize, high: u8| (n[low + 1] & high) << 4 | n[low];
        let rate = rate_of(n[7] >> 1, project);
        let tc = Timecode::validated(two(6, 1), two(4, 3), two(2, 3), two(0, 1), rate).ok()?;
        Some(MtcTime { tc, rate })
    }
}

/// The eight messages for `tc`.
pub fn quarter_frames(tc: Timecode, rate: FrameRate) -> [[u8; 2]; 8] {
    let code = match rate {
        FrameRate::Fps23_976 | FrameRate::Fps24 => 0,
        FrameRate::Fps25 => 1,
        FrameRate::Fps29_97Df => 2,
        FrameRate::Fps29_97Ndf | FrameRate::Fps30 => 3,
    };
    let pairs = [tc.frames, tc.seconds, tc.minutes, tc.hours | code << 5];
    std::array::from_fn(|i| {
        let byte = pairs[i / 2];
        let nibble = if i % 2 == 0 { byte & 0x0F } else { byte >> 4 };
        [0xF1, (i as u8) << 4 | nibble]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(r: &mut MtcReader, set: &[[u8; 2]]) -> Option<u8> {
        set.iter().map(|m| r.read(m)).last().flatten()
    }

    #[test]
    fn every_rate_comes_back_as_it_was_sent() {
        for rate in FrameRate::ALL {
            for tc in [(0, 0, 0, 0), (23, 59, 59, 23), (17, 40, 31, 16)] {
                let tc = Timecode::new(tc.0, tc.1, tc.2, tc.3);
                let mut r = MtcReader::default();
                assert_eq!(feed(&mut r, &quarter_frames(tc, rate)), Some(7));
                assert_eq!(r.time(rate), Some(MtcTime { tc, rate }));
            }
        }
    }

    #[test]
    fn a_missing_one_or_backwards_says_nothing_until_the_next_set() {
        let set = quarter_frames(Timecode::new(1, 2, 3, 4), FrameRate::Fps25);
        let mut r = MtcReader::default();
        // Begins in the middle, as when the cable is plugged in.
        assert_eq!(feed(&mut r, &set[3..]), None);
        let mut hole = set.to_vec();
        hole.remove(4);
        assert_eq!(feed(&mut r, &hole), None);
        let back: Vec<_> = set.iter().rev().copied().collect();
        assert!(back.iter().all(|m| r.read(m) != Some(7)));
        assert_eq!(feed(&mut r, &set), Some(7));
        // Other MIDI in between does no harm; nonsense never becomes a timecode.
        assert_eq!(r.read(&[0x90, 60, 100]), None);
        assert_eq!(r.read(&[0xF1, 0x90]), None);
        assert_eq!(r.read(&[]), None);
        let bad = [0xF, 0x11, 0x2F, 0x33, 0x4F, 0x53, 0x6F, 0x77];
        assert_eq!(feed(&mut r, &bad.map(|b| [0xF1, b])), Some(7));
        assert_eq!(r.time(FrameRate::Fps25), None);
    }

    #[test]
    fn a_rate_that_differs_from_the_project_is_told() {
        let set = quarter_frames(Timecode::new(1, 0, 0, 0), FrameRate::Fps25);
        let mut r = MtcReader::default();
        feed(&mut r, &set);
        let rate = r.time(FrameRate::Fps23_976).map(|t| t.rate);
        assert_eq!(rate, Some(FrameRate::Fps25));
    }
}

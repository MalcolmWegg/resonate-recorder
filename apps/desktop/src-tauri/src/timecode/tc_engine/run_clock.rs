//! The timecode clock that counts on the sound card.

use super::TapPos;
use std::time::Duration;

/// Input is considered stalled (device gone) when no block arrived for this long.
pub(super) const STALL: Duration = Duration::from_millis(250);

/// Longer than it takes to notice what is missing and fill it in.
pub(super) const FILL_WAIT: Duration = Duration::from_secs(5);

/// Free-running clock: TC position `tr` (samples since 00:00:00:00) at capture frame `abs`.
#[derive(Debug, Clone, Copy)]
pub(super) struct RunClock {
    pub(super) tr: f64,
    pub(super) pos: TapPos,
    /// The input is just back after a gap.
    pub(super) gap: Option<Gap>,
}

/// A gap the clock has already counted. Silence may still be filled in for it, and those
/// samples must not count again.
#[derive(Debug, Clone, Copy)]
pub(super) struct Gap {
    /// Samples counted that the input has not delivered.
    ahead: f64,
    /// Time since it came back.
    secs: f64,
}

impl RunClock {
    pub(super) fn new(tr: f64, pos: TapPos) -> Self {
        Self { tr, pos, gap: None }
    }

    /// Roll the anchor forward to `pos`. Exact integer samples while the stream runs; OS
    /// clock only across a gap (interface reopened, unplugged, computer asleep).
    ///
    /// `true` = the sound of a gap is not coming any more, not even as silence: from here on a
    /// position counted in samples is another time than before.
    pub(super) fn advance(&mut self, pos: TapPos) -> bool {
        let mut left_open = false;
        let sr = f64::from(pos.sample_rate.max(1));
        if pos.sample_rate != self.pos.sample_rate {
            self.tr *= sr / f64::from(self.pos.sample_rate.max(1));
        }
        let wall = pos.at.saturating_duration_since(self.pos.at).as_secs_f64()
            - self.pos.at.saturating_duration_since(pos.at).as_secs_f64();
        let same = pos.live
            && self.pos.live
            && pos.generation == self.pos.generation
            && pos.sample_rate == self.pos.sample_rate
            && pos.abs >= self.pos.abs;
        let samples = pos.abs.saturating_sub(self.pos.abs) as f64;
        let missing = wall * sr - samples;
        if !same {
            self.tr += wall.max(0.0) * sr;
            self.gap = None;
        } else if missing >= STALL.as_secs_f64() * sr {
            self.tr += wall * sr;
            let ahead = self.gap.map_or(0.0, |g| g.ahead) + missing;
            self.gap = Some(Gap { ahead, secs: 0.0 });
        } else if let Some(mut g) = self.gap.take() {
            self.tr += wall * sr;
            g.ahead += missing;
            g.secs += wall;
            if g.ahead < STALL.as_secs_f64() * sr {
                // Filled in: count by samples again, exactly as the file does.
                self.tr -= g.ahead;
            } else if g.secs < FILL_WAIT.as_secs_f64() {
                self.gap = Some(g);
            } else {
                left_open = true;
            }
        } else {
            self.tr += samples;
        }
        self.pos = pos;
        left_open
    }

    pub(super) fn at_abs(&self, abs: u64) -> f64 {
        self.tr + abs as f64 - self.pos.abs as f64
    }
}

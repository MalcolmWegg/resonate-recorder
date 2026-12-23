//! The mixer's own mic on SLATE and PRIVATE LINE (decision Q62).
//!
//! SLATE is heard on Mix L/R, IFB 1 (director), IFB 2 (boom op) and the dimmed headphones.
//! PRIVATE LINE is heard on IFB 2 and nowhere else. The mic gets its own input channel, which
//! no track can use, and the capture worker silences that channel in everything it hands on
//! except the feed to the output mixer. So no take, pre-roll, Always-Record, Time-Machine or
//! transcript can contain it, whatever the patch says.

use std::borrow::Cow;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How far the programme drops under the mixer's voice (-20 dB).
const DUCK: f32 = 0.9;
/// Fades instead of switching, so opening the mic does not click.
const FADE_SECS: f32 = 0.005;
const SLATE_HZ: f32 = 660.0;
const NONE: usize = usize::MAX;

/// Which hardware input is the talkback mic, shared with the capture worker.
pub struct TalkbackInput(AtomicUsize);

impl Default for TalkbackInput {
    fn default() -> Self {
        Self(AtomicUsize::new(NONE))
    }
}

impl TalkbackInput {
    pub fn set(&self, channel: Option<usize>) {
        self.0.store(channel.unwrap_or(NONE), Ordering::Release);
    }

    pub fn get(&self) -> Option<usize> {
        Some(self.0.load(Ordering::Acquire)).filter(|c| *c != NONE)
    }

    /// `block` as it may be kept: with the talkback mic silenced.
    pub fn silenced<'a>(&self, block: &'a [f32], channels: usize) -> Cow<'a, [f32]> {
        let Some(mic) = self.get().filter(|c| *c < channels) else {
            return Cow::Borrowed(block);
        };
        let mut kept = block.to_vec();
        for s in kept.iter_mut().skip(mic).step_by(channels) {
            *s = 0.0;
        }
        Cow::Owned(kept)
    }
}

/// What the mixer adds to each bus for one sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TalkFrame {
    /// Added to Mix L and R.
    pub mix: f32,
    /// Added to the headphones, after the programme in them was turned down by `phones_dim`.
    pub phones: f32,
    pub phones_dim: f32,
    /// Voice and programme factor for IFB 1 and IFB 2.
    pub ifb1: (f32, f32),
    pub ifb2: (f32, f32),
}

#[derive(Default)]
pub struct Talkback {
    slate: f32,
    private: f32,
    phase: f32,
}

fn fade(level: &mut f32, on: bool, step: f32) -> f32 {
    let to = if on { *level + step } else { *level - step };
    *level = to.clamp(0.0, 1.0);
    *level
}

impl Talkback {
    /// Others are about to hear IFB 2: stop at once, without the fade.
    pub fn cut_private(&mut self) {
        self.private = 0.0;
    }

    /// `mic` = the talkback mic's sample, `None` while no mic is chosen: SLATE is a tone then.
    #[inline]
    pub fn next(&mut self, slate: bool, private: bool, mic: Option<f32>, rate: f32) -> TalkFrame {
        let step = 1.0 / (FADE_SECS * rate);
        let s = fade(&mut self.slate, slate, step);
        let p = fade(&mut self.private, private && mic.is_some(), step);
        let duck = |by: f32| 1.0 - DUCK * by;
        let (said, in_mix) = match mic {
            Some(voice) => (voice * s, 1.0),
            None if s > 0.0 => {
                self.phase = (self.phase + TAU * SLATE_HZ / rate) % TAU;
                (self.phase.sin() * 0.18 * s, 0.5)
            }
            None => (0.0, 0.0),
        };
        TalkFrame {
            mix: said * in_mix,
            phones: said * 0.5,
            phones_dim: duck(s),
            ifb1: (said, duck(s)),
            ifb2: (said + mic.unwrap_or(0.0) * p, duck(s.max(p))),
        }
    }
}

#[cfg(test)]
#[path = "talkback_tests.rs"]
mod tests;

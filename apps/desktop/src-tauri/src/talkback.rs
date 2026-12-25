//! The mixer's own mic on SLATE and PRIVATE LINE (decision Q62).
//!
//! SLATE is heard on Mix L/R, IFB 1 (director), IFB 2 (boom op) and the dimmed headphones.
//! PRIVATE LINE is heard on IFB 2 and nowhere else. The mic gets its own input channel, which
//! no other track can use, and the capture worker silences that channel in everything it hands
//! on except the feed to the output mixer. So no take, pre-roll, Always-Record, Time-Machine or
//! transcript can contain PRIVATE LINE, whatever the patch says.
//!
//! One track can be chosen for SLATE. It is patched to the mic's channel, which then has sound
//! while the SLATE key is open and is silence at all other times.

use std::borrow::Cow;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How far the programme drops under the mixer's voice (-20 dB).
const DUCK: f32 = 0.9;
/// Fades instead of switching, so opening the mic does not click.
const FADE_SECS: f32 = 0.005;
const SLATE_HZ: f32 = 660.0;
const NONE: usize = usize::MAX;

/// What was said in private may still be on its way through the interface this long.
const PRIVATE_TAIL: Duration = Duration::from_millis(300);

/// Which hardware input is the talkback mic and which key is open, shared with the capture
/// worker.
pub struct TalkbackInput {
    channel: AtomicUsize,
    /// A track is to have SLATE on it.
    slate_track: AtomicBool,
    slate: AtomicBool,
    private: AtomicBool,
    private_closed: Mutex<Option<Instant>>,
}

impl Default for TalkbackInput {
    fn default() -> Self {
        Self {
            channel: AtomicUsize::new(NONE),
            slate_track: AtomicBool::new(false),
            slate: AtomicBool::new(false),
            private: AtomicBool::new(false),
            private_closed: Mutex::new(None),
        }
    }
}

/// How far the mic is open towards the slate track. Belongs to the capture worker.
#[derive(Default)]
pub struct SlateGate(f32);

impl TalkbackInput {
    pub fn set(&self, channel: Option<usize>) {
        self.open(false, false);
        self.channel
            .store(channel.unwrap_or(NONE), Ordering::Release);
    }

    pub fn get(&self) -> Option<usize> {
        Some(self.channel.load(Ordering::Acquire)).filter(|c| *c != NONE)
    }

    pub fn keep_slate(&self, on: bool) {
        self.slate_track.store(on, Ordering::Release);
    }

    /// What the keys say now. PRIVATE LINE closes the way to the track before anything else.
    pub fn open(&self, slate: bool, private: bool) {
        if private {
            self.private.store(true, Ordering::SeqCst);
        } else if self.private.load(Ordering::SeqCst) {
            if let Ok(mut at) = self.private_closed.lock() {
                *at = Some(Instant::now());
            }
            self.private.store(false, Ordering::SeqCst);
        }
        self.slate.store(slate && !private, Ordering::SeqCst);
    }

    /// Sound that was captured up to `behind` ago may go to the slate track.
    pub fn slate_is_kept(&self, behind: Duration) -> bool {
        let on = |b: &AtomicBool| b.load(Ordering::SeqCst);
        on(&self.slate_track)
            && on(&self.slate)
            && !on(&self.private)
            && self.private_closed.lock().is_ok_and(|at| {
                at.is_none_or(|t: Instant| t.elapsed() > behind.saturating_add(PRIVATE_TAIL))
            })
    }

    /// `block` as it may be kept: the talkback mic is silence in it, except for SLATE when a
    /// track is chosen for that. `behind` = how long ago its first sample may have been captured.
    pub fn kept<'a>(
        &self,
        block: &'a [f32],
        channels: usize,
        rate: u32,
        behind: Duration,
        gate: &mut SlateGate,
    ) -> Cow<'a, [f32]> {
        let Some(mic) = self.get().filter(|c| *c < channels) else {
            return Cow::Borrowed(block);
        };
        let slate = self.slate_is_kept(behind);
        if self.private.load(Ordering::SeqCst) {
            gate.0 = 0.0; // at once, without the fade
        }
        let step = 1.0 / (FADE_SECS * rate.max(8_000) as f32);
        let mut kept = block.to_vec();
        for s in kept.iter_mut().skip(mic).step_by(channels) {
            *s *= fade(&mut gate.0, slate, step);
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

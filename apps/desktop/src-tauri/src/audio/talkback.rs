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
//!
//! If it is asked for, SLATE is also added to all other tracks, but never to the timecode. The
//! sync beep always is.

use std::borrow::Cow;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How far the programme drops under the mixer's voice (-20 dB).
const DUCK: f32 = 0.9;
/// Fades instead of switching, so opening the mic does not click.
const FADE_SECS: f32 = 0.005;
const SLATE_HZ: f32 = 660.0;
const NONE: usize = usize::MAX;
/// The sync beep: about a frame of 1 kHz at -12 dB.
const BEEP_HZ: f32 = 1_000.0;
const BEEP_SECS: f32 = 0.04;
const BEEP_LEVEL: f32 = 0.25;
const TONE_LEVEL: f32 = 0.18;

/// What was said in private may still be on its way through the interface this long.
const PRIVATE_TAIL: Duration = Duration::from_millis(300);

/// Which hardware input is the talkback mic and which key is open, shared with the capture
/// worker.
pub struct TalkbackInput {
    channel: AtomicUsize,
    /// A track is to have SLATE on it.
    slate_track: AtomicBool,
    /// SLATE goes on all tracks.
    all_tracks: AtomicBool,
    /// The input with timecode, which must stay as it is.
    timecode: AtomicUsize,
    /// How often a beep was asked for.
    beeps: AtomicU32,
    slate: AtomicBool,
    private: AtomicBool,
    private_closed: Mutex<Option<Instant>>,
}

impl Default for TalkbackInput {
    fn default() -> Self {
        Self {
            channel: AtomicUsize::new(NONE),
            slate_track: AtomicBool::new(false),
            all_tracks: AtomicBool::new(false),
            timecode: AtomicUsize::new(NONE),
            beeps: AtomicU32::new(0),
            slate: AtomicBool::new(false),
            private: AtomicBool::new(false),
            private_closed: Mutex::new(None),
        }
    }
}

/// How far the mic is open towards the slate track and towards all others, and what is being
/// made here. Belongs to the capture worker.
#[derive(Default)]
pub struct SlateGate {
    track: f32,
    all: f32,
    phase: f32,
    beeps: u32,
    beep: Beep,
}

/// The sync beep, sample by sample.
#[derive(Default)]
struct Beep {
    /// Samples played. `None` = quiet.
    at: Option<u32>,
}

impl Beep {
    fn start(&mut self) {
        self.at = Some(0);
    }

    #[inline]
    fn next(&mut self, rate: f32) -> f32 {
        let Some(n) = self.at else { return 0.0 };
        let secs = n as f32 / rate;
        self.at = (secs < BEEP_SECS).then_some(n + 1);
        // One millisecond up and down: sharp enough to cut on, and no click.
        let edge = (secs.min(BEEP_SECS - secs) / 0.001).clamp(0.0, 1.0);
        (TAU * BEEP_HZ * secs).sin() * BEEP_LEVEL * edge
    }
}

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

    pub fn slate_on_all(&self, on: bool) {
        self.all_tracks.store(on, Ordering::Release);
    }

    pub fn keep_timecode_clean(&self, channel: Option<usize>) {
        let channel = channel.unwrap_or(NONE);
        self.timecode.store(channel, Ordering::Release);
    }

    /// A beep on all tracks.
    pub fn beep(&self) {
        self.beeps.fetch_add(1, Ordering::AcqRel);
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
        self.slate_track.load(Ordering::SeqCst) && self.may_be_kept(behind)
    }

    /// The mic as it was up to `behind` ago may be kept.
    fn may_be_kept(&self, behind: Duration) -> bool {
        let on = |b: &AtomicBool| b.load(Ordering::SeqCst);
        on(&self.slate)
            && !on(&self.private)
            && self.private_closed.lock().is_ok_and(|at| {
                at.is_none_or(|t: Instant| t.elapsed() > behind.saturating_add(PRIVATE_TAIL))
            })
    }

    /// `block` as it may be kept: the talkback mic is silence in it, except for SLATE when a
    /// track is chosen for that. SLATE and the beep are added to the others. `behind` = how long ago its first sample may have been captured.
    pub fn kept<'a>(
        &self,
        block: &'a [f32],
        channels: usize,
        rate: u32,
        behind: Duration,
        gate: &mut SlateGate,
    ) -> Cow<'a, [f32]> {
        let mic = self.get().filter(|c| *c < channels);
        let on = |b: &AtomicBool| b.load(Ordering::SeqCst);
        let beeps = self.beeps.load(Ordering::Acquire);
        if beeps != gate.beeps {
            gate.beeps = beeps;
            gate.beep.start();
        }
        // Without a mic SLATE is a tone, in which nothing private can be.
        let open = match mic {
            Some(_) => self.may_be_kept(behind),
            None => on(&self.slate),
        };
        let (to_track, to_all) = (open && on(&self.slate_track), open && on(&self.all_tracks));
        let adds = to_all || gate.all > 0.0 || gate.beep.at.is_some();
        if mic.is_none() && !adds {
            return Cow::Borrowed(block);
        }
        if on(&self.private) {
            // At once, without the fade.
            (gate.track, gate.all) = (0.0, 0.0);
        }
        let hz = rate.max(8_000) as f32;
        let step = 1.0 / (FADE_SECS * hz);
        let timecode = self.timecode.load(Ordering::Acquire);
        let mut kept = block.to_vec();
        for frame in kept.chunks_exact_mut(channels.max(1)) {
            let mut said = 0.0;
            if let Some(s) = mic.and_then(|m| frame.get_mut(m)) {
                said = *s;
                *s *= fade(&mut gate.track, to_track, step);
            }
            if !adds {
                continue;
            }
            let level = fade(&mut gate.all, to_all, step);
            if mic.is_none() {
                said = tone(&mut gate.phase, hz);
            }
            let beep = gate.beep.next(hz);
            let more = said * level + beep;
            for (c, s) in frame.iter_mut().enumerate() {
                if Some(c) == mic {
                    *s += beep;
                } else if c != timecode {
                    *s += more;
                }
            }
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
    beep: Beep,
}

fn fade(level: &mut f32, on: bool, step: f32) -> f32 {
    let to = if on { *level + step } else { *level - step };
    *level = to.clamp(0.0, 1.0);
    *level
}

/// SLATE without a mic.
fn tone(phase: &mut f32, rate: f32) -> f32 {
    *phase = (*phase + TAU * SLATE_HZ / rate) % TAU;
    phase.sin() * TONE_LEVEL
}

impl Talkback {
    /// For the ears, at the same time as on the tracks.
    pub fn beep(&mut self) {
        self.beep.start();
    }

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
            None if s > 0.0 => (tone(&mut self.phase, rate) * s, 0.5),
            None => (0.0, 0.0),
        };
        let beep = self.beep.next(rate);
        TalkFrame {
            mix: said * in_mix + beep,
            phones: said * 0.5 + beep,
            phones_dim: duck(s),
            ifb1: (said + beep, duck(s)),
            ifb2: (said + mic.unwrap_or(0.0) * p + beep, duck(s.max(p))),
        }
    }
}

#[cfg(test)]
#[path = "talkback_tests.rs"]
mod tests;

//! A line between the console and the recorder that is broken: the console has sound, and nothing
//! comes in here.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const BANNER_DEAD_LINE: &str = "DEAD_LINE";
/// Levels come from the console this often.
const LOOK: Duration = Duration::from_millis(250);
/// Louder than this is sound, whatever the console calls 0 dB.
const SOUND: f32 = -40.0;
/// Quieter than this is nothing, or only the noise of an input without a signal.
const NOTHING: f32 = -80.0;
/// So long nothing came in, and the console was loud at so many looks (2 s, with pauses).
const QUIET: Duration = Duration::from_secs(3);
const LOUD_LOOKS: u32 = 8;
const NAMED: usize = 4;

/// A track and its channel of the console.
#[derive(Debug, Clone)]
pub struct Line {
    pub track: usize,
    pub called: String,
    /// The channel is not muted and its fader is up. Behind a closed one silence is right.
    pub open: bool,
    /// Levels in dB, on the console and at the input here.
    pub there: f32,
    pub here: f32,
}

#[derive(Debug)]
struct Quiet {
    since: Instant,
    loud: u32,
}

#[derive(Debug, Default)]
pub struct DeadLines {
    quiet: BTreeMap<usize, Quiet>,
    looked: Option<Instant>,
}

impl DeadLines {
    pub fn is_due(&self, now: Instant) -> bool {
        self.looked.is_none_or(|t| now - t >= LOOK)
    }

    /// What to tell. A line that was told stays so until something comes in.
    pub fn look(&mut self, now: Instant, lines: Vec<Line>) -> Option<String> {
        self.looked = Some(now);
        self.quiet.retain(|track, _| {
            let line = lines.iter().find(|l| l.track == *track);
            line.is_some_and(|l| l.here < NOTHING)
        });
        let mut dead = Vec::new();
        for line in lines.into_iter().filter(|l| l.here < NOTHING) {
            let nothing_yet = Quiet {
                since: now,
                loud: 0,
            };
            let quiet = self.quiet.entry(line.track).or_insert(nothing_yet);
            if line.open && line.there > SOUND {
                quiet.loud = quiet.loud.saturating_add(1);
            }
            if quiet.loud >= LOUD_LOOKS && now - quiet.since >= QUIET {
                dead.push(line.called);
            }
        }
        let more = dead.len().saturating_sub(NAMED);
        dead.truncate(NAMED);
        let more = match more {
            0 => String::new(),
            n => format!(" +{n} MORE"),
        };
        (!dead.is_empty()).then(|| {
            let names = dead.join(", ");
            format!("NO SOUND COMES IN: {names}{more}. The console has sound there: check the line")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks every 250 ms for so long; `(open, there, here)` at each.
    fn told(secs: u64, at: impl Fn(u64) -> (bool, f32, f32)) -> Option<u64> {
        let (mut dead, began) = (DeadLines::default(), Instant::now());
        (0..secs * 1000).step_by(250).find(|ms| {
            let (open, there, here) = at(*ms);
            let line = Line {
                track: 2,
                called: "ANNA (CHANNEL 3)".into(),
                open,
                there,
                here,
            };
            dead.look(began + Duration::from_millis(*ms), vec![line])
                .is_some()
        })
    }

    #[test]
    fn only_sound_that_does_not_arrive_is_told() {
        assert_eq!(told(60, |_| (true, -20.0, -120.0)), Some(3000));
        // Speech with pauses: sound for a second, then none for two.
        let speech = |ms| if ms % 3000 < 1000 { -20.0 } else { -60.0 };
        let after = told(60, |ms| (true, speech(ms), -120.0));
        assert!(after.is_some_and(|ms| ms < 6000), "{after:?}");
        assert_eq!(told(60, |_| (true, -20.0, -30.0)), None, "it arrives");
        assert_eq!(
            told(60, |_| (true, -20.0, -75.0)),
            None,
            "very low, but there"
        );
        assert_eq!(told(60, |_| (false, -20.0, -120.0)), None, "muted there");
        assert_eq!(
            told(60, |_| (true, -70.0, -120.0)),
            None,
            "silence there too"
        );
        assert_eq!(
            told(60, |_| (true, f32::NEG_INFINITY, f32::NEG_INFINITY)),
            None
        );
        // It arrives now and then: a gate, not a broken line.
        let gate = |ms| if ms % 2000 < 250 { -50.0 } else { -120.0 };
        assert_eq!(told(60, |ms| (true, -20.0, gate(ms))), None);
    }

    #[test]
    fn it_is_over_when_sound_comes_in() {
        let (mut dead, now) = (DeadLines::default(), Instant::now());
        let lines = |here: f32| -> Vec<Line> {
            let line = |track: usize| Line {
                track,
                called: format!("T{track}"),
                open: true,
                there: -10.0,
                here,
            };
            (1..=6).map(line).collect()
        };
        for i in 0..20 {
            dead.look(now + LOOK * i, lines(-120.0));
        }
        let text = dead.look(now + LOOK * 20, lines(-120.0)).expect("told");
        assert!(text.contains("T1, T2, T3, T4 +2 MORE"), "{text}");
        assert_eq!(dead.look(now + LOOK * 21, lines(-30.0)), None);
        assert_eq!(
            dead.look(now + LOOK * 22, lines(-120.0)),
            None,
            "begins anew"
        );
        assert!(!dead.is_due(now + LOOK * 22) && dead.is_due(now + LOOK * 23));
    }
}

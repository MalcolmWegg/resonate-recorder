//! What was changed at the preamps of the console while a take rolled, for its notes.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::{Duration, Instant};

use rr_control::{ConsoleChannel, ConsoleInput};

use crate::cart::types::TrackDto;

/// A knob that has not moved for so long is where it was meant to be.
const SETTLED: Duration = Duration::from_millis(1500);
/// So many are written. A recalled scene can change hundreds.
const WRITTEN: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Knob {
    Source,
    Gain,
    Trim,
    Phantom,
    Pad,
    Polarity,
}

const KNOBS: [Knob; 6] = [
    Knob::Source,
    Knob::Gain,
    Knob::Trim,
    Knob::Phantom,
    Knob::Pad,
    Knob::Polarity,
];

impl Knob {
    /// `None` = the console does not say.
    fn of(self, input: &ConsoleInput) -> Option<String> {
        let db = |tenths: i64| match tenths % 10 {
            0 => (tenths / 10).to_string(),
            _ => format!("{:.1}", tenths as f64 / 10.0),
        };
        let on = |on: bool| if on { "ON" } else { "OFF" }.to_owned();
        match self {
            Self::Source => input.source.clone(),
            Self::Gain => input.gain.map(db),
            Self::Trim => input.trim.map(db),
            Self::Phantom => input.phantom.map(on),
            Self::Pad => input.pad.map(on),
            Self::Polarity => input.inverted.map(on),
        }
    }

    fn set(self, to: &mut ConsoleInput, from: &ConsoleInput) {
        match self {
            Self::Source => to.source.clone_from(&from.source),
            Self::Gain => to.gain = from.gain,
            Self::Trim => to.trim = from.trim,
            Self::Phantom => to.phantom = from.phantom,
            Self::Pad => to.pad = from.pad,
            Self::Polarity => to.inverted = from.inverted,
        }
    }

    fn line(self, from: &str, to: &str) -> String {
        match self {
            Self::Source => format!("SOURCE {from} > {to}"),
            Self::Gain => format!("GAIN {from} > {to} dB"),
            Self::Trim => format!("TRIM {from} > {to} dB"),
            Self::Phantom => format!("48V {to}"),
            Self::Pad => format!("PAD {to}"),
            Self::Polarity => format!("POLARITY REVERSE {to}"),
        }
    }
}

#[derive(Debug)]
struct Moved {
    channel: usize,
    knob: Knob,
    from: String,
    began: Instant,
    last: Instant,
}

#[derive(Debug)]
struct Rolling {
    since: Instant,
    /// The tracks that are recorded, by channel of the console.
    names: BTreeMap<usize, String>,
    moving: Vec<Moved>,
    lines: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ConsoleLog {
    /// The console's channel (from 1) of each track that has one.
    pub channels: BTreeMap<usize, usize>,
    now: BTreeMap<usize, ConsoleInput>,
    take: Option<Rolling>,
}

impl ConsoleLog {
    /// Another console: it is no change that all is different.
    pub fn forget(&mut self) {
        self.now.clear();
    }

    pub fn see(&mut self, channels: &BTreeMap<usize, ConsoleChannel>, now: Instant) {
        self.settle(now, SETTLED);
        for (n, channel) in channels {
            let known = self.now.entry(*n).or_default();
            if *known == channel.input {
                continue;
            }
            for knob in KNOBS {
                let Some(new) = knob.of(&channel.input) else {
                    continue;
                };
                let old = knob.of(known).filter(|old| *old != new);
                knob.set(known, &channel.input);
                let (Some(from), Some(take)) = (old, &mut self.take) else {
                    continue;
                };
                if !take.names.contains_key(n) {
                    continue;
                }
                let same = |m: &&mut Moved| m.channel == *n && m.knob == knob;
                match take.moving.iter_mut().find(same) {
                    Some(moved) => moved.last = now,
                    None => take.moving.push(Moved {
                        channel: *n,
                        knob,
                        from,
                        began: now,
                        last: now,
                    }),
                }
            }
        }
    }

    /// Write down the knobs that have come to rest.
    fn settle(&mut self, now: Instant, after: Duration) {
        let Some(take) = &mut self.take else {
            return;
        };
        let moving = std::mem::take(&mut take.moving);
        let (rests, moving) = moving.into_iter().partition(|m| now - m.last >= after);
        take.moving = moving;
        let rests: Vec<Moved> = rests;
        for m in rests {
            let to = self.now.get(&m.channel).and_then(|input| m.knob.of(input));
            let (Some(to), Some(name)) = (to, take.names.get(&m.channel)) else {
                continue;
            };
            if to != m.from {
                let secs = (m.began - take.since).as_secs();
                let (what, at) = (m.knob.line(&m.from, &to), secs % 60);
                take.lines
                    .push(format!("{name} {what} AT {}:{at:02}", secs / 60));
            }
        }
    }

    pub fn begin(&mut self, tracks: &[TrackDto], now: Instant) {
        let recorded = tracks.iter().enumerate().filter(|(_, t)| t.armed);
        let name = |(i, t): (usize, &TrackDto)| Some((*self.channels.get(&i)?, t.name.clone()));
        self.take = Some(Rolling {
            since: now,
            names: recorded.filter_map(name).collect(),
            moving: Vec::new(),
            lines: Vec::new(),
        });
    }

    /// For the notes of the take.
    pub fn end(&mut self, now: Instant) -> Option<String> {
        self.settle(now, Duration::ZERO);
        let lines = self.take.take()?.lines;
        if lines.is_empty() {
            return None;
        }
        let written = lines.len().min(WRITTEN);
        let mut text = format!("CONSOLE: {}", lines[..written].join(", "));
        if lines.len() > written {
            let _ = write!(text, " +{} MORE", lines.len() - written);
        }
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::seed::build_default_tracks;

    struct Desk {
        log: ConsoleLog,
        channels: BTreeMap<usize, ConsoleChannel>,
        began: Instant,
    }

    impl Desk {
        fn new() -> Self {
            let log = ConsoleLog {
                channels: BTreeMap::from([(2, 3), (3, 4)]),
                ..ConsoleLog::default()
            };
            let input = ConsoleInput {
                source: Some("SL 03".into()),
                gain: Some(300),
                phantom: Some(false),
                ..ConsoleInput::default()
            };
            let channel = ConsoleChannel {
                input,
                ..ConsoleChannel::default()
            };
            let channels = (1..=5).map(|n| (n, channel.clone())).collect();
            Self {
                log,
                channels,
                began: Instant::now(),
            }
        }

        fn at(&mut self, secs: f32, n: usize, change: impl Fn(&mut ConsoleInput)) {
            if let Some(c) = self.channels.get_mut(&n) {
                change(&mut c.input);
            }
            let now = self.began + Duration::from_secs_f32(secs);
            self.log.see(&self.channels, now);
        }

        fn roll(&mut self) {
            let mut tracks = build_default_tracks(16);
            tracks[2].name = "ANNA".into();
            tracks[3].armed = false;
            tracks[2].armed = true;
            self.log.begin(&tracks, self.began);
        }

        fn end(&mut self, secs: f32) -> Option<String> {
            self.log.end(self.began + Duration::from_secs_f32(secs))
        }
    }

    #[test]
    fn a_turned_knob_is_one_line_with_the_time_it_began() {
        let mut d = Desk::new();
        d.at(0.0, 3, |_| {});
        d.roll();
        for i in 1..=6 {
            d.at(83.0 + 0.1 * i as f32, 3, |c| c.gain = Some(300 + i * 11));
        }
        d.at(90.0, 3, |c| c.phantom = Some(true));
        // Up and down again, and a track that is not recorded.
        d.at(95.0, 3, |c| c.gain = Some(400));
        d.at(95.5, 3, |c| c.gain = Some(366));
        d.at(96.0, 4, |c| c.gain = Some(0));
        // Just before STOP.
        d.at(99.9, 3, |c| c.source = Some("SL 07".into()));
        assert_eq!(
            d.end(100.0).as_deref(),
            Some(
                "CONSOLE: ANNA GAIN 30 > 36.6 dB AT 1:23, ANNA 48V ON AT 1:30, \
                 ANNA SOURCE SL 03 > SL 07 AT 1:39"
            )
        );
        assert_eq!(d.end(101.0), None, "told once");
    }

    #[test]
    fn what_was_so_before_or_is_not_known_is_no_change() {
        let mut d = Desk::new();
        d.roll();
        d.at(1.0, 3, |_| {});
        assert_eq!(d.end(2.0), None, "the console was only now heard");
        d.at(3.0, 3, |c| c.gain = Some(100));
        d.roll();
        assert_eq!(d.end(4.0), None, "between takes");
        d.roll();
        // Gone for a moment, and changed meanwhile.
        d.at(5.0, 3, |c| c.gain = None);
        d.at(6.0, 3, |c| c.gain = Some(200));
        assert!(d.end(7.0).is_some_and(|t| t.contains("GAIN 10 > 20 dB")));
        d.roll();
        d.log.forget();
        d.at(8.0, 3, |c| c.gain = Some(50));
        assert_eq!(d.end(9.0), None, "another console");
    }

    #[test]
    fn a_recalled_scene_does_not_fill_the_notes() {
        let mut d = Desk::new();
        d.log.channels = (2..14).map(|i| (i, i + 1)).collect();
        for n in 1..=14 {
            let channel = d.channels[&1].clone();
            d.channels.insert(n, channel);
        }
        d.at(0.0, 1, |_| {});
        let mut tracks = build_default_tracks(16);
        tracks.iter_mut().for_each(|t| t.armed = true);
        d.log.begin(&tracks, d.began);
        for c in d.channels.values_mut() {
            c.input.gain = Some(100);
        }
        d.at(1.0, 1, |_| {});
        let text = d.end(2.0).expect("told");
        assert!(
            text.contains(" MORE") && text.matches("GAIN").count() == WRITTEN,
            "{text}"
        );
    }
}

//! Listens to a recorded take for what a mixer wants to know before the set is struck: clips,
//! dropouts, rumble, hum and a microphone with reversed polarity. It can be fed while the take
//! still grows.

use crate::clip_scan::ClipScan;
use crate::drop_watch::{DropWatch, Fall};
use crate::low_watch::{HumWatch, RumbleWatch};
use crate::polarity::Polarity;

/// Rumble or hum that comes back within this time is the same rumble.
const JOIN_SECS: u64 = 9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trouble {
    /// Peak, linear.
    Clip(f32),
    Dropout,
    /// The track fell silent and did not come back.
    Lost,
    /// Level in dBFS.
    Rumble(f32),
    /// Mains frequency and level in dBFS.
    Hum(f32, f32),
    /// Reversed against this other track.
    Reversed(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    pub track: usize,
    /// First and last frame.
    pub start: u64,
    pub end: u64,
    pub what: Trouble,
}

#[derive(Debug)]
struct Track {
    drops: DropWatch,
    rumble: RumbleWatch,
    hum: HumWatch,
    /// Places in `found` that still go on.
    rumbling: Option<usize>,
    humming: Option<usize>,
}

#[derive(Debug)]
pub struct TakeCheck {
    rate: u32,
    at: u64,
    tracks: Vec<Track>,
    clips: ClipScan,
    polarity: Polarity,
    found: Vec<Found>,
    keep: usize,
    more: usize,
}

impl TakeCheck {
    /// `clip` is linear. At most `keep` places of each sort are kept, and all are counted.
    pub fn new(channels: usize, sample_rate: u32, clip: f32, keep: usize) -> Self {
        let track = |_| Track {
            drops: DropWatch::new(sample_rate),
            rumble: RumbleWatch::new(sample_rate),
            hum: HumWatch::new(sample_rate),
            rumbling: None,
            humming: None,
        };
        Self {
            rate: sample_rate.max(1),
            at: 0,
            tracks: (0..channels).map(track).collect(),
            clips: ClipScan::new(channels, sample_rate, clip, keep),
            polarity: Polarity::new(channels, sample_rate),
            found: Vec::new(),
            keep,
            more: 0,
        }
    }

    pub fn frames(&self) -> u64 {
        self.at
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        self.clips.push(interleaved);
        let second = u64::from(self.rate);
        for frame in interleaved.chunks_exact(self.tracks.len().max(1)) {
            self.at += 1;
            let part = (self.at % second) as f64 / second as f64;
            let window = (std::f64::consts::PI * part).sin().powi(2);
            for (track, s) in frame.iter().enumerate() {
                self.sample(track, *s, window);
            }
            self.polarity.push(frame);
        }
    }

    fn sample(&mut self, track: usize, s: f32, window: f64) {
        let t = &mut self.tracks[track];
        let fall = t.drops.push(s);
        let rumble = t.rumble.push(s);
        let hum = t.hum.push(s, window);
        if let Some(fall) = fall {
            self.fell(track, fall);
        }
        let second = u64::from(self.rate);
        if let Some((true, db)) = rumble {
            let open = self.tracks[track].rumbling;
            let at = self.go_on(track, open, second, Trouble::Rumble(db));
            self.tracks[track].rumbling = at;
        }
        if let Some(Some((hz, db, secs))) = hum {
            let open = self.tracks[track].humming;
            let long = second * u64::from(secs);
            let at = self.go_on(track, open, long, Trouble::Hum(hz, db));
            self.tracks[track].humming = at;
        }
    }

    /// Make `open` longer, or begin a new one that has been there for `since` frames.
    fn go_on(
        &mut self,
        track: usize,
        open: Option<usize>,
        since: u64,
        what: Trouble,
    ) -> Option<usize> {
        let (at, join) = (self.at, JOIN_SECS * u64::from(self.rate) + since);
        if let Some(f) = open.and_then(|i| self.found.get_mut(i)) {
            if at - f.end <= join {
                f.end = at;
                f.what = louder(f.what, what);
                return open;
            }
        }
        self.add(Found {
            track,
            start: at.saturating_sub(since),
            end: at,
            what,
        })
    }

    fn fell(&mut self, track: usize, fall: Fall) {
        let (start, end, what) = match fall {
            Fall::Dropout(from, back) => (from, back, Trouble::Dropout),
            Fall::Lost(from) => (from, self.at, Trouble::Lost),
        };
        self.add(Found {
            track,
            start,
            end,
            what,
        });
    }

    fn add(&mut self, f: Found) -> Option<usize> {
        let same = |g: &&Found| std::mem::discriminant(&g.what) == std::mem::discriminant(&f.what);
        if self.found.iter().filter(same).count() >= self.keep {
            self.more += 1;
            return None;
        }
        self.found.push(f);
        Some(self.found.len() - 1)
    }

    /// What was found up to now, in the order it happened, and how many more there were.
    pub fn found(&self) -> (Vec<Found>, usize) {
        let (clips, count) = self.clips.so_far();
        let mut all = self.found.clone();
        let more = self.more + count - clips.len();
        all.extend(clips.iter().map(|c| Found {
            track: c.track,
            start: c.start,
            end: c.end,
            what: Trouble::Clip(c.peak),
        }));
        all.extend(self.polarity.reversed().into_iter().map(|(a, b)| Found {
            track: b,
            start: 0,
            end: self.at,
            what: Trouble::Reversed(a),
        }));
        all.sort_by_key(|f| (f.start, f.track));
        (all, more)
    }

    /// Loudest sample of each track, linear.
    pub fn peaks(&self) -> &[f32] {
        self.clips.peaks()
    }

    /// The take has ended here.
    pub fn end(&mut self) {
        for track in 0..self.tracks.len() {
            if let Some(fall) = self.tracks[track].drops.finish() {
                self.fell(track, fall);
            }
        }
    }
}

fn louder(a: Trouble, b: Trouble) -> Trouble {
    match (a, b) {
        (Trouble::Rumble(x), Trouble::Rumble(y)) => Trouble::Rumble(x.max(y)),
        (Trouble::Hum(hz, x), Trouble::Hum(_, y)) => Trouble::Hum(hz, x.max(y)),
        _ => a,
    }
}

#[cfg(test)]
#[path = "take_check_tests.rs"]
mod tests;

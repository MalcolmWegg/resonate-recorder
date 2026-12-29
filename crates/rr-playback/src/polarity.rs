//! Finds a microphone whose polarity is reversed against the others: the same voice on two
//! tracks, with plus and minus the wrong way round. Which of the two it is nobody can tell.
//!
//! Two microphones at different distances cancel some frequencies whatever is done, so that is
//! not reported. Only when the best match of the two, at whatever delay, is upside down.

use std::collections::BTreeMap;

const RATE: u32 = 8000;
/// Four metres of difference in the way.
const LAGS: usize = 96;
/// Below this a track has no voice worth comparing.
const LOUD_DB: f32 = -50.0;
/// Seconds in which the two really had the same voice.
const ENOUGH: u32 = 10;
const ALIKE: f32 = 0.25;
const CLEARLY: f32 = 1.4;

#[derive(Debug, Clone)]
struct Pair {
    secs: u32,
    sum: Vec<f32>,
}

#[derive(Debug)]
pub struct Polarity {
    step: u32,
    n: u32,
    sum: Vec<f32>,
    before: Vec<f32>,
    tracks: Vec<Vec<f32>>,
    pairs: BTreeMap<(usize, usize), Pair>,
}

impl Polarity {
    pub fn new(channels: usize, sample_rate: u32) -> Self {
        Self {
            step: (sample_rate / RATE).max(1),
            n: 0,
            sum: vec![0.0; channels],
            before: vec![0.0; channels],
            tracks: vec![Vec::with_capacity(RATE as usize * 2); channels],
            pairs: BTreeMap::new(),
        }
    }

    pub fn push(&mut self, frame: &[f32]) {
        for (sum, s) in self.sum.iter_mut().zip(frame) {
            *sum += s;
        }
        self.n += 1;
        if self.n < self.step {
            return;
        }
        self.n = 0;
        for (i, sum) in self.sum.iter_mut().enumerate() {
            let x = std::mem::take(sum) / self.step as f32;
            // The difference: a voice has most of its power low down, where every delay fits.
            self.tracks[i].push(x - self.before[i]);
            self.before[i] = x;
        }
        if self
            .tracks
            .first()
            .is_some_and(|t| t.len() >= RATE as usize)
        {
            self.second();
            self.tracks.iter_mut().for_each(Vec::clear);
        }
    }

    fn second(&mut self) {
        let power = |t: &Vec<f32>| t.iter().map(|x| x * x).sum::<f32>();
        let powers: Vec<f32> = self.tracks.iter().map(power).collect();
        let enough = 10f32.powf(LOUD_DB / 10.0) * RATE as f32 * 0.25;
        let Some(first) = (0..powers.len()).max_by(|a, b| powers[*a].total_cmp(&powers[*b])) else {
            return;
        };
        for other in 0..powers.len() {
            if other == first || powers[first] < enough || powers[other] < enough {
                continue;
            }
            let scale = (powers[first] * powers[other]).sqrt();
            let (low, high) = (first.min(other), first.max(other));
            let curve = curve(&self.tracks[low], &self.tracks[high], scale);
            if curve.iter().all(|r| r.abs() < ALIKE) {
                continue;
            }
            let pair = self.pairs.entry((low, high)).or_insert_with(|| Pair {
                secs: 0,
                sum: vec![0.0; curve.len()],
            });
            pair.secs += 1;
            for (sum, r) in pair.sum.iter_mut().zip(&curve) {
                *sum += r;
            }
        }
    }

    /// Pairs that are the wrong way round to each other.
    pub fn reversed(&self) -> Vec<(usize, usize)> {
        let wrong = |p: &Pair| {
            let up = p.sum.iter().copied().fold(0.0, f32::max);
            let down = -p.sum.iter().copied().fold(0.0, f32::min);
            p.secs >= ENOUGH && down > up * CLEARLY && down / p.secs as f32 > ALIKE * 0.6
        };
        let all = self.pairs.iter().filter(|(_, p)| wrong(p));
        all.map(|(k, _)| *k).collect()
    }
}

/// How alike `a` and `b` are at every delay between -[`LAGS`] and [`LAGS`].
fn curve(a: &[f32], b: &[f32], scale: f32) -> Vec<f32> {
    let Some(middle) = b.get(LAGS..b.len().saturating_sub(LAGS)) else {
        return Vec::new();
    };
    a.windows(middle.len())
        .map(|w| w.iter().zip(middle).map(|(x, y)| x * y).sum::<f32>() / scale)
        .collect()
}

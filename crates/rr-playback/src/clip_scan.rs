//! Finds the places where a recorded track reached full scale.

/// Clips on one track closer together than this are one place to listen to.
const JOIN_SECS: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    pub track: usize,
    /// First frame at or above the threshold.
    pub start: u64,
    /// Last frame at or above it.
    pub end: u64,
    /// Loudest sample, linear. Above 1.0 only in 32-bit float.
    pub peak: f32,
}

/// Fed with the interleaved samples of a take, from the first to the last.
#[derive(Debug)]
pub struct ClipScan {
    channels: usize,
    threshold: f32,
    join: u64,
    at: u64,
    peaks: Vec<f32>,
    open: Vec<Option<Clip>>,
    clips: Vec<Clip>,
    keep: usize,
    found: usize,
}

impl ClipScan {
    /// `threshold` is linear. At most `keep` clips are kept, and all are counted.
    pub fn new(channels: usize, sample_rate: u32, threshold: f32, keep: usize) -> Self {
        let channels = channels.max(1);
        Self {
            channels,
            threshold,
            join: (f64::from(sample_rate) * JOIN_SECS) as u64,
            at: 0,
            peaks: vec![0.0; channels],
            open: vec![None; channels],
            clips: Vec::new(),
            keep,
            found: 0,
        }
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.channels) {
            for (track, s) in frame.iter().enumerate() {
                let a = s.abs();
                if a > self.peaks[track] {
                    self.peaks[track] = a;
                }
                if a >= self.threshold {
                    self.hit(track, a);
                }
            }
            self.at += 1;
        }
    }

    fn hit(&mut self, track: usize, a: f32) {
        let at = self.at;
        if let Some(c) = &mut self.open[track] {
            if at - c.end <= self.join {
                c.end = at;
                c.peak = c.peak.max(a);
                return;
            }
        }
        let new = Clip {
            track,
            start: at,
            end: at,
            peak: a,
        };
        if let Some(done) = self.open[track].replace(new) {
            self.close(done);
        }
    }

    fn close(&mut self, clip: Clip) {
        self.found += 1;
        if self.clips.len() < self.keep {
            self.clips.push(clip);
        }
    }

    /// The clips up to now and how many there were, also those that still go on.
    pub fn so_far(&self) -> (Vec<Clip>, usize) {
        let open: Vec<Clip> = self.open.iter().flatten().copied().collect();
        let found = self.found + open.len();
        let mut clips = self.clips.clone();
        clips.extend(open.into_iter().take(self.keep - self.clips.len()));
        clips.sort_by_key(|c| (c.start, c.track));
        (clips, found)
    }

    /// Loudest sample of each track, linear.
    pub fn peaks(&self) -> &[f32] {
        &self.peaks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(blocks: &[&[f32]], channels: usize, keep: usize) -> (Vec<Clip>, usize, Vec<f32>) {
        let mut s = ClipScan::new(channels, 1000, 0.95, keep);
        blocks.iter().for_each(|b| s.push(b));
        let (clips, found) = s.so_far();
        (clips, found, s.peaks().to_vec())
    }

    #[test]
    fn a_clip_has_its_track_its_place_and_its_peak() {
        let mut take = vec![0.1; 2 * 2000];
        for f in 500..510 {
            take[f * 2 + 1] = if f % 2 == 0 { -0.99 } else { 0.96 };
        }
        let (clips, found, peaks) = scan(&[&take[..1001 * 2 - 2], &take[1000 * 2..]], 2, 9);
        assert_eq!((clips.len(), found), (1, 1));
        assert_eq!(
            (clips[0].track, clips[0].start, clips[0].end),
            (1, 500, 509)
        );
        assert_eq!((clips[0].peak, peaks), (0.99, vec![0.1, 0.99]));
    }

    #[test]
    fn one_clip_goes_on_over_two_blocks() {
        let (clips, found, _) = scan(&[&[0.0, 1.0], &[1.0, 0.0]], 1, 9);
        assert_eq!((clips[0].start, clips[0].end, found), (1, 2, 1));
    }

    #[test]
    fn a_loud_word_is_one_clip_and_the_next_shout_another() {
        let mut take = vec![0.0; 3000];
        for f in [100, 200, 300, 2000] {
            take[f] = 1.5;
        }
        let (clips, ..) = scan(&[&take], 1, 9);
        let places: Vec<_> = clips.iter().map(|c| (c.start, c.end)).collect();
        assert_eq!(places, [(100, 300), (2000, 2000)]);
        assert_eq!(clips[0].peak, 1.5, "32-bit float goes over full scale");
    }

    #[test]
    fn a_ruined_take_is_counted_in_full_and_kept_in_part() {
        let mut take = vec![0.0; 20_000];
        (0..20_000).step_by(1000).for_each(|f| take[f] = 1.0);
        let (clips, found, _) = scan(&[&take], 1, 5);
        assert_eq!((clips.len(), found), (5, 20));
    }

    #[test]
    fn a_take_below_the_threshold_has_none() {
        assert_eq!(scan(&[&[0.94, -0.94]], 1, 9).1, 0);
        assert_eq!(scan(&[], 1, 9), (vec![], 0, vec![0.0]));
    }
}

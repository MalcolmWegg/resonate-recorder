//! Reading the take while it is written.

use super::{FoundDto, ReportDto};
use rr_bwf::{BwfError, BwfMetadata, BwfReader};
use rr_core::CLIP_THRESHOLD_DBFS;
use rr_playback::{Found, TakeCheck, Trouble};
use rr_timecode::{FrameRate, Timecode};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Of each sort. All are counted.
pub(super) const SHOWN: usize = 100;

pub(super) const BLOCK: usize = 16_384;

/// Not held at 0 dBFS as on the meters: 32-bit float keeps what is above it.
pub(super) fn dbfs(linear: f32) -> f32 {
    // To a tenth, and never "-0.0".
    (200.0 * linear.max(1e-5).log10()).round() / 10.0 + 0.0
}

/// Timecode of the first frame, in samples, and its rate.
pub(super) fn clock(meta: &BwfMetadata) -> Option<(u64, FrameRate)> {
    let (b, x) = meta.bext.as_ref().zip(meta.ixml.as_ref())?;
    let drop = x.speed.timecode_flag.as_deref() == Some("DF");
    let rate = FrameRate::parse(&x.speed.timecode_rate, drop).ok()?;
    Some((b.time_reference, rate))
}

pub(super) struct Reader {
    pub(super) path: PathBuf,
    pub(super) check: TakeCheck,
    pub(super) names: Vec<String>,
    /// Tracks without a microphone on them.
    pub(super) skip: Vec<usize>,
    pub(super) rate: u32,
    pub(super) clock: Option<(u64, FrameRate)>,
}

impl Reader {
    /// `None` = there is nothing in the file yet.
    pub(super) fn open(path: &Path, no_mic: &BTreeSet<String>) -> Result<Option<Self>, BwfError> {
        let meta = BwfReader::open_unfinished(path)?.metadata().clone();
        let (rate, channels) = (meta.format.sample_rate, usize::from(meta.format.channels));
        if rate == 0 || channels == 0 {
            return Ok(None);
        }
        let ixml = meta.ixml.as_ref();
        let name = |i: usize| {
            let at = |t: &&rr_bwf::TrackInfo| usize::from(t.interleave_index) == i + 1;
            let found = ixml.and_then(|x| x.tracks.iter().find(at));
            found.map_or_else(|| format!("CH {}", i + 1), |t| t.name.clone())
        };
        let names: Vec<String> = (0..channels).map(name).collect();
        let limit = 10f32.powf(CLIP_THRESHOLD_DBFS / 20.0);
        Ok(Some(Self {
            path: path.to_path_buf(),
            check: TakeCheck::new(channels, rate, limit, SHOWN),
            skip: (0..channels)
                .filter(|i| no_mic.contains(&names[*i]))
                .collect(),
            names,
            rate,
            clock: clock(&meta),
        }))
    }

    /// Everything the file has by now. Its header tells how much that is. False = stopped.
    pub(super) fn catch_up(&mut self, go_on: &mut dyn FnMut() -> bool) -> Result<bool, BwfError> {
        let mut file = BwfReader::open_unfinished(&self.path)?;
        // The recorder writes the start of a take a moment after it has made the file.
        self.clock = clock(file.metadata());
        file.seek_frame(self.check.frames())?;
        let channels = self.names.len();
        let mut block = Vec::new();
        loop {
            if !go_on() {
                return Ok(false);
            }
            block.clear();
            if file.read_frames_f32(BLOCK, &mut block)? == 0 {
                return Ok(true);
            }
            for skip in &self.skip {
                block
                    .iter_mut()
                    .skip(*skip)
                    .step_by(channels)
                    .for_each(|s| *s = 0.0);
            }
            self.check.push(&block);
        }
    }

    fn secs(&self, frames: u64) -> f64 {
        frames as f64 / f64::from(self.rate)
    }

    fn dto(&self, f: &Found) -> FoundDto {
        let (kind, detail) = match f.what {
            Trouble::Clip(peak) => ("CLIP", format!("{:+.1} dBFS", dbfs(peak))),
            Trouble::Dropout => {
                let ms = self.secs(f.end - f.start) * 1000.0;
                ("DROPOUT", format!("{ms:.0} ms"))
            }
            Trouble::Lost => ("LOST", "silent from here on".into()),
            Trouble::Rumble(db) => ("RUMBLE", format!("{db:.0} dBFS")),
            Trouble::Hum(hz, db) => ("HUM", format!("{hz:.0} Hz mains, {db:.0} dBFS")),
            Trouble::Reversed(other) => ("REVERSED", format!("against {}", self.names[other])),
        };
        let tc = self.clock.and_then(|(from, rate)| {
            let at = Timecode::from_time_reference(from + f.start, rate, self.rate).ok()?;
            Some(at.format(rate))
        });
        FoundDto {
            track: f.track,
            name: self.names[f.track].clone(),
            kind,
            detail,
            sec: self.secs(f.start),
            length_secs: self.secs(f.end.saturating_sub(f.start)),
            tc: tc.unwrap_or_default(),
        }
    }

    pub(super) fn report(&self, take_id: &str) -> ReportDto {
        let (found, more) = self.check.found();
        let peaks = self.check.peaks().iter().enumerate();
        let loudest = peaks
            .filter(|(i, _)| !self.skip.contains(i))
            .max_by(|a, b| a.1.total_cmp(b.1));
        ReportDto {
            take_id: take_id.to_owned(),
            done: false,
            failed: None,
            read_secs: self.secs(self.check.frames()),
            found: found.iter().map(|f| self.dto(f)).collect(),
            more,
            loudest: loudest.map_or_else(String::new, |(i, p)| {
                format!("{} {:+.1} dBFS", self.names[i], dbfs(*p))
            }),
        }
    }
}

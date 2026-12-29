//! Where the pieces of the tape lie in the day, and which track is which.

use super::file::MAX_GAP_FILL_SECS;
use super::input_tracks;
use crate::cart::types::FullStateDto;
use crate::takes::always_record_bridge::list_ar_segments_sorted;
use crate::timecode::tc_clock::{parse_frame_rate, tc_day_samples};
use rr_bwf::{BwfReader, TrackInfo};
use std::path::{Path, PathBuf};

pub(super) struct Segment {
    pub(super) path: PathBuf,
    /// When it was opened (Unix seconds, from its name `AR_<time>.WAV`).
    pub(super) opened: u64,
    pub(super) start: u64,
    pub(super) frames: u64,
    pub(super) channels: u16,
    pub(super) sample_rate: u32,
    pub(super) tracks: Vec<TrackInfo>,
}

pub(super) fn ar_dir(target: &str) -> PathBuf {
    PathBuf::from(target.trim()).join("_AlwaysRecord")
}

pub(super) fn load_segments(dir: &Path) -> Vec<Segment> {
    list_ar_segments_sorted(dir)
        .into_iter()
        .filter_map(|(path, _)| {
            // Not the strict reader: the newest segment is still open, and one that was cut off
            // by a restart has sound behind the end its header knows of.
            let reader = BwfReader::open_unfinished(&path).ok()?;
            let meta = reader.metadata();
            let channels = meta.format.channels.max(1);
            let named = meta.ixml.as_ref().map(|x| x.tracks.clone());
            let name = path.file_name()?.to_string_lossy();
            let opened = name.split(['_', '.']).nth(1).and_then(|t| t.parse().ok());
            Some(Segment {
                opened: opened.unwrap_or(0),
                start: meta.bext.as_ref().map(|b| b.time_reference).unwrap_or(0),
                frames: meta.frame_count,
                channels,
                sample_rate: meta.format.sample_rate.max(1),
                tracks: named
                    .filter(|t| t.len() == usize::from(channels))
                    .unwrap_or_else(|| input_tracks(channels)),
                path,
            })
        })
        .filter(|s| s.frames > 0)
        .collect()
}

/// Where a segment lies on a line that does not jump at midnight. 0 is the midnight before the
/// newest segment of the stretch began; earlier days are negative.
pub(super) struct Placed<'a> {
    pub(super) seg: &'a Segment,
    pub(super) at: i64,
}

/// How many tracks before this one have the same name.
pub(super) fn twin(tracks: &[TrackInfo], i: usize) -> usize {
    tracks[..i]
        .iter()
        .filter(|t| t.name == tracks[i].name)
        .count()
}

/// Channel of `seg` that holds track `i` of `tracks` (tracks are told apart by name).
pub(super) fn channel_of(seg: &Segment, tracks: &[TrackInfo], i: usize) -> Option<usize> {
    (0..seg.tracks.len())
        .filter(|&c| seg.tracks[c].name == tracks[i].name)
        .nth(twin(tracks, i))
}

/// Every track that was on the tape in this window, those of the newest segment first. The tape
/// starts a new segment whenever a track is armed or let go; neither may cost a rescue anything.
pub(super) fn tracks_in(run: &[Placed<'_>], (req_in, req_out): (i64, i64)) -> Vec<TrackInfo> {
    let mut all: Vec<TrackInfo> = Vec::new();
    for p in run
        .iter()
        .rev()
        .filter(|p| p.at < req_out && p.end() > req_in)
    {
        for c in 0..p.seg.tracks.len() {
            let known = all
                .iter()
                .filter(|t| t.name == p.seg.tracks[c].name)
                .count();
            if known <= twin(&p.seg.tracks, c) {
                all.push(p.seg.tracks[c].clone());
            }
        }
    }
    for (n, t) in (1u16..).zip(all.iter_mut()) {
        t.channel_index = n;
        t.interleave_index = n;
    }
    all
}

/// Samples in a timecode day of this project, signed for positions before midnight.
pub(super) fn day_of(state: &FullStateDto, sample_rate: u32) -> i64 {
    tc_day_samples(parse_frame_rate(&state.fps), sample_rate) as i64
}

/// Split the tape into unbroken stretches, newest first. A stretch ends where the tape stood
/// still for more than `MAX_GAP_FILL_SECS`, where the clock was set, or where the sample rate
/// changed. The same timecode comes round every day, so a segment's timecode alone never says
/// that it belongs to today.
pub(super) fn stretches<'a>(segs: &'a [Segment], state: &FullStateDto) -> Vec<Vec<Placed<'a>>> {
    let mut out: Vec<Vec<Placed<'a>>> = Vec::new();
    for seg in segs.iter().rev() {
        let day = day_of(state, seg.sample_rate);
        let limit = (MAX_GAP_FILL_SECS * u64::from(seg.sample_rate)) as i64;
        let joined = out.last().and_then(|run| run.last()).and_then(|next| {
            let same = next.seg.sample_rate == seg.sample_rate;
            let ahead =
                (next.seg.start as i64 - seg.start as i64 - seg.frames as i64).rem_euclid(day);
            // The short way round the clock; negative = the two overlap a little.
            let gap = if ahead > day / 2 { ahead - day } else { ahead };
            let overlap = -i64::from(seg.sample_rate);
            (same && gap >= overlap && gap <= limit).then(|| next.at - gap - seg.frames as i64)
        });
        match (joined, out.last_mut()) {
            (Some(at), Some(run)) => run.push(Placed { seg, at }),
            _ => out.push(vec![Placed {
                seg,
                at: seg.start as i64,
            }]),
        }
    }
    for run in &mut out {
        run.reverse();
    }
    out
}

impl Placed<'_> {
    pub(super) fn end(&self) -> i64 {
        self.at.saturating_add(self.seg.frames as i64)
    }

    /// Unix seconds when the sound at `pos` was recorded.
    pub(super) fn heard_at(&self, pos: i64) -> f64 {
        self.seg.opened as f64 + (pos - self.at) as f64 / f64::from(self.seg.sample_rate)
    }
}

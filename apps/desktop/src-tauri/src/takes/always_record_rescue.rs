//! Missed-take rescue from `_AlwaysRecord/` BWF segments (positioned by BEXT `time_reference`)
//! or, when Always-Record holds nothing, from the live RAM ring.
//!
//! Rules: audio is streamed to disk (never a whole window in RAM); gaps between segments are
//! filled with silence so sync is kept; the rescued file carries the exact TimeReference of its
//! first sample; and when no audio exists the rescue FAILS — nothing is invented.

mod placing;
use placing::{ar_dir, channel_of, day_of, load_segments, stretches, tracks_in, Placed, Segment};

mod file;
use file::{say_if_short, Heard, RescueFile};

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rr_bwf::{BwfReader, TrackFunction, TrackInfo};

use crate::cart::types::{FullStateDto, TakeDto};
use crate::timecode::tc_clock::{parse_frame_rate, tc_day_samples};

/// Frames read per block while streaming a rescue to disk.
const COPY_BLOCK_FRAMES: u64 = 48_000;
/// With live input running, Always-Record audio ending further back than this is stale
/// (writer paused or stopped), so "last N seconds" comes from the live ring instead.
const AR_STALE_SECS: u64 = 5;

/// Parse `HH:MM:SS:FF` (or `HH:MM:SS;FF`) into samples since midnight for the project
/// frame-rate label (exact NTSC / drop-frame math via `rr-timecode`).
pub fn parse_tc_to_samples(tc: &str, sample_rate: u32, fps: &str) -> Result<u64, String> {
    crate::timecode::tc_clock::tc_str_to_samples(tc, fps, sample_rate)
}

/// Tail of the live RAM ring, used when Always-Record holds no audio.
pub struct RamTail<'a> {
    pub samples: &'a [f32],
    pub channels: usize,
    pub sample_rate: u32,
    /// TimeReference of the sample just past the end of `samples`.
    pub end_time_reference: u64,
}

/// iXML track list for raw hardware-input captures: `IN 1` .. `IN n` (no invented roles).
pub fn input_tracks(channels: u16) -> Vec<TrackInfo> {
    (1..=channels)
        .map(|c| TrackInfo {
            channel_index: c,
            interleave_index: c,
            name: format!("IN {c}"),
            function: TrackFunction::Iso,
        })
        .collect()
}

/// Stream `[req_in, req_out)` of one stretch into a new rescue file.
fn rescue_window(
    run: &[Placed<'_>],
    (req_in, req_out): (i64, i64),
    state: &FullStateDto,
    primary_dir: &Path,
    suffix: &str,
    note: &str,
) -> Result<Option<TakeDto>, String> {
    let mut out: Option<RescueFile> = None;
    let mut cursor = req_in;
    let tracks = tracks_in(run, (req_in, req_out));
    for placed in run {
        let from = cursor.max(placed.at);
        let to = req_out.min(placed.end());
        if to <= from {
            continue;
        }
        // The newest segment is still being written, so it must be opened as such.
        let Ok(mut reader) = BwfReader::open_unfinished(&placed.seg.path) else {
            continue;
        };
        if reader.seek_frame((from - placed.at) as u64).is_err() {
            continue;
        }
        if let Some(file) = out.as_mut() {
            file.write_silence((from - cursor) as u64)?;
        } else {
            let day = day_of(state, placed.seg.sample_rate);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            out = Some(RescueFile::create(
                state,
                primary_dir,
                suffix,
                tracks.clone(),
                &Heard {
                    sample_rate: placed.seg.sample_rate,
                    time_reference: from.rem_euclid(day) as u64,
                    ago_secs: now - placed.heard_at(from),
                },
                note,
            )?);
        }
        let Some(file) = out.as_mut() else {
            continue;
        };
        let channels = usize::from(placed.seg.channels);
        let map: Vec<Option<usize>> = (0..tracks.len())
            .map(|i| channel_of(placed.seg, &tracks, i))
            .collect();
        let mut pos = from;
        let mut buf: Vec<f32> = Vec::new();
        let mut laid: Vec<f32> = Vec::new();
        while pos < to {
            let want = (to - pos).min(COPY_BLOCK_FRAMES as i64) as usize;
            buf.clear();
            if reader.read_frames_f32(want, &mut buf).is_err() || buf.is_empty() {
                break;
            }
            laid.clear();
            for frame in buf.chunks_exact(channels) {
                laid.extend(map.iter().map(|c| c.map_or(0.0, |c| frame[c])));
            }
            file.write(&laid)?;
            pos += (buf.len() / channels) as i64;
        }
        cursor = pos;
    }
    match out {
        Some(file) => file.finish(state, note.to_owned()).map(Some),
        None => Ok(None),
    }
}

/// Recover an exact `[tc_in, tc_out]` window from `_AlwaysRecord/` into the active Roll.
/// If the tape holds that timecode more than once (another day), the latest one is taken. TC OUT
/// may lie past midnight.
pub fn rescue_timecode_range_to_roll(
    ar_target_dir: &str,
    tc_in: &str,
    tc_out: &str,
    state: &FullStateDto,
    primary_dir: &Path,
) -> Result<TakeDto, String> {
    let dir = ar_dir(ar_target_dir);
    let segs = load_segments(&dir);
    if segs.is_empty() {
        return Err(format!("No Always-Record audio found in {}", dir.display()));
    }
    let note = format!("RESCUED TC {} → {}", tc_in.trim(), tc_out.trim());
    let runs = stretches(&segs, state);
    // Newest first. An older find only wins if it is from the same day and holds more of it.
    let mut best: Option<Found> = None;
    for run in &runs {
        let (Some(first), Some(last)) = (run.first(), run.last()) else {
            continue;
        };
        let sr = first.seg.sample_rate;
        let day = day_of(state, sr);
        let req_in = parse_tc_to_samples(tc_in, sr, &state.fps)? as i64;
        let len = (parse_tc_to_samples(tc_out, sr, &state.fps)? as i64 - req_in).rem_euclid(day);
        if len == 0 || len > day / 2 {
            return Err("TC OUT must be later than TC IN".into());
        }
        let req_out = req_in + len;
        // The stretch may run past midnight, or go back several days.
        let mut shift = day;
        while req_out + shift > first.at {
            if req_in + shift < last.end() {
                let window = (req_in + shift, req_out + shift);
                let holds = |p: &Placed<'_>| (window.1.min(p.end()) - window.0.max(p.at)).max(0);
                let held: i64 = run.iter().map(holds).sum();
                let when = first.heard_at(window.0.max(first.at));
                let better = best.as_ref().is_none_or(|b| {
                    held > b.held && (b.newest - when).abs() < f64::from(SAME_DAY_SECS)
                });
                if held > 0 && better {
                    let newest = best.as_ref().map_or(when, |b| b.newest);
                    best = Some(Found {
                        run,
                        window,
                        held,
                        newest,
                        secs: len as f64 / f64::from(sr),
                    });
                }
            }
            shift -= day;
        }
    }
    if let Some(b) = best {
        let take = rescue_window(b.run, b.window, state, primary_dir, "RESCUE_TC", &note)?;
        if let Some(take) = take {
            return Ok(say_if_short(take, b.secs));
        }
    }
    Err(format!("No Always-Record audio covers {tc_in} → {tc_out}"))
}

/// Two finds of the same timecode closer together than this are the same moment of the same day
/// (the tape was stopped or the clock was set in between).
const SAME_DAY_SECS: u32 = 12 * 3_600;

/// A place on the tape that holds the timecode asked for.
struct Found<'a> {
    run: &'a [Placed<'a>],
    window: (i64, i64),
    /// Samples of the window that are really there.
    held: i64,
    /// When the newest find was recorded (Unix seconds).
    newest: f64,
    secs: f64,
}

/// Recover the last `secs` seconds: from Always-Record when it holds audio, otherwise from the
/// live RAM ring. Fails when neither has anything. The note says so if there was less.
pub fn rescue_last_secs_to_roll(
    ar_target_dir: &str,
    secs: u32,
    ram: RamTail<'_>,
    state: &FullStateDto,
    primary_dir: &Path,
) -> Result<TakeDto, String> {
    let note = format!("RESCUED MISSED TAKE (last {secs}s)");
    let segs = if ar_target_dir.trim().is_empty() {
        Vec::new()
    } else {
        load_segments(&ar_dir(ar_target_dir))
    };
    let live = !ram.samples.is_empty() && ram.sample_rate > 0;
    let fresh = |seg: &Segment| -> bool {
        if !live || seg.sample_rate != ram.sample_rate {
            return true;
        }
        let day = tc_day_samples(parse_frame_rate(&state.fps), seg.sample_rate);
        let end = seg.start.saturating_add(seg.frames) % day;
        let behind = (ram.end_time_reference + day - end) % day;
        behind <= AR_STALE_SECS * u64::from(seg.sample_rate)
    };
    let runs = stretches(&segs, state);
    if let Some(run) = runs.first() {
        if let Some(newest) = run.last().filter(|p| fresh(p.seg)) {
            let end = newest.end();
            let start = end - i64::from(secs) * i64::from(newest.seg.sample_rate);
            if let Some(take) =
                rescue_window(run, (start, end), state, primary_dir, "RESCUE", &note)?
            {
                return Ok(say_if_short(take, f64::from(secs)));
            }
        }
    }

    let ch = ram.channels.max(1);
    let frames = (ram.samples.len() / ch) as u64;
    if frames == 0 || ram.sample_rate == 0 {
        return Err(
            "Nothing to rescue: Always-Record holds no audio and no live input is buffered".into(),
        );
    }
    let channels = u16::try_from(ch).map_err(|_| "too many input channels".to_string())?;
    let day = tc_day_samples(parse_frame_rate(&state.fps), ram.sample_rate);
    let start_tr = (ram.end_time_reference + day - frames % day) % day;
    let mut file = RescueFile::create(
        state,
        primary_dir,
        "RESCUE",
        input_tracks(channels),
        &Heard {
            sample_rate: ram.sample_rate,
            time_reference: start_tr,
            ago_secs: frames as f64 / f64::from(ram.sample_rate),
        },
        &note,
    )?;
    file.write(&ram.samples[..frames as usize * ch])?;
    let take = file.finish(state, format!("{note} — from live input buffer"))?;
    Ok(say_if_short(take, f64::from(secs)))
}

#[cfg(test)]
#[path = "always_record_rescue_tests.rs"]
mod day_two_tests;

#[cfg(test)]
#[path = "always_record_rescue_more_tests.rs"]
mod tests;

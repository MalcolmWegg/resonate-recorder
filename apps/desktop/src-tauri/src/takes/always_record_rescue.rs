//! Missed-take rescue from `_AlwaysRecord/` BWF segments (positioned by BEXT `time_reference`)
//! or, when Always-Record holds nothing, from the live RAM ring.
//!
//! Rules: audio is streamed to disk (never a whole window in RAM); gaps between segments are
//! filled with silence so sync is kept; the rescued file carries the exact TimeReference of its
//! first sample; and when no audio exists the rescue FAILS — nothing is invented.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rr_bwf::{
    BwfReader, BwfWriter, IxmlMetadata, SampleFormat, TrackFunction, TrackInfo, WavFormat,
    WriterConfig,
};

use crate::cart::types::{FullStateDto, TakeDto};
use crate::takes::always_record_bridge::list_ar_segments_sorted;
use crate::takes::recorder_meta::{bext_from, speed_info};
use crate::timecode::tc_clock::{
    format_duration_hms, parse_frame_rate, samples_to_tc_str, tc_day_samples,
};

/// Frames read per block while streaming a rescue to disk.
const COPY_BLOCK_FRAMES: u64 = 48_000;
/// Longest gap (seconds) bridged with silence. Behind a longer one the tape counts as stopped.
const MAX_GAP_FILL_SECS: u64 = 10;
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

struct Segment {
    path: PathBuf,
    /// When it was opened (Unix seconds, from its name `AR_<time>.WAV`).
    opened: u64,
    start: u64,
    frames: u64,
    channels: u16,
    sample_rate: u32,
    tracks: Vec<TrackInfo>,
}

fn ar_dir(target: &str) -> PathBuf {
    PathBuf::from(target.trim()).join("_AlwaysRecord")
}

fn load_segments(dir: &Path) -> Vec<Segment> {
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

/// A rescue file being written.
struct RescueFile {
    writer: BwfWriter,
    path: PathBuf,
    channels: u16,
    track_names: Vec<String>,
    sample_rate: u32,
    time_reference: u64,
    gap_frames: u64,
}

/// When the sound of a rescue file was heard, and its sample rate.
struct Heard {
    sample_rate: u32,
    time_reference: u64,
    /// Seconds before now.
    ago_secs: f64,
}

/// The operator must see it if there was less sound than asked for.
fn say_if_short(mut take: TakeDto, asked_secs: f64) -> TakeDto {
    if take.duration_secs + 1.0 < asked_secs {
        let got = format!(" — only {:.0} s were on the tape", take.duration_secs);
        take.notes.push_str(&got);
    }
    take
}

impl RescueFile {
    fn create(
        state: &FullStateDto,
        primary_dir: &Path,
        suffix: &str,
        tracks: Vec<TrackInfo>,
        heard: &Heard,
        note: &str,
    ) -> Result<Self, String> {
        let (sample_rate, time_reference) = (heard.sample_rate, heard.time_reference);
        let channels = tracks.len() as u16;
        let track_names = tracks.iter().map(|t| t.name.clone()).collect();
        // The same folder as the takes of this roll.
        let roll_dir = primary_dir.join(rr_bwf::sanitize_component(&state.roll));
        fs::create_dir_all(&roll_dir).map_err(|e| format!("create roll folder: {e}"))?;
        let fname = format!(
            "{}_T{:02}_{suffix}.WAV",
            rr_bwf::sanitize_component(&state.scene),
            state.take
        );
        let path = rr_bwf::resolve_collision(&roll_dir.join(fname));
        let fmt = WavFormat::new(channels, sample_rate, SampleFormat::Pcm24)
            .map_err(|e| format!("rescue format: {e}"))?;
        let bext = bext_from(heard.ago_secs, time_reference);
        let ixml = IxmlMetadata {
            project: state.project.clone(),
            scene: state.scene.clone(),
            take: format!("{:02}", state.take),
            tape: state.roll.clone(),
            ubits: state.user_bits.clone(),
            wild_track: true,
            note: note.to_owned(),
            speed: speed_info(&state.fps, sample_rate),
            tracks,
            ..IxmlMetadata::default()
        };
        let writer = BwfWriter::create(&path, WriterConfig::new(fmt, bext, ixml))
            .map_err(|e| format!("create rescue file: {e}"))?;
        Ok(Self {
            writer,
            path,
            channels,
            track_names,
            sample_rate,
            time_reference,
            gap_frames: 0,
        })
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        self.writer
            .write_interleaved_f32(samples)
            .map_err(|e| format!("write rescue audio: {e}"))
    }

    fn write_silence(&mut self, frames: u64) -> Result<(), String> {
        let block = vec![0.0_f32; (COPY_BLOCK_FRAMES as usize) * usize::from(self.channels)];
        let mut left = frames;
        while left > 0 {
            let n = left.min(COPY_BLOCK_FRAMES) as usize * usize::from(self.channels);
            self.write(&block[..n])?;
            left -= (n / usize::from(self.channels)) as u64;
        }
        self.gap_frames += frames;
        Ok(())
    }

    /// Finalize and describe the take. An empty file is deleted and reported as a failure.
    fn finish(self, state: &FullStateDto, notes: String) -> Result<TakeDto, String> {
        let frames = self.writer.frames_written();
        let finalized = self.writer.finalize();
        if frames == 0 || finalized.is_err() {
            let _ = fs::remove_file(&self.path);
            return Err(match finalized {
                Err(e) => format!("finalize rescue file: {e}"),
                Ok(_) => "no audio was recovered".into(),
            });
        }
        let sr = self.sample_rate;
        let dur_secs = frames as f64 / f64::from(sr);
        let mut notes = notes;
        if self.gap_frames > 0 {
            let ms = self.gap_frames * 1000 / u64::from(sr);
            notes.push_str(&format!(" — {ms} ms of missing audio filled with silence"));
        }
        let filename = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(TakeDto {
            id: format!(
                "rescue-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            ),
            scene: state.scene.clone(),
            take: state.take,
            roll: state.roll.clone(),
            tc_start: samples_to_tc_str(self.time_reference, parse_frame_rate(&state.fps), sr),
            duration_secs: dur_secs,
            duration_tc: format_duration_hms(dur_secs),
            track_count: usize::from(self.channels),
            circled: false,
            wild_track: true,
            false_take: false,
            notes,
            filename,
            file_path: Some(self.path.to_string_lossy().into_owned()),
            // Single copy on the primary drive — never mirror-verified.
            verified: false,
            track_names: self.track_names,
            sample_rate: Some(sr),
            sha256: None,
            mirror_verified: None,
            backup_path: None,
            edit_owed: false,
            moving: None,
            new_name: None,
        })
    }
}

/// Where a segment lies on a line that does not jump at midnight. 0 is the midnight before the
/// newest segment of the stretch began; earlier days are negative.
struct Placed<'a> {
    seg: &'a Segment,
    at: i64,
}

impl Placed<'_> {
    fn end(&self) -> i64 {
        self.at.saturating_add(self.seg.frames as i64)
    }

    /// Unix seconds when the sound at `pos` was recorded.
    fn heard_at(&self, pos: i64) -> f64 {
        self.seg.opened as f64 + (pos - self.at) as f64 / f64::from(self.seg.sample_rate)
    }
}

/// How many tracks before this one have the same name.
fn twin(tracks: &[TrackInfo], i: usize) -> usize {
    tracks[..i]
        .iter()
        .filter(|t| t.name == tracks[i].name)
        .count()
}

/// Channel of `seg` that holds track `i` of `tracks` (tracks are told apart by name).
fn channel_of(seg: &Segment, tracks: &[TrackInfo], i: usize) -> Option<usize> {
    (0..seg.tracks.len())
        .filter(|&c| seg.tracks[c].name == tracks[i].name)
        .nth(twin(tracks, i))
}

/// Every track that was on the tape in this window, those of the newest segment first. The tape
/// starts a new segment whenever a track is armed or let go; neither may cost a rescue anything.
fn tracks_in(run: &[Placed<'_>], (req_in, req_out): (i64, i64)) -> Vec<TrackInfo> {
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
fn day_of(state: &FullStateDto, sample_rate: u32) -> i64 {
    tc_day_samples(parse_frame_rate(&state.fps), sample_rate) as i64
}

/// Split the tape into unbroken stretches, newest first. A stretch ends where the tape stood
/// still for more than `MAX_GAP_FILL_SECS`, where the clock was set, or where the sample rate
/// changed. The same timecode comes round every day, so a segment's timecode alone never says
/// that it belongs to today.
fn stretches<'a>(segs: &'a [Segment], state: &FullStateDto) -> Vec<Vec<Placed<'a>>> {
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
mod tests {
    use super::*;
    use crate::cart::engine_bridge::DesktopEngine;
    use rr_bwf::{read_metadata, BextChunk};

    fn write_segment(dir: &Path, name: &str, tref: u64, frames: usize, value: f32) {
        let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
        let bext = BextChunk {
            time_reference: tref,
            ..BextChunk::default()
        };
        let mut w = BwfWriter::create(
            dir.join(name),
            WriterConfig::new(fmt, bext, IxmlMetadata::default()),
        )
        .expect("create");
        w.write_interleaved_f32(&vec![value; frames * 2])
            .expect("write");
        w.finalize().expect("finalize");
    }

    fn temp(tag: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("rr-ar-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let ar = dir.join("_AlwaysRecord");
        fs::create_dir_all(&ar).expect("mkdir");
        (dir, ar)
    }

    #[test]
    fn rescues_exact_timecode_range_across_two_ar_segments() {
        let (dir, ar) = temp("tc");
        let sr = 48_000_u32;
        let t0 = parse_tc_to_samples("01:00:00:00", sr, "24").expect("tc");
        write_segment(&ar, "AR_1000.WAV", t0, 48_000, 0.15);
        write_segment(&ar, "AR_2000.WAV", t0 + 48_000, 48_000, 0.15);

        let mut engine = DesktopEngine::new();
        engine.state.fps = "24".into();
        let take = rescue_timecode_range_to_roll(
            dir.to_str().expect("str"),
            "01:00:00:12",
            "01:00:01:12",
            &engine.state,
            &dir,
        )
        .expect("rescue tc");

        assert_eq!(take.tc_start, "01:00:00:12");
        assert!(!take.verified);
        let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
        assert_eq!(meta.frame_count, 48_000);
        assert_eq!(
            meta.bext.expect("bext").time_reference,
            parse_tc_to_samples("01:00:00:12", sr, "24").expect("tref")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gap_between_segments_is_filled_with_silence_to_keep_sync() {
        let (dir, ar) = temp("gap");
        // 0.5 s, then a 0.25 s hole, then 0.5 s.
        write_segment(&ar, "AR_1000.WAV", 1_000_000, 24_000, 0.2);
        write_segment(&ar, "AR_2000.WAV", 1_036_000, 24_000, 0.2);
        let engine = DesktopEngine::new();
        let ram = RamTail {
            samples: &[],
            channels: 2,
            sample_rate: 48_000,
            end_time_reference: 0,
        };
        let take = rescue_last_secs_to_roll(dir.to_str().expect("s"), 60, ram, &engine.state, &dir)
            .expect("rescue");
        let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
        assert_eq!(
            meta.frame_count, 60_000,
            "audio + silence spans the real time"
        );
        assert_eq!(meta.bext.expect("bext").time_reference, 1_000_000);
        assert!(take.notes.contains("250 ms of missing audio"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_secs_rescue_spans_segment_boundary() {
        let (dir, ar) = temp("span");
        write_segment(&ar, "AR_1000.WAV", 500_000, 48_000, 0.1);
        write_segment(&ar, "AR_2000.WAV", 548_000, 9_600, 0.1);
        let engine = DesktopEngine::new();
        let ram = RamTail {
            samples: &[],
            channels: 2,
            sample_rate: 48_000,
            end_time_reference: 0,
        };
        let take = rescue_last_secs_to_roll(dir.to_str().expect("s"), 1, ram, &engine.state, &dir)
            .expect("rescue");
        let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
        assert_eq!(meta.frame_count, 48_000);
        assert_eq!(meta.bext.expect("bext").time_reference, 509_600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_ram_ring_with_correct_time_reference() {
        let (dir, _ar) = temp("ram");
        let engine = DesktopEngine::new();
        let buf = vec![0.3_f32; 4_800 * 2];
        let ram = RamTail {
            samples: &buf,
            channels: 2,
            sample_rate: 48_000,
            end_time_reference: 100_000,
        };
        let take = rescue_last_secs_to_roll("", 10, ram, &engine.state, &dir).expect("rescue");
        let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
        assert_eq!(meta.frame_count, 4_800);
        assert_eq!(meta.bext.expect("bext").time_reference, 95_200);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_always_record_is_ignored_when_live_input_is_newer() {
        let (dir, ar) = temp("stale");
        // AR stopped an hour before "now"; the live ring holds the real recent audio.
        write_segment(&ar, "AR_1000.WAV", 10_000_000, 48_000, 0.1);
        let engine = DesktopEngine::new();
        let buf = vec![0.3_f32; 9_600 * 2];
        let now = 10_048_000 + 3_600 * 48_000;
        let ram = RamTail {
            samples: &buf,
            channels: 2,
            sample_rate: 48_000,
            end_time_reference: now,
        };
        let take = rescue_last_secs_to_roll(dir.to_str().expect("s"), 30, ram, &engine.state, &dir)
            .expect("rescue");
        let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
        assert_eq!(meta.bext.expect("bext").time_reference, now - 9_600);
        assert!(take.notes.contains("live input buffer"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_to_rescue_is_an_error_and_writes_no_file() {
        let (dir, _ar) = temp("none");
        let engine = DesktopEngine::new();
        let ram = RamTail {
            samples: &[],
            channels: 2,
            sample_rate: 48_000,
            end_time_reference: 0,
        };
        let err = rescue_last_secs_to_roll(dir.to_str().expect("s"), 30, ram, &engine.state, &dir)
            .expect_err("must fail");
        assert!(err.contains("Nothing to rescue"));
        assert!(!dir.join(&engine.state.roll).exists());
        let _ = fs::remove_dir_all(&dir);
    }
}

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
    read_metadata, BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, TrackFunction,
    TrackInfo, WavFormat, WriterConfig,
};

use crate::always_record_bridge::list_ar_segments_sorted;
use crate::tc_clock::{format_duration_hms, parse_frame_rate, samples_to_tc_str, tc_day_samples};
use crate::types::{FullStateDto, TakeDto};

/// Frames read per block while streaming a rescue to disk.
const COPY_BLOCK_FRAMES: u64 = 48_000;
/// Longest gap (seconds) bridged with silence; larger gaps end the rescue window there.
const MAX_GAP_FILL_SECS: u64 = 10;
/// With live input running, Always-Record audio ending further back than this is stale
/// (writer paused or stopped), so "last N seconds" comes from the live ring instead.
const AR_STALE_SECS: u64 = 5;

/// Parse `HH:MM:SS:FF` (or `HH:MM:SS;FF`) into samples since midnight for the project
/// frame-rate label (exact NTSC / drop-frame math via `rr-timecode`).
pub fn parse_tc_to_samples(tc: &str, sample_rate: u32, fps: &str) -> Result<u64, String> {
    crate::tc_clock::tc_str_to_samples(tc, fps, sample_rate)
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
    start: u64,
    frames: u64,
    channels: u16,
    sample_rate: u32,
}

fn ar_dir(target: &str) -> PathBuf {
    PathBuf::from(target.trim()).join("_AlwaysRecord")
}

fn load_segments(dir: &Path) -> Vec<Segment> {
    list_ar_segments_sorted(dir)
        .into_iter()
        .filter_map(|(path, _)| {
            let meta = read_metadata(&path).ok()?;
            Some(Segment {
                start: meta.bext.as_ref().map(|b| b.time_reference).unwrap_or(0),
                frames: meta.frame_count,
                channels: meta.format.channels.max(1),
                sample_rate: meta.format.sample_rate.max(1),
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
    sample_rate: u32,
    time_reference: u64,
    gap_frames: u64,
}

impl RescueFile {
    fn create(
        state: &FullStateDto,
        primary_dir: &Path,
        suffix: &str,
        channels: u16,
        sample_rate: u32,
        time_reference: u64,
        note: &str,
    ) -> Result<Self, String> {
        let roll_dir = primary_dir.join(&state.roll);
        fs::create_dir_all(&roll_dir).map_err(|e| format!("create roll folder: {e}"))?;
        let fname = format!(
            "{}_T{:02}_{suffix}.WAV",
            rr_bwf::sanitize_component(&state.scene),
            state.take
        );
        let path = rr_bwf::resolve_collision(&roll_dir.join(fname));
        let fmt = WavFormat::new(channels, sample_rate, SampleFormat::Pcm24)
            .map_err(|e| format!("rescue format: {e}"))?;
        let bext = BextChunk {
            time_reference,
            ..BextChunk::default()
        };
        let ixml = IxmlMetadata {
            project: state.project.clone(),
            scene: state.scene.clone(),
            take: format!("{:02}", state.take),
            tape: state.roll.clone(),
            ubits: state.user_bits.clone(),
            wild_track: true,
            note: note.to_owned(),
            tracks: input_tracks(channels),
            ..IxmlMetadata::default()
        };
        let writer = BwfWriter::create(&path, WriterConfig::new(fmt, bext, ixml))
            .map_err(|e| format!("create rescue file: {e}"))?;
        Ok(Self {
            writer,
            path,
            channels,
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
            track_names: (1..=self.channels).map(|c| format!("IN {c}")).collect(),
            sample_rate: Some(sr),
            sha256: None,
            mirror_verified: None,
            backup_path: None,
        })
    }
}

/// Stream `[req_in, req_out)` from matching segments into a new rescue file.
#[allow(clippy::too_many_arguments)]
fn rescue_window(
    segs: &[Segment],
    channels: u16,
    sample_rate: u32,
    req_in: u64,
    req_out: u64,
    state: &FullStateDto,
    primary_dir: &Path,
    suffix: &str,
    note: &str,
) -> Result<Option<TakeDto>, String> {
    let max_gap = MAX_GAP_FILL_SECS * u64::from(sample_rate);
    let mut out: Option<RescueFile> = None;
    let mut cursor = req_in;
    for seg in segs
        .iter()
        .filter(|s| s.channels == channels && s.sample_rate == sample_rate)
    {
        let seg_end = seg.start.saturating_add(seg.frames);
        let from = cursor.max(seg.start);
        let to = req_out.min(seg_end);
        if to <= from {
            continue;
        }
        if let Some(file) = out.as_mut() {
            let gap = from - cursor;
            if gap > max_gap {
                break;
            }
            file.write_silence(gap)?;
        }
        let Ok(mut reader) = BwfReader::open(&seg.path) else {
            continue;
        };
        if reader.seek_frame(from - seg.start).is_err() {
            continue;
        }
        if out.is_none() {
            out = Some(RescueFile::create(
                state,
                primary_dir,
                suffix,
                channels,
                sample_rate,
                from,
                note,
            )?);
        }
        let Some(file) = out.as_mut() else {
            continue;
        };
        let mut pos = from;
        let mut buf: Vec<f32> = Vec::new();
        while pos < to {
            let want = (to - pos).min(COPY_BLOCK_FRAMES) as usize;
            buf.clear();
            if reader.read_frames_f32(want, &mut buf).is_err() || buf.is_empty() {
                break;
            }
            file.write(&buf)?;
            pos += (buf.len() / usize::from(channels)) as u64;
        }
        cursor = pos;
    }
    match out {
        Some(file) => file.finish(state, note.to_owned()).map(Some),
        None => Ok(None),
    }
}

/// Recover an exact `[tc_in, tc_out]` window from `_AlwaysRecord/` into the active Roll.
pub fn rescue_timecode_range_to_roll(
    ar_target_dir: &str,
    tc_in: &str,
    tc_out: &str,
    state: &FullStateDto,
    primary_dir: &Path,
) -> Result<TakeDto, String> {
    let dir = ar_dir(ar_target_dir);
    let segs = load_segments(&dir);
    let Some(newest) = segs.last() else {
        return Err(format!("No Always-Record audio found in {}", dir.display()));
    };
    let (ch, sr) = (newest.channels, newest.sample_rate);
    let req_in = parse_tc_to_samples(tc_in, sr, &state.fps)?;
    let req_out = parse_tc_to_samples(tc_out, sr, &state.fps)?;
    if req_out <= req_in {
        return Err("TC OUT must be later than TC IN".into());
    }
    let note = format!("RESCUED TC {} → {}", tc_in.trim(), tc_out.trim());
    rescue_window(
        &segs,
        ch,
        sr,
        req_in,
        req_out,
        state,
        primary_dir,
        "RESCUE_TC",
        &note,
    )?
    .ok_or_else(|| format!("No Always-Record audio covers {tc_in} → {tc_out}"))
}

/// Recover the last `secs` seconds: from Always-Record when it holds audio, otherwise from the
/// live RAM ring. Fails when neither has anything.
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
    if let Some(newest) = segs.last().filter(|s| fresh(s)) {
        let (ch, sr) = (newest.channels, newest.sample_rate);
        let req_out = newest.start.saturating_add(newest.frames);
        let req_in = req_out.saturating_sub(u64::from(secs) * u64::from(sr));
        if let Some(take) = rescue_window(
            &segs,
            ch,
            sr,
            req_in,
            req_out,
            state,
            primary_dir,
            "RESCUE",
            &note,
        )? {
            return Ok(take);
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
        channels,
        ram.sample_rate,
        start_tr,
        &note,
    )?;
    file.write(&ram.samples[..frames as usize * ch])?;
    file.finish(state, format!("{note} — from live input buffer"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::DesktopEngine;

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

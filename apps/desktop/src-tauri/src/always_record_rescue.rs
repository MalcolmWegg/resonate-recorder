//! Timecode In/Out recovery across `_AlwaysRecord/` BWF segments using BEXT `time_reference`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rr_bwf::{BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig};

use crate::always_record_bridge::list_ar_segments_sorted;
use crate::types::{FullStateDto, TakeDto};

/// Parse `HH:MM:SS:FF` (or `HH:MM:SS;FF`) into samples since midnight at `sample_rate` & `fps`.
pub fn parse_tc_to_samples(tc: &str, sample_rate: u32, fps: f64) -> Result<u64, String> {
    let parts: Vec<&str> = tc.trim().split([':', ';']).collect();
    if parts.len() != 4 {
        return Err(format!("Invalid timecode '{tc}' (expected HH:MM:SS:FF)"));
    }
    let hh: u64 = parts[0].parse().map_err(|_| format!("Invalid hours in '{tc}'"))?;
    let mm: u64 = parts[1].parse().map_err(|_| format!("Invalid minutes in '{tc}'"))?;
    let ss: u64 = parts[2].parse().map_err(|_| format!("Invalid seconds in '{tc}'"))?;
    let ff: u64 = parts[3].parse().map_err(|_| format!("Invalid frames in '{tc}'"))?;
    if mm >= 60 || ss >= 60 || ff >= 60 {
        return Err(format!("Out-of-range timecode '{tc}'"));
    }
    let total_secs = (hh * 3600 + mm * 60 + ss) as f64 + (ff as f64 / fps.max(1.0));
    Ok((total_secs * f64::from(sample_rate.max(1))).round() as u64)
}

pub fn parse_fps_number(fps_str: &str) -> f64 {
    match fps_str.trim() {
        "24" => 24.0,
        "25" => 25.0,
        "29.97 DF" | "29.97 NDF" => 30000.0 / 1001.0,
        "30" => 30.0,
        _ => 24000.0 / 1001.0,
    }
}

/// Recover an exact `[tc_in, tc_out]` window from `_AlwaysRecord/` BWF segments (stitching across
/// segment boundaries via BEXT `time_reference`) and write a clean Poly BWF/iXML take into the active Roll.
pub fn rescue_timecode_range_to_roll(
    ar_target_dir: &str,
    tc_in: &str,
    tc_out: &str,
    state: &FullStateDto,
    primary_dir: &Path,
) -> Result<TakeDto, String> {
    let fps = parse_fps_number(&state.fps);
    let ar_dir = PathBuf::from(ar_target_dir.trim()).join("_AlwaysRecord");
    let segs = list_ar_segments_sorted(&ar_dir);
    if segs.is_empty() {
        return Err(format!(
            "No Always-Record segments found in {}",
            ar_dir.display()
        ));
    }

    let mut stitched: Vec<f32> = Vec::new();
    let mut channels: u16 = 2;
    let mut sample_rate: u32 = state.sample_rate.max(48_000);
    let mut in_sample_ref: u64 = 0;

    for (seg_path, _) in segs {
        let Ok(mut reader) = BwfReader::open(&seg_path) else {
            continue;
        };
        let meta = reader.metadata().clone();
        let seg_sr = meta.format.sample_rate.max(8_000);
        let seg_ch = meta.format.channels.max(1);
        let seg_start = meta.bext.as_ref().map(|b| b.time_reference).unwrap_or(0);
        let seg_end = seg_start.saturating_add(meta.frame_count);

        let req_in = parse_tc_to_samples(tc_in, seg_sr, fps)?;
        let req_out = parse_tc_to_samples(tc_out, seg_sr, fps)?;
        if req_out <= req_in {
            return Err("TC OUT must be later than TC IN".into());
        }
        in_sample_ref = req_in;

        let ov_start = req_in.max(seg_start);
        let ov_end = req_out.min(seg_end);
        if ov_end <= ov_start {
            continue;
        }

        if stitched.is_empty() {
            channels = seg_ch;
            sample_rate = seg_sr;
        }
        if seg_ch != channels || seg_sr != sample_rate {
            continue;
        }

        let seek_offset = ov_start - seg_start;
        let want_frames = (ov_end - ov_start) as usize;
        if reader.seek_frame(seek_offset).is_ok() {
            let mut chunk = Vec::with_capacity(want_frames * usize::from(seg_ch));
            if reader.read_frames_f32(want_frames, &mut chunk).is_ok() {
                stitched.extend(chunk);
            }
        }
    }

    if stitched.is_empty() {
        return Err(format!(
            "No Always-Record audio covers {tc_in} → {tc_out} in {}",
            ar_dir.display()
        ));
    }

    let roll_dir = primary_dir.join(&state.roll);
    fs::create_dir_all(&roll_dir).map_err(|e| format!("mkdir roll dir: {e}"))?;
    let fname = format!(
        "{}_T{:02}_RESCUE_TC.WAV",
        rr_bwf::sanitize_component(&state.scene),
        state.take
    );
    let wav_path = rr_bwf::resolve_collision(&roll_dir.join(&fname));

    let fmt = WavFormat::new(channels, sample_rate, SampleFormat::Pcm24)
        .map_err(|e| format!("wav fmt: {e}"))?;
    let bext = BextChunk {
        time_reference: in_sample_ref,
        ..BextChunk::default()
    };
    let ixml = IxmlMetadata {
        project: state.project.clone(),
        scene: state.scene.clone(),
        take: format!("{:02}", state.take),
        tape: state.roll.clone(),
        wild_track: true,
        note: format!("RESCUED TC {tc_in} -> {tc_out}"),
        ..IxmlMetadata::default()
    };
    let mut writer = BwfWriter::create(&wav_path, WriterConfig::new(fmt, bext, ixml))
        .map_err(|e| format!("create TC rescue WAV: {e}"))?;
    writer
        .write_interleaved_f32(&stitched)
        .map_err(|e| format!("write TC rescue frames: {e}"))?;
    let frames = writer.frames_written();
    writer
        .finalize()
        .map_err(|e| format!("finalize TC rescue WAV: {e}"))?;

    let dur_secs = frames as f64 / f64::from(sample_rate);
    let mins = (dur_secs as u64) / 60;
    let secs = (dur_secs as u64) % 60;
    Ok(TakeDto {
        id: format!(
            "rescue-tc-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ),
        scene: state.scene.clone(),
        take: state.take,
        roll: state.roll.clone(),
        tc_start: tc_in.trim().to_owned(),
        duration_secs: dur_secs,
        duration_tc: format!("00:{mins:02}:{secs:02}"),
        track_count: usize::from(channels),
        circled: false,
        wild_track: true,
        false_take: false,
        notes: format!("RESCUED TC {tc_in} → {tc_out}"),
        filename: wav_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(fname),
        file_path: Some(wav_path.to_string_lossy().into_owned()),
        verified: true,
        track_names: (1..=channels).map(|c| format!("Ch {c}")).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::DesktopEngine;
    use rr_bwf::read_metadata;

    #[test]
    fn rescues_exact_timecode_range_across_two_ar_segments() {
        let dir = std::env::temp_dir().join(format!("rr-ar-tc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let ar_dir = dir.join("_AlwaysRecord");
        fs::create_dir_all(&ar_dir).expect("mkdir");

        // Segment 1: 01:00:00:00..01:00:01:00 (1s @ 48kHz, 24fps)
        // Segment 2: 01:00:01:00..01:00:02:00 (1s @ 48kHz, 24fps)
        let sr = 48_000_u32;
        for (name, tc_start) in [("AR_1000.WAV", "01:00:00:00"), ("AR_2000.WAV", "01:00:01:00")] {
            let tref = parse_tc_to_samples(tc_start, sr, 24.0).expect("tc");
            let fmt = WavFormat::new(2, sr, SampleFormat::Pcm24).expect("fmt");
            let bext = BextChunk { time_reference: tref, ..BextChunk::default() };
            let mut w = BwfWriter::create(
                ar_dir.join(name),
                WriterConfig::new(fmt, bext, IxmlMetadata::default()),
            )
            .expect("create");
            w.write_interleaved_f32(&vec![0.15_f32; sr as usize * 2]).expect("write");
            w.finalize().expect("finalize");
        }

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
        let meta = read_metadata(take.file_path.as_deref().expect("path")).expect("read");
        assert_eq!(meta.frame_count, 48_000);
        assert_eq!(
            meta.bext.expect("bext").time_reference,
            parse_tc_to_samples("01:00:00:12", sr, 24.0).expect("tref")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

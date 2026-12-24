//! Timeline / Conform Utility ("Place by Timecode", `docs/PLAYBACK_AND_TOOLKIT.md` §4.2, Q4):
//! - Non-destructively align & merge external body-pack ISOs (Tentacle Track E / Zoom F2 / Zaxcom)
//!   with cart Poly BWF files by BEXT `TimeReference`
//! - Stitch auto-split `_PART2` segments sample-accurately into one continuous RF64/BWF
//! - Split Polyphonic BWF -> Monophonic ISO WAVs (`_T01.._T64`).

use std::path::{Path, PathBuf};

use rr_bwf::{
    BwfReader, BwfWriter, MonoBwfWriter, TrackFunction, TrackInfo, WavFormat, WriterConfig,
};
use serde::{Deserialize, Serialize};

use crate::error::{Result, StorageError};

/// Summary returned by [`place_by_timecode_merge`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformMergeReport {
    pub output_path: PathBuf,
    pub total_channels: u16,
    pub total_frames: u64,
    pub earliest_time_reference: u64,
    pub source_offsets_samples: Vec<(PathBuf, u64)>,
}

/// Align and merge a cart Poly BWF with one or more external timecode-stamped body-pack ISOs
/// using BEXT `TimeReference` sample offsets (non-destructive, zero re-sampling).
pub fn place_by_timecode_merge(
    sources: &[PathBuf],
    output_path: &Path,
) -> Result<ConformMergeReport> {
    if sources.is_empty() {
        return Err(StorageError::ConformError(
            "at least one source WAV is required".into(),
        ));
    }

    let mut readers = Vec::with_capacity(sources.len());
    for src in sources {
        readers.push(BwfReader::open(src)?);
    }

    let sr = readers[0].metadata().format.sample_rate;
    let sample_fmt = readers[0].metadata().format.sample_format;
    let mut total_channels: u16 = 0;
    let mut min_tref = u64::MAX;
    let mut max_end = 0u64;

    for (idx, r) in readers.iter().enumerate() {
        let m = r.metadata();
        if m.format.sample_rate != sr {
            return Err(StorageError::ConformError(format!(
                "source {} sample rate {} Hz != base {} Hz (no silent SRC allowed)",
                sources[idx].display(),
                m.format.sample_rate,
                sr
            )));
        }
        let tref = m.bext.as_ref().map(|b| b.time_reference).unwrap_or(0);
        total_channels = total_channels.saturating_add(m.format.channels);
        min_tref = min_tref.min(tref);
        max_end = max_end.max(tref.saturating_add(m.frame_count));
    }

    let total_frames = max_end.saturating_sub(min_tref);
    let out_fmt = WavFormat::new(total_channels, sr, sample_fmt)?;
    let mut out_bext = readers[0].metadata().bext.clone().unwrap_or_default();
    out_bext.time_reference = min_tref;
    out_bext.description.clear();

    let mut out_ixml = readers[0].metadata().ixml.clone().unwrap_or_default();
    out_ixml.tracks.clear();
    let mut next_ch_idx: u16 = 1;
    let mut offsets = Vec::with_capacity(sources.len());

    let mut decoded_sources: Vec<(u64, usize, Vec<f32>)> = Vec::with_capacity(readers.len());
    for (idx, r) in readers.iter_mut().enumerate() {
        let m = r.metadata().clone();
        let ch = m.format.channels as usize;
        let tref = m.bext.as_ref().map(|b| b.time_reference).unwrap_or(0);
        let rel_offset = tref.saturating_sub(min_tref);
        offsets.push((sources[idx].clone(), rel_offset));

        for c in 0..ch {
            let name = m
                .ixml
                .as_ref()
                .and_then(|ix| ix.tracks.get(c))
                .map(|t| t.name.clone())
                .unwrap_or_else(|| format!("Conform Ch {next_ch_idx}"));
            let func = m
                .ixml
                .as_ref()
                .and_then(|ix| ix.tracks.get(c))
                .map(|t| t.function)
                .unwrap_or(TrackFunction::Iso);
            out_ixml.tracks.push(TrackInfo {
                channel_index: next_ch_idx,
                interleave_index: next_ch_idx,
                name,
                function: func,
            });
            next_ch_idx = next_ch_idx.saturating_add(1);
        }

        let mut samples = Vec::with_capacity((m.frame_count as usize) * ch);
        let mut scratch = Vec::new();
        loop {
            scratch.clear();
            let read_frames = r.read_frames_f32(4096, &mut scratch)?;
            if read_frames == 0 {
                break;
            }
            samples.extend_from_slice(&scratch);
        }
        decoded_sources.push((rel_offset, ch, samples));
    }

    let cfg = WriterConfig::new(out_fmt, out_bext, out_ixml);
    let mut writer = BwfWriter::create(output_path, cfg)?;

    let block_frames = 4096usize;
    let out_ch = total_channels as usize;
    let mut out_block = vec![0.0_f32; block_frames * out_ch];

    let mut frame_cursor = 0u64;
    while frame_cursor < total_frames {
        let n_frames = ((total_frames - frame_cursor) as usize).min(block_frames);
        out_block[..n_frames * out_ch].fill(0.0);

        let mut ch_offset = 0usize;
        for (src_start, src_ch, src_data) in &decoded_sources {
            let src_frames = (src_data.len() / (*src_ch).max(1)) as u64;
            for f in 0..n_frames {
                let global_f = frame_cursor + f as u64;
                if global_f >= *src_start && global_f < *src_start + src_frames {
                    let sf = (global_f - *src_start) as usize;
                    let src_base = sf * *src_ch;
                    let dst_base = f * out_ch + ch_offset;
                    out_block[dst_base..dst_base + *src_ch]
                        .copy_from_slice(&src_data[src_base..src_base + *src_ch]);
                }
            }
            ch_offset += *src_ch;
        }

        writer.write_interleaved_f32(&out_block[..n_frames * out_ch])?;
        frame_cursor += n_frames as u64;
    }
    writer.finalize()?;

    Ok(ConformMergeReport {
        output_path: output_path.to_path_buf(),
        total_channels,
        total_frames,
        earliest_time_reference: min_tref,
        source_offsets_samples: offsets,
    })
}

/// Stitch auto-split `_PART1/_PART2/...` BWF segments sequentially into a single continuous file.
pub fn stitch_auto_split_parts(parts: &[PathBuf], output_path: &Path) -> Result<u64> {
    if parts.is_empty() {
        return Err(StorageError::ConformError(
            "at least one part file is required".into(),
        ));
    }
    let first = BwfReader::open(&parts[0])?;
    let base_meta = first.metadata().clone();
    let cfg = WriterConfig::new(
        base_meta.format,
        base_meta.bext.clone().unwrap_or_default(),
        base_meta.ixml.clone().unwrap_or_default(),
    );
    drop(first);

    let mut writer = BwfWriter::create(output_path, cfg)?;
    let mut scratch = Vec::new();
    let mut total_frames = 0u64;

    for part in parts {
        let mut reader = BwfReader::open(part)?;
        let m = reader.metadata();
        if m.format.channels != base_meta.format.channels
            || m.format.sample_rate != base_meta.format.sample_rate
        {
            return Err(StorageError::ConformError(format!(
                "part {} format does not match part 1",
                part.display()
            )));
        }
        loop {
            scratch.clear();
            let n = reader.read_frames_f32(4096, &mut scratch)?;
            if n == 0 {
                break;
            }
            writer.write_interleaved_f32(&scratch)?;
            total_frames += n as u64;
        }
    }
    writer.finalize()?;
    Ok(total_frames)
}

/// Split a Polyphonic BWF file into Monophonic ISO WAVs (`_T01.._T64`) under `output_root` (Q4).
pub fn split_poly_to_mono(poly_path: &Path, output_root: &Path) -> Result<Vec<PathBuf>> {
    let mut reader = BwfReader::open(poly_path)?;
    let meta = reader.metadata().clone();
    let cfg = WriterConfig::new(
        meta.format,
        meta.bext.clone().unwrap_or_default(),
        meta.ixml.clone().unwrap_or_default(),
    );
    let mut mono = MonoBwfWriter::create(output_root, cfg)?;

    let mut scratch = Vec::new();
    loop {
        scratch.clear();
        let n = reader.read_frames_f32(4096, &mut scratch)?;
        if n == 0 {
            break;
        }
        mono.write_interleaved_f32(&scratch)?;
    }
    Ok(mono.finalize()?)
}

//! Power-loss / crash recovery for unfinalized or truncated BWF/RF64 recordings.

use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::atomic_io::atomic_rewrite_payload;
use crate::bext::BextChunk;
use crate::error::{BwfError, Result};
use crate::header::{
    build_header_block, compute_in_place_junk, EncodedMetaChunks, HeaderParams, DEFAULT_JUNK_SIZE,
};
use crate::reader::{read_metadata, read_metadata_for_recovery, BwfMetadata};
use crate::rf64::{DS64_MIN_DISK_SPAN, RF64_THRESHOLD_BYTES};
use crate::riff::padded_len;
use crate::sanitize::{extended_windows_path, resolve_collision};

/// Parameters controlling crash-recovery `CodingHistory` annotation and optional renaming.
#[derive(Debug, Clone)]
pub struct RecoveryOptions {
    pub recorder_id: String,
    pub date: String,
    pub time: String,
    pub timezone: String,
    pub counter: u16,
    /// When `true`, rename recovered files with a `_RECOVERED` suffix (stripping `.resonate-tmp`).
    pub rename_to_recovered: bool,
}

impl Default for RecoveryOptions {
    fn default() -> Self {
        Self {
            recorder_id: "RESONATE-0001".to_owned(),
            date: "1970-01-01".to_owned(),
            time: "00:00:00".to_owned(),
            timezone: "+0000".to_owned(),
            counter: 1,
            rename_to_recovered: false,
        }
    }
}

/// Summary of a completed file recovery operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    pub original_path: PathBuf,
    pub recovered_path: PathBuf,
    pub recovered_frames: u64,
    pub recovered_data_bytes: u64,
    pub truncated_bytes: u64,
    pub is_rf64: bool,
}

/// Check whether a file is an unfinalized `.resonate-tmp` or has mismatched/truncated WAV sizes.
pub fn needs_recovery(path: impl AsRef<Path>) -> Result<bool> {
    let p = path.as_ref();
    if is_resonate_tmp(p) {
        return Ok(true);
    }
    match read_metadata(p) {
        Ok(meta) => Ok(metadata_has_mismatch(&meta)),
        Err(BwfError::CorruptFile(_)) => Ok(read_metadata_for_recovery(p).is_ok()),
        Err(err) => Err(err),
    }
}

/// Repair a truncated or unfinalized BWF/RF64 file on disk.
///
/// Truncates trailing partial-frame bytes, patches RIFF/RF64/`ds64`/`data` sizes,
/// appends a `CRASH_RECOVERY` `CodingHistory` line, and `fsync`s the repaired file.
pub fn recover_file(path: impl AsRef<Path>, options: &RecoveryOptions) -> Result<RecoveryReport> {
    let orig_path = path.as_ref();
    let target = extended_windows_path(orig_path);
    let existing = read_metadata_for_recovery(&target)?;

    let raw_audio_on_disk = existing
        .file_size
        .saturating_sub(existing.data_payload_offset);
    let align = existing.format.block_align() as u64;
    if align == 0 {
        return Err(BwfError::CorruptFile(
            "zero block_align in fmt chunk".into(),
        ));
    }
    let valid_frames = raw_audio_on_disk / align;
    let valid_data_bytes = valid_frames * align;
    let truncated_bytes = raw_audio_on_disk.saturating_sub(valid_data_bytes);
    let pad_byte: u64 = valid_data_bytes & 1;

    let final_file_len = existing
        .data_payload_offset
        .checked_add(valid_data_bytes)
        .and_then(|v| v.checked_add(pad_byte))
        .ok_or(BwfError::SizeOverflow("recovery file length"))?;

    let mut bext = existing.bext.unwrap_or_default();
    let ixml = existing.ixml.unwrap_or_default();
    let hist = BextChunk::format_coding_history_line(
        existing.format.sample_format,
        existing.format.sample_rate,
        existing.format.channels,
        &options.recorder_id,
        &options.date,
        &options.time,
        options.counter,
        &options.timezone,
        Some("CRASH_RECOVERY"),
    );
    bext.append_coding_history(&hist);

    let encoded =
        EncodedMetaChunks::encode(&existing.format, &bext, &ixml, existing.cues.as_ref())?;
    let need_rf64 = existing.is_rf64 || final_file_len.saturating_sub(8) > RF64_THRESHOLD_BYTES;
    let prefix_len: u64 = if need_rf64 {
        12 + DS64_MIN_DISK_SPAN
    } else {
        12
    };
    let available = existing.data_chunk_offset.saturating_sub(prefix_len);
    let mut header_params = HeaderParams {
        is_rf64: need_rf64,
        junk_size: None,
        format: &existing.format,
        bext: &bext,
        ixml: &ixml,
        cues: existing.cues.as_ref(),
        data_bytes: valid_data_bytes,
        sample_count: valid_frames,
        data_padded_on_disk: true,
        trailing_chunks_bytes: 0,
    };

    let mut repaired_in_place = false;
    if let Some(junk_opt) = compute_in_place_junk(available, encoded.total_disk_span()) {
        header_params.junk_size = junk_opt;
        let header = build_header_block(&header_params, &encoded)?;
        if header.len() as u64 == existing.data_payload_offset {
            let mut file = OpenOptions::new().read(true).write(true).open(&target)?;
            file.set_len(existing.data_payload_offset + valid_data_bytes)?;
            if pad_byte == 1 {
                file.seek(SeekFrom::End(0))?;
                file.write_all(&[0u8])?;
            }
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header)?;
            file.sync_all()?;
            repaired_in_place = true;
        }
    }

    if !repaired_in_place {
        header_params.junk_size = Some(DEFAULT_JUNK_SIZE);
        let header = build_header_block(&header_params, &encoded)?;
        atomic_rewrite_payload(
            &target,
            &header,
            existing.data_payload_offset,
            valid_data_bytes,
            pad_byte == 1,
            "recover-tmp",
        )?;
    }

    let recovered_path = finalize_recovered_name(orig_path, options.rename_to_recovered)?;
    Ok(RecoveryReport {
        original_path: orig_path.to_path_buf(),
        recovered_path,
        recovered_frames: valid_frames,
        recovered_data_bytes: valid_data_bytes,
        truncated_bytes,
        is_rf64: need_rf64,
    })
}

/// Scan a directory (non-recursively) for `.resonate-tmp` or unfinalized WAV files and recover them.
pub fn scan_and_recover_dir(
    dir: impl AsRef<Path>,
    options: &RecoveryOptions,
) -> Result<Vec<RecoveryReport>> {
    let mut reports = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && is_candidate_file(&path) && needs_recovery(&path).unwrap_or(false) {
            reports.push(recover_file(&path, options)?);
        }
    }
    Ok(reports)
}

fn metadata_has_mismatch(meta: &BwfMetadata) -> bool {
    let align = meta.format.block_align() as u64;
    if align == 0 {
        return true;
    }
    let expected_data_end = meta
        .data_payload_offset
        .saturating_add(padded_len(meta.data_size));
    if expected_data_end > meta.file_size {
        return true;
    }
    if meta.is_rf64 {
        let Some(ds64) = &meta.ds64 else {
            return true;
        };
        let expected_frames = meta.data_size / align;
        ds64.sample_count != expected_frames
            || ds64.data_size != meta.data_size
            || ds64.riff_size != meta.file_size.saturating_sub(8)
    } else {
        meta.riff_header_size as u64 != meta.file_size.saturating_sub(8)
    }
}

fn is_resonate_tmp(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|s| s.ends_with(".resonate-tmp"))
}

fn is_candidate_file(path: &Path) -> bool {
    is_resonate_tmp(path)
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("rf64"))
}

fn finalize_recovered_name(orig: &Path, append_recovered: bool) -> Result<PathBuf> {
    let name = orig
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stripped = name.strip_suffix(".resonate-tmp").unwrap_or(&name);
    if !append_recovered && stripped == name {
        return Ok(orig.to_path_buf());
    }
    let parent = orig.parent().unwrap_or_else(|| Path::new("."));
    let base_path = Path::new(stripped);
    let stem = base_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "TAKE".to_owned());
    let ext = base_path
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "WAV".to_owned());
    let new_name = if append_recovered && !stem.ends_with("_RECOVERED") {
        format!("{stem}_RECOVERED.{ext}")
    } else {
        format!("{stem}.{ext}")
    };
    let dest = resolve_collision(&parent.join(new_name));
    if dest != orig {
        fs::rename(orig, &dest)?;
    }
    Ok(dest)
}

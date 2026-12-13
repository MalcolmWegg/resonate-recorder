//! Atomic in-place BWF/iXML metadata re-tagging and False Take workflow.

use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::atomic_io::atomic_rewrite_payload;
use crate::bext::BextChunk;
use crate::cue::CueChunk;
use crate::error::Result;
use crate::header::{
    build_header_block, compute_in_place_junk, EncodedMetaChunks, HeaderParams, DEFAULT_JUNK_SIZE,
};
use crate::ixml::IxmlMetadata;
use crate::reader::read_metadata;
use crate::rf64::{DS64_MIN_DISK_SPAN, RF64_THRESHOLD_BYTES};
use crate::riff::padded_len;
use crate::sanitize::{extended_windows_path, resolve_collision};

/// Outcome of an atomic metadata re-tag operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetagMode {
    /// Header rewritten strictly in-place inside existing `JUNK` space; `data` chunk untouched.
    InPlace,
    /// New metadata exceeded `JUNK` space; written atomically to temp file and renamed over target.
    AtomicRewrite,
}

/// Metadata update bundle applied by [`retag_file`].
#[derive(Debug, Clone)]
pub struct RetagUpdate {
    /// Updated BEXT chunk.
    pub bext: BextChunk,
    /// Updated iXML 2.10 metadata.
    pub ixml: IxmlMetadata,
    /// Optional updated `cue ` chunk (`None` preserves existing cues if any).
    pub cues: Option<CueChunk>,
    /// Refresh `bext.Description` with Sound Devices `s*` dual-metadata tags automatically.
    pub sync_sound_devices_description: bool,
}

/// Update BEXT/iXML (and optional `cue `) metadata preserving `data` audio bytes bit-for-bit.
///
/// Uses the zero-copy in-place fast path whenever the new metadata fits inside the reserved
/// `JUNK` budget before the `data` chunk, and falls back to an atomic sibling-file rewrite
/// (`fsync` + `rename`) if metadata grows past the `JUNK` reservation.
pub fn retag_file(path: impl AsRef<Path>, mut update: RetagUpdate) -> Result<RetagMode> {
    let orig_path = path.as_ref();
    let target = extended_windows_path(orig_path);
    let existing = read_metadata(&target)?;

    if update.sync_sound_devices_description {
        let fname = orig_path.file_name().and_then(|n| n.to_str());
        update
            .bext
            .set_sound_devices_description(&update.ixml, fname);
    }
    let effective_cues = update.cues.as_ref().or(existing.cues.as_ref());

    let encoded =
        EncodedMetaChunks::encode(&existing.format, &update.bext, &update.ixml, effective_cues)?;

    let data_end_padded = existing
        .data_payload_offset
        .saturating_add(padded_len(existing.data_size));
    let data_padded_on_disk = existing.file_size >= data_end_padded;
    let trailing_chunks_bytes = existing.file_size.saturating_sub(data_end_padded);

    let prefix_len: u64 = if existing.is_rf64 {
        12 + DS64_MIN_DISK_SPAN
    } else {
        12
    };
    let available = existing.data_chunk_offset.saturating_sub(prefix_len);
    let needed = encoded.total_disk_span();

    if let Some(junk_opt) = compute_in_place_junk(available, needed) {
        let header = build_header_block(
            &HeaderParams {
                is_rf64: existing.is_rf64,
                junk_size: junk_opt,
                format: &existing.format,
                bext: &update.bext,
                ixml: &update.ixml,
                cues: effective_cues,
                data_bytes: existing.data_size,
                sample_count: existing.frame_count,
                data_padded_on_disk,
                trailing_chunks_bytes,
            },
            &encoded,
        )?;
        if header.len() as u64 == existing.data_payload_offset {
            let mut file = OpenOptions::new().read(true).write(true).open(&target)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header)?;
            file.sync_all()?;
            return Ok(RetagMode::InPlace);
        }
    }

    let est_size = 64u64
        + DEFAULT_JUNK_SIZE as u64
        + encoded.total_disk_span()
        + padded_len(existing.data_size)
        + trailing_chunks_bytes;
    let use_rf64 = existing.is_rf64 || est_size.saturating_sub(8) > RF64_THRESHOLD_BYTES;
    let header = build_header_block(
        &HeaderParams {
            is_rf64: use_rf64,
            junk_size: Some(DEFAULT_JUNK_SIZE),
            format: &existing.format,
            bext: &update.bext,
            ixml: &update.ixml,
            cues: effective_cues,
            data_bytes: existing.data_size,
            sample_count: existing.frame_count,
            data_padded_on_disk,
            trailing_chunks_bytes,
        },
        &encoded,
    )?;
    let copy_len = existing
        .file_size
        .saturating_sub(existing.data_payload_offset);
    atomic_rewrite_payload(
        &target,
        &header,
        existing.data_payload_offset,
        copy_len,
        false,
        "retag-tmp",
    )?;
    Ok(RetagMode::AtomicRewrite)
}

/// Mark an existing take as a False Take (`docs/BWF_IXML_SPEC.md` §5.1):
/// 1. Tags `FALSE_TAKE=TRUE` in iXML (and `sFALSE=TRUE` in `bext.Description`),
/// 2. Appends a `FALSE_TAKE` `CodingHistory` line in-place,
/// 3. Moves the file into `{roll_dir}/FalseTakes/{stem}_FALSE.WAV` (collision-safe).
pub fn mark_false_take(
    path: impl AsRef<Path>,
    recorder_id: &str,
    date: &str,
    time: &str,
    counter: u16,
    timezone: &str,
) -> Result<PathBuf> {
    let orig = path.as_ref();
    let existing = read_metadata(orig)?;
    let mut ixml = existing.ixml.unwrap_or_default();
    let mut bext = existing.bext.unwrap_or_default();

    ixml.false_take = true;
    let hist_line = BextChunk::format_coding_history_line(
        existing.format.sample_format,
        existing.format.sample_rate,
        existing.format.channels,
        recorder_id,
        date,
        time,
        counter,
        timezone,
        Some("FALSE_TAKE"),
    );
    bext.append_coding_history(&hist_line);

    retag_file(
        orig,
        RetagUpdate {
            bext,
            ixml,
            cues: None,
            sync_sound_devices_description: true,
        },
    )?;

    let parent = orig.parent().unwrap_or_else(|| Path::new("."));
    let false_dir = parent.join("FalseTakes");
    fs::create_dir_all(&false_dir)?;

    let stem = orig
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "TAKE".to_owned());
    let ext = orig
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "WAV".to_owned());
    let dest_stem = if stem.ends_with("_FALSE") {
        stem
    } else {
        format!("{stem}_FALSE")
    };
    let dest = resolve_collision(&false_dir.join(format!("{dest_stem}.{ext}")));
    fs::rename(orig, &dest)?;
    Ok(dest)
}

//! The tape's files: five minutes each, the oldest go first.

use super::AlwaysRecordConfigDto;
use crate::takes::recorder_meta::{bext_from, speed_info};
use rr_bwf::{BwfWriter, IxmlMetadata, SampleFormat, TrackInfo, WavFormat, WriterConfig};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const TAPE: &str = "_AlwaysRecord";

/// Files with the name of a new segment that may be there already.
pub(super) const NAMES_TO_TRY: u32 = 100;

/// Where the tape of these settings lies.
pub fn tape_folder(cfg: &AlwaysRecordConfigDto) -> PathBuf {
    Path::new(cfg.target_dir.trim()).join(TAPE)
}

pub(super) fn open_next_segment(
    ar_dir: &Path,
    tracks: &[TrackInfo],
    sample_rate: u32,
    fps: &str,
    time_reference: u64,
) -> Result<BwfWriter, String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let fmt = WavFormat::new(tracks.len().max(1) as u16, sample_rate, SampleFormat::Pcm24)
        .map_err(|e| format!("wav fmt: {e}"))?;
    let ixml = IxmlMetadata {
        note: "Resonate Always-Record Safety Segment".into(),
        wild_track: true,
        tracks: tracks.to_vec(),
        speed: speed_info(fps, sample_rate),
        ..IxmlMetadata::default()
    };
    let mut cfg = WriterConfig::new(fmt, bext_from(0.0, time_reference), ixml);
    // Refresh the on-disk frame count every second so a rescue sees the newest audio.
    cfg.flush_interval_secs = 1;
    // The tape before this one may still be writing, in the same second.
    cfg.never_overwrite = true;
    let mut n = 0;
    loop {
        let name = match n {
            0 => format!("AR_{ts}.WAV"),
            n => format!("AR_{ts}_{n:02}.WAV"),
        };
        match BwfWriter::create(ar_dir.join(name), cfg.clone()) {
            Err(e) if e.is_name_taken() && n < NAMES_TO_TRY => n += 1,
            r => return r.map_err(|e| format!("create AR segment: {e}")),
        }
    }
}

pub fn list_ar_segments_sorted(ar_dir: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(rd) = fs::read_dir(ar_dir) else {
        return Vec::new();
    };
    let mut files: Vec<(PathBuf, u64)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_string_lossy().to_uppercase();
            if name.starts_with("AR_") && name.ends_with(".WAV") {
                let sz = e.metadata().ok()?.len();
                Some((p, sz))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

pub(super) fn measure_segments(ar_dir: &Path) -> (u64, usize) {
    let segs = list_ar_segments_sorted(ar_dir);
    let total: u64 = segs.iter().map(|(_, sz)| *sz).sum();
    (total, segs.len())
}

pub fn prune_oldest_segments(ar_dir: &Path, max_bytes: u64) -> usize {
    let segs = list_ar_segments_sorted(ar_dir);
    let mut total: u64 = segs.iter().map(|(_, sz)| *sz).sum();
    let mut removed = 0;
    for (path, sz) in segs {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(sz);
            removed += 1;
        }
    }
    removed
}

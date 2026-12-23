//! Dedicated disk-writer bridge streaming live `cpal` or Virtual/Tone frames into crash-safe
//! Polyphonic BWF `.WAV` files (`rr-bwf`) with an optional backup mirror.
//!
//! Every failure is surfaced through [`RecorderStatus`] (primary write errors, backup mirror
//! creation/write errors) so the UI can raise banners while the take is still rolling.

use rr_bwf::{resolve_collision, PolyBwfWriter, SampleFormat, WavFormat, WriterConfig};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::input_route::UNPATCHED_SRC;
use crate::recorder_meta::{build_bwf_metadata, build_roll_take_path};
use crate::types::{DriveDto, FullStateDto};

/// Queue depth between capture worker and disk writer. Chunks are ~10 ms of live audio or
/// 4096-frame pre-roll chunks, so this absorbs a full 15 s pre-roll without blocking.
const CHANNEL_CAPACITY: usize = 1024;
/// Drive WARN thresholds.
const MIN_FREE_GB_WARN: f64 = 20.0;
const MIN_REMAINING_SECS_WARN: u64 = 3600;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoragePathsDto {
    pub primary_dir: String,
    pub backup_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecordedTakeSummary {
    pub file_path: String,
    pub filename: String,
    pub frames_written: u64,
    pub duration_secs: f64,
    pub track_count: usize,
    pub sample_rate: u32,
    pub time_reference: u64,
    /// Primary file exists and was finalized without error.
    pub verified: bool,
    pub backup_path: Option<String>,
    pub backup_ok: bool,
    pub primary_error: Option<String>,
    pub backup_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecordStartParams {
    pub project: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub wild_track: bool,
    pub notes: String,
    pub fps: String,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub input_channels: usize,
    /// `(track number, name, role, source channel)`; source `UNPATCHED_SRC` = silence.
    pub armed_tracks: Vec<(u16, String, String, usize)>,
    pub utc_offset_secs: i64,
    /// User bits for iXML `UBITS` (`"12 22 26 00"`).
    pub user_bits: String,
}

/// Live health of the active (or last) recording, shared with the writer thread.
#[derive(Default)]
pub struct RecorderStatus {
    pub frames_written: AtomicU64,
    primary_error: Mutex<Option<String>>,
    backup_error: Mutex<Option<String>>,
    pending_time_ref: AtomicU64,
    time_ref_pending: AtomicBool,
}

impl RecorderStatus {
    fn set(slot: &Mutex<Option<String>>, msg: String) {
        if let Ok(mut g) = slot.lock() {
            if g.is_none() {
                *g = Some(msg);
            }
        }
    }
    fn get(slot: &Mutex<Option<String>>) -> Option<String> {
        slot.lock().ok().and_then(|g| g.clone())
    }
    pub fn primary_error(&self) -> Option<String> {
        Self::get(&self.primary_error)
    }
    pub fn backup_error(&self) -> Option<String> {
        Self::get(&self.backup_error)
    }
    fn take_pending_time_ref(&self) -> Option<u64> {
        if self.time_ref_pending.swap(false, Ordering::AcqRel) {
            Some(self.pending_time_ref.load(Ordering::Acquire))
        } else {
            None
        }
    }
}

struct ActiveRecording {
    primary_path: PathBuf,
    backup_path: Option<PathBuf>,
    filename: String,
    sample_rate: u32,
    track_count: usize,
    tx: SyncSender<Vec<f32>>,
    handle: JoinHandle<u64>,
    status: Arc<RecorderStatus>,
    time_reference: u64,
}

/// Manages configured recording directories and active Poly BWF disk-writer threads.
pub struct DiskRecorder {
    primary_dir: PathBuf,
    backup_dir: Option<PathBuf>,
    active: Option<ActiveRecording>,
}

impl Default for DiskRecorder {
    fn default() -> Self {
        Self::new()
    }
}

/// Source-channel mapping from the capture layout to the file's track layout.
struct ChannelMap {
    in_ch: usize,
    /// One entry per output track; `None` = silence (unpatched / beyond device channels).
    sources: Vec<Option<usize>>,
    identity: bool,
    clamp: bool,
}

impl ChannelMap {
    fn new(in_ch: usize, sources: &[usize], float_output: bool) -> Self {
        let in_ch = in_ch.max(1);
        let mapped: Vec<Option<usize>> = if sources.is_empty() {
            vec![None]
        } else {
            sources
                .iter()
                .map(|&s| (s != UNPATCHED_SRC && s < in_ch).then_some(s))
                .collect()
        };
        let identity =
            mapped.len() == in_ch && mapped.iter().enumerate().all(|(i, &s)| s == Some(i));
        Self {
            in_ch,
            sources: mapped,
            identity,
            // 32-bit float keeps its headroom; integer PCM is clamped to full scale.
            clamp: !float_output,
        }
    }

    fn map<'a>(&self, chunk: &'a [f32], out: &'a mut Vec<f32>) -> (&'a [f32], usize) {
        let frames = chunk.len() / self.in_ch;
        let used = &chunk[..frames * self.in_ch];
        if self.identity && !self.clamp {
            return (used, frames);
        }
        out.clear();
        out.reserve(frames * self.sources.len());
        for frame in used.chunks_exact(self.in_ch) {
            for src in &self.sources {
                let s = src.map(|c| frame[c]).unwrap_or(0.0);
                out.push(if self.clamp { s.clamp(-1.0, 1.0) } else { s });
            }
        }
        (out.as_slice(), frames)
    }
}

impl DiskRecorder {
    pub fn new() -> Self {
        Self {
            primary_dir: default_primary_dir(),
            backup_dir: None,
            active: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn storage_paths(&self) -> StoragePathsDto {
        StoragePathsDto {
            primary_dir: self.primary_dir.display().to_string(),
            backup_dir: self.backup_dir.as_ref().map(|p| p.display().to_string()),
        }
    }

    pub fn set_storage_paths(
        &mut self,
        primary_dir: String,
        backup_dir: Option<String>,
    ) -> Result<StoragePathsDto, String> {
        if self.active.is_some() {
            return Err("Live-Roll Lock: cannot change recording folders while recording".into());
        }
        let trimmed = primary_dir.trim();
        if trimmed.is_empty() {
            return Err("Primary recording directory cannot be empty".into());
        }
        let primary = PathBuf::from(trimmed);
        std::fs::create_dir_all(&primary)
            .map_err(|e| format!("Cannot access primary dir '{}': {e}", primary.display()))?;
        let backup = match backup_dir.as_deref().map(str::trim) {
            Some(b) if !b.is_empty() => {
                let bp = PathBuf::from(b);
                std::fs::create_dir_all(&bp)
                    .map_err(|e| format!("Cannot access backup dir '{}': {e}", bp.display()))?;
                Some(bp)
            }
            _ => None,
        };
        self.primary_dir = primary;
        self.backup_dir = backup;
        Ok(self.storage_paths())
    }

    /// Real drive status: free space from the OS and record time remaining at `bytes_per_sec`.
    pub fn build_drive_dtos(&self, verified_count: usize, bytes_per_sec: u64) -> Vec<DriveDto> {
        let status = self.active.as_ref().map(|a| Arc::clone(&a.status));
        let primary_err = status.as_ref().and_then(|s| s.primary_error());
        let backup_err = status.as_ref().and_then(|s| s.backup_error());
        let mut drives = vec![make_drive_dto(
            "drv-primary",
            "PRIMARY",
            "PRIMARY REC",
            &self.primary_dir,
            verified_count,
            bytes_per_sec,
            primary_err.is_some(),
        )];
        if let Some(ref backup) = self.backup_dir {
            drives.push(make_drive_dto(
                "drv-backup",
                "BACKUP",
                "MIRROR BACKUP",
                backup,
                verified_count,
                bytes_per_sec,
                backup_err.is_some(),
            ));
        }
        drives
    }

    /// `(primary, backup, file name, track count)` of the active recording.
    pub fn active_files(&self) -> Option<(String, Option<String>, String, usize)> {
        self.active.as_ref().map(|a| {
            (
                a.primary_path.display().to_string(),
                a.backup_path.as_ref().map(|p| p.display().to_string()),
                a.filename.clone(),
                a.track_count,
            )
        })
    }

    /// Health of the active recording (`None` when idle).
    pub fn active_status(&self) -> Option<Arc<RecorderStatus>> {
        self.active.as_ref().map(|a| Arc::clone(&a.status))
    }

    /// Set the BEXT `TimeReference` of the active take (applied by the writer thread).
    pub fn set_time_reference(&mut self, samples_since_midnight: u64) {
        if let Some(ref mut a) = self.active {
            a.time_reference = samples_since_midnight;
            a.status
                .pending_time_ref
                .store(samples_since_midnight, Ordering::Release);
            a.status.time_ref_pending.store(true, Ordering::Release);
        }
    }

    /// Open Primary (and optional Backup) Poly BWF `.WAV` writers on a dedicated disk thread.
    pub fn start(&mut self, params: RecordStartParams) -> Result<SyncSender<Vec<f32>>, String> {
        if self.active.is_some() {
            return Err("Disk recorder is already active".into());
        }
        if params.armed_tracks.is_empty() {
            return Err("No tracks armed — arm at least one track before recording".into());
        }
        let track_count = params.armed_tracks.len();
        let sample_rate = params.sample_rate.max(8_000);
        let sample_fmt = match params.bit_depth {
            16 => SampleFormat::Pcm16,
            32 => SampleFormat::Float32,
            _ => SampleFormat::Pcm24,
        };
        let wav_format = WavFormat::new(track_count as u16, sample_rate, sample_fmt)
            .map_err(|e| format!("Invalid WAV format: {e}"))?;
        let primary_path = build_roll_take_path(&self.primary_dir, &params);
        let filename = primary_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("TAKE.WAV")
            .to_owned();
        // Mirror keeps the primary's exact file name (only renamed if it already exists there).
        let backup_path = self.backup_dir.as_ref().map(|dir| {
            let roll_dir = primary_path
                .parent()
                .and_then(|p| p.file_name())
                .map(|r| dir.join(r))
                .unwrap_or_else(|| dir.clone());
            resolve_collision(&roll_dir.join(&filename))
        });

        let (bext, ixml) = build_bwf_metadata(&params, sample_rate, &wav_format);
        let primary_writer = PolyBwfWriter::create(
            &primary_path,
            WriterConfig::new(wav_format, bext.clone(), ixml.clone()),
        )
        .map_err(|e| format!("Failed to create '{}': {e}", primary_path.display()))?;

        let status = Arc::new(RecorderStatus::default());
        let backup_writer = match backup_path.as_ref() {
            Some(bp) => {
                match PolyBwfWriter::create(bp, WriterConfig::new(wav_format, bext, ixml)) {
                    Ok(w) => Some(w),
                    Err(e) => {
                        RecorderStatus::set(
                            &status.backup_error,
                            format!("Backup mirror not recording ('{}'): {e}", bp.display()),
                        );
                        None
                    }
                }
            }
            None => None,
        };

        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(CHANNEL_CAPACITY);
        let sink_tx = tx.clone();
        let sources: Vec<usize> = params.armed_tracks.iter().map(|t| t.3).collect();
        let map = ChannelMap::new(
            params.input_channels,
            &sources,
            sample_fmt == SampleFormat::Float32,
        );
        let thread_status = Arc::clone(&status);
        let handle = std::thread::spawn(move || {
            run_writer_loop(primary_writer, backup_writer, rx, map, &thread_status)
        });
        self.active = Some(ActiveRecording {
            primary_path,
            backup_path,
            filename,
            sample_rate,
            track_count,
            tx,
            handle,
            status,
            time_reference: 0,
        });
        Ok(sink_tx)
    }

    /// Virtual/demo signal path only (the live path is fed by the capture worker).
    pub fn try_push_frames(&self, frames: Vec<f32>) {
        if let Some(ref rec) = self.active {
            let _ = rec.tx.try_send(frames);
        }
    }

    /// Finalize active Poly BWF file(s). Caller MUST detach the live capture sink first.
    /// Write errors do not abort the stop: they are reported in the summary so the take
    /// is still logged (unverified) and the operator is warned.
    pub fn stop(&mut self) -> Result<Option<RecordedTakeSummary>, String> {
        let Some(rec) = self.active.take() else {
            return Ok(None);
        };
        drop(rec.tx);
        let frames_written = rec
            .handle
            .join()
            .map_err(|_| "Disk writer thread terminated unexpectedly".to_owned())?;
        let primary_error = rec.status.primary_error();
        let backup_error = rec.status.backup_error();
        let duration_secs = frames_written as f64 / f64::from(rec.sample_rate.max(1));
        let backup_ok =
            rec.backup_path.as_ref().is_some_and(|p| p.exists()) && backup_error.is_none();
        Ok(Some(RecordedTakeSummary {
            file_path: rec.primary_path.display().to_string(),
            filename: rec.filename,
            frames_written,
            duration_secs,
            track_count: rec.track_count,
            sample_rate: rec.sample_rate,
            time_reference: rec.time_reference,
            verified: primary_error.is_none() && rec.primary_path.exists(),
            backup_path: rec.backup_path.map(|p| p.display().to_string()),
            backup_ok,
            primary_error,
            backup_error,
        }))
    }
}

fn format_remaining(secs: u64) -> String {
    format!("{}h {:02}m", secs / 3600, (secs / 60) % 60)
}

fn make_drive_dto(
    id: &str,
    role: &str,
    label: &str,
    path: &Path,
    verified_count: usize,
    bytes_per_sec: u64,
    write_failed: bool,
) -> DriveDto {
    let accessible = path.exists() || std::fs::create_dir_all(path).is_ok();
    let space = if accessible {
        rr_storage::query_disk_space(path).ok()
    } else {
        None
    };
    let (free_gb, remaining_secs) = match space {
        Some((free, _total)) => (
            free as f64 / (1024.0 * 1024.0 * 1024.0),
            Some(free / bytes_per_sec.max(1)),
        ),
        None => (0.0, None),
    };
    let status = if write_failed || !accessible || space.is_none() {
        "FAIL"
    } else if free_gb < MIN_FREE_GB_WARN
        || remaining_secs.is_some_and(|s| s < MIN_REMAINING_SECS_WARN)
    {
        "WARN"
    } else {
        "OK"
    };
    DriveDto {
        id: id.into(),
        role: role.into(),
        label: label.into(),
        path: path.display().to_string(),
        volume_guid: format!("LOCAL-{role}"),
        free_gb: (free_gb * 10.0).round() / 10.0,
        remaining_hhmm: remaining_secs
            .map(format_remaining)
            .unwrap_or_else(|| "--".into()),
        status: status.into(),
        queue_pct: 0,
        verified_count,
    }
}

fn run_writer_loop(
    primary: PolyBwfWriter,
    backup: Option<PolyBwfWriter>,
    rx: mpsc::Receiver<Vec<f32>>,
    map: ChannelMap,
    status: &RecorderStatus,
) -> u64 {
    let mut primary = Some(primary);
    let mut backup = backup;
    let mut mapped = Vec::<f32>::new();
    let mut total_frames = 0u64;

    let apply_tr = |primary: &mut Option<PolyBwfWriter>, backup: &mut Option<PolyBwfWriter>| {
        if let Some(tr) = status.take_pending_time_ref() {
            if let Some(p) = primary.as_mut() {
                if let Err(e) = p.set_time_reference(tr) {
                    RecorderStatus::set(
                        &status.primary_error,
                        format!("Primary TimeReference: {e}"),
                    );
                }
            }
            if let Some(b) = backup.as_mut() {
                if let Err(e) = b.set_time_reference(tr) {
                    RecorderStatus::set(&status.backup_error, format!("Backup TimeReference: {e}"));
                }
            }
        }
    };

    // Keep draining even after a primary failure so the capture worker never blocks.
    while let Ok(chunk) = rx.recv() {
        apply_tr(&mut primary, &mut backup);
        let (samples, frames) = map.map(&chunk, &mut mapped);
        if frames == 0 {
            continue;
        }
        if let Some(p) = primary.as_mut() {
            match p.write_interleaved_f32(samples) {
                Ok(()) => {
                    total_frames += frames as u64;
                    status.frames_written.store(total_frames, Ordering::Relaxed);
                }
                Err(e) => {
                    RecorderStatus::set(
                        &status.primary_error,
                        format!("Primary BWF write error: {e}"),
                    );
                    if let Some(p) = primary.take() {
                        let _ = p.finalize();
                    }
                }
            }
        }
        if let Some(b) = backup.as_mut() {
            if let Err(e) = b.write_interleaved_f32(samples) {
                RecorderStatus::set(
                    &status.backup_error,
                    format!("Backup mirror write error: {e}"),
                );
                if let Some(b) = backup.take() {
                    let _ = b.finalize();
                }
            }
        }
    }
    apply_tr(&mut primary, &mut backup);
    if let Some(p) = primary {
        if let Err(e) = p.finalize() {
            RecorderStatus::set(
                &status.primary_error,
                format!("Primary BWF finalize error: {e}"),
            );
        }
    }
    if let Some(b) = backup {
        if let Err(e) = b.finalize() {
            RecorderStatus::set(
                &status.backup_error,
                format!("Backup mirror finalize error: {e}"),
            );
        }
    }
    total_frames
}

/// Build recording parameters from the cart state. `live` = Some((channels, sample_rate))
/// when a hardware stream is running; otherwise the virtual signal (one channel per armed
/// track, in order) is recorded.
pub fn build_start_params(
    state: &FullStateDto,
    live: Option<(usize, u32)>,
    utc_offset_secs: i64,
) -> RecordStartParams {
    let armed: Vec<(u16, String, String, usize)> = state
        .tracks
        .iter()
        .filter(|t| t.armed && !t.ltc_channel)
        .enumerate()
        .map(|(i, t)| {
            let src = match live {
                Some(_) => t.input_source.unwrap_or(UNPATCHED_SRC),
                None => i,
            };
            (t.number as u16, t.name.clone(), t.role.clone(), src)
        })
        .collect();
    let (input_channels, sample_rate) = match live {
        Some((ch, sr)) if ch > 0 && sr >= 8_000 => (ch, sr),
        _ => (armed.len().max(1), state.sample_rate),
    };
    RecordStartParams {
        project: state.project.clone(),
        roll: state.roll.clone(),
        scene: state.scene.clone(),
        take: state.take,
        wild_track: state.wild_armed,
        notes: state.notes.clone(),
        fps: state.fps.clone(),
        sample_rate,
        bit_depth: state.bit_depth,
        input_channels,
        armed_tracks: armed,
        utc_offset_secs,
        user_bits: state.user_bits.clone(),
    }
}

/// Bytes per second written per drive for the given format.
pub fn bytes_per_sec(sample_rate: u32, bit_depth: u16, tracks: usize) -> u64 {
    let bytes = match bit_depth {
        16 => 2,
        32 => 4,
        _ => 3,
    };
    u64::from(sample_rate) * bytes * tracks.max(1) as u64
}

/// Portable bundles (with `portable.flag` beside the app) record next to the app; installed
/// builds record to the user's Documents — never into the install folder (e.g. `/usr/bin`).
fn default_primary_dir() -> PathBuf {
    // Unit tests must never read or write the developer's real recordings folder.
    // Each engine gets its own, so tests running side by side do not share a session.
    if cfg!(test) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        return std::env::temp_dir().join(format!("rr-test-default-{}-{n}", std::process::id()));
    }
    if let Some(parent) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|dir| dir.join(rr_storage::PORTABLE_FLAG_FILENAME).is_file())
    {
        let candidate = parent.join("ResonateRecordings");
        if std::fs::create_dir_all(&candidate).is_ok() {
            return candidate;
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let docs = PathBuf::from(home)
            .join("Documents")
            .join("ResonateRecordings");
        if std::fs::create_dir_all(&docs).is_ok() {
            return docs;
        }
    }
    std::env::temp_dir().join("ResonateRecordings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_map_routes_unpatched_and_out_of_range_to_silence() {
        let map = ChannelMap::new(2, &[1, UNPATCHED_SRC, 5], false);
        let mut out = Vec::new();
        let (s, frames) = map.map(&[0.1, 0.2, 0.3, 2.0], &mut out);
        assert_eq!(frames, 2);
        assert_eq!(s, &[0.2, 0.0, 0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn float_output_keeps_headroom() {
        let map = ChannelMap::new(1, &[0], true);
        let mut out = Vec::new();
        let (s, _) = map.map(&[1.5, -2.0], &mut out);
        assert_eq!(s, &[1.5, -2.0]);
        let map16 = ChannelMap::new(1, &[0], false);
        let (s, _) = map16.map(&[1.5, -2.0], &mut out);
        assert_eq!(s, &[1.0, -1.0]);
    }

    #[test]
    fn backup_failure_is_reported_and_names_match() {
        let base = std::env::temp_dir().join(format!("rr-rec-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let mut rec = DiskRecorder::new();
        // Backup "dir" is a regular file -> mirror creation fails and must be reported.
        let primary = base.join("primary");
        std::fs::create_dir_all(&primary).expect("mkdir");
        let blocker = base.join("blocker");
        std::fs::write(&blocker, b"x").expect("write");
        rec.primary_dir = primary.clone();
        rec.backup_dir = Some(blocker.clone());
        let params = RecordStartParams {
            project: "P".into(),
            roll: "R1".into(),
            scene: "1".into(),
            take: 1,
            wild_track: false,
            notes: String::new(),
            fps: "25".into(),
            sample_rate: 48_000,
            bit_depth: 24,
            input_channels: 2,
            armed_tracks: vec![
                (1, "A".into(), "ISO".into(), 0),
                (2, "B".into(), "ISO".into(), 1),
            ],
            utc_offset_secs: 0,
            user_bits: "12 22 26 00".into(),
        };
        let tx = rec.start(params).expect("start");
        rec.set_time_reference(4_800_000);
        tx.send(vec![0.1; 2 * 4800]).expect("send");
        drop(tx);
        let s = rec.stop().expect("stop").expect("summary");
        assert!(s.verified);
        assert_eq!(s.frames_written, 4800);
        assert!(!s.backup_ok);
        assert!(s.backup_error.is_some());
        let meta = rr_bwf::read_metadata(&s.file_path).expect("meta");
        assert_eq!(meta.bext.map(|b| b.time_reference), Some(4_800_000));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn refuses_to_record_with_nothing_armed() {
        let mut rec = DiskRecorder::new();
        let params = RecordStartParams {
            project: "P".into(),
            roll: "R1".into(),
            scene: "1".into(),
            take: 1,
            wild_track: false,
            notes: String::new(),
            fps: "25".into(),
            sample_rate: 48_000,
            bit_depth: 24,
            input_channels: 2,
            armed_tracks: vec![],
            utc_offset_secs: 0,
            user_bits: "12 22 26 00".into(),
        };
        assert!(rec.start(params).is_err());
    }
}

//! Dedicated non-blocking disk-writer bridge streaming live `cpal` or Virtual/Tone frames
//! into crash-safe 24-bit Polyphonic BWF `.WAV` files (`rr-bwf`) with optional backup mirror.

use rr_bwf::{PolyBwfWriter, SampleFormat, WavFormat, WriterConfig};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;

use crate::recorder_meta::{build_bwf_metadata, build_roll_take_path};
use crate::types::{DriveDto, FullStateDto};

const CHANNEL_CAPACITY: usize = 256;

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
    pub verified: bool,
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
    pub tc_start: String,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub input_channels: usize,
    pub armed_tracks: Vec<(u16, String, String, usize)>,
}

struct ActiveRecording {
    primary_path: PathBuf,
    filename: String,
    sample_rate: u32,
    track_count: usize,
    tx: SyncSender<Vec<f32>>,
    handle: JoinHandle<Result<u64, String>>,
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

impl DiskRecorder {
    pub fn new() -> Self {
        Self {
            primary_dir: default_primary_dir(),
            backup_dir: None,
            active: None,
        }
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

    pub fn build_drive_dtos(&self, verified_count: usize) -> Vec<DriveDto> {
        let mut drives = vec![make_drive_dto(
            "drv-primary",
            "PRIMARY",
            "PRIMARY REC",
            &self.primary_dir,
            verified_count,
        )];
        if let Some(ref backup) = self.backup_dir {
            drives.push(make_drive_dto(
                "drv-backup",
                "BACKUP",
                "MIRROR BACKUP",
                backup,
                verified_count,
            ));
        }
        drives
    }

    /// Open Primary (and optional Backup) Poly BWF `.WAV` writers on a dedicated disk thread.
    pub fn start(&mut self, params: RecordStartParams) -> Result<SyncSender<Vec<f32>>, String> {
        if self.active.is_some() {
            return Err("Disk recorder is already active".into());
        }
        let track_count = params.armed_tracks.len().max(1);
        let sample_rate = params.sample_rate.max(8_000);
        let sample_fmt = match params.bit_depth {
            16 => SampleFormat::Pcm16,
            32 => SampleFormat::Float32,
            _ => SampleFormat::Pcm24,
        };
        let wav_format = WavFormat::new(track_count as u16, sample_rate, sample_fmt)
            .map_err(|e| format!("Invalid WAV format: {e}"))?;
        let primary_path = build_roll_take_path(&self.primary_dir, &params);
        let backup_path = self
            .backup_dir
            .as_ref()
            .map(|dir| build_roll_take_path(dir, &params));
        let filename = primary_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("TAKE.WAV")
            .to_owned();

        let (bext, ixml) = build_bwf_metadata(&params, sample_rate, &wav_format);
        let primary_writer = PolyBwfWriter::create(
            &primary_path,
            WriterConfig::new(wav_format, bext.clone(), ixml.clone()),
        )
        .map_err(|e| format!("Failed to create '{}': {e}", primary_path.display()))?;
        let backup_writer = backup_path.as_ref().and_then(|bp| {
            PolyBwfWriter::create(bp, WriterConfig::new(wav_format, bext, ixml)).ok()
        });

        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(CHANNEL_CAPACITY);
        let sink_tx = tx.clone();
        let in_ch = params.input_channels.max(1);
        let sources: Vec<usize> = if params.armed_tracks.is_empty() {
            vec![0]
        } else {
            params.armed_tracks.iter().map(|t| t.3).collect()
        };
        let handle = std::thread::spawn(move || {
            run_writer_loop(primary_writer, backup_writer, rx, in_ch, &sources)
        });
        self.active = Some(ActiveRecording {
            primary_path,
            filename,
            sample_rate,
            track_count,
            tx,
            handle,
        });
        Ok(sink_tx)
    }

    pub fn try_push_frames(&self, frames: Vec<f32>) {
        if let Some(ref rec) = self.active {
            let _ = rec.tx.try_send(frames);
        }
    }

    /// Finalize active Poly BWF file(s). Caller MUST detach `LiveAudioSession` sink first.
    pub fn stop(&mut self) -> Result<Option<RecordedTakeSummary>, String> {
        let Some(rec) = self.active.take() else {
            return Ok(None);
        };
        drop(rec.tx);
        let frames_written = match rec.handle.join() {
            Ok(Ok(frames)) => frames,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("Disk writer thread terminated unexpectedly".into()),
        };
        let duration_secs = frames_written as f64 / f64::from(rec.sample_rate.max(1));
        Ok(Some(RecordedTakeSummary {
            file_path: rec.primary_path.display().to_string(),
            filename: rec.filename,
            frames_written,
            duration_secs,
            track_count: rec.track_count,
            verified: rec.primary_path.exists(),
        }))
    }
}

fn make_drive_dto(
    id: &str,
    role: &str,
    label: &str,
    path: &Path,
    verified_count: usize,
) -> DriveDto {
    let ok = path.exists() || std::fs::create_dir_all(path).is_ok();
    DriveDto {
        id: id.into(),
        role: role.into(),
        label: label.into(),
        path: path.display().to_string(),
        volume_guid: format!("LOCAL-{role}"),
        free_gb: 256.0,
        remaining_hhmm: "48h 00m".into(),
        status: if ok { "OK" } else { "WARN" }.into(),
        queue_pct: 0,
        verified_count,
    }
}

fn run_writer_loop(
    mut primary: PolyBwfWriter,
    mut backup: Option<PolyBwfWriter>,
    rx: mpsc::Receiver<Vec<f32>>,
    in_ch: usize,
    sources: &[usize],
) -> Result<u64, String> {
    let out_ch = sources.len().max(1);
    let any_direct = sources.iter().any(|&src| src < in_ch);
    let mut mapped = Vec::<f32>::new();
    let mut total_frames = 0u64;

    while let Ok(chunk) = rx.recv() {
        let frames = chunk.len() / in_ch;
        if frames == 0 {
            continue;
        }
        let samples: &[f32] = if in_ch == out_ch && sources.iter().enumerate().all(|(i, &s)| i == s)
        {
            &chunk[..frames * in_ch]
        } else {
            mapped.clear();
            mapped.reserve(frames * out_ch);
            for frame in chunk.chunks_exact(in_ch) {
                for &src in sources {
                    let s = if src == crate::input_route::UNPATCHED_SRC {
                        0.0
                    } else if src < in_ch {
                        frame[src]
                    } else if !any_direct {
                        frame[src % in_ch]
                    } else {
                        0.0
                    };
                    mapped.push(s.clamp(-1.0, 1.0));
                }
            }
            &mapped
        };
        primary
            .write_interleaved_f32(samples)
            .map_err(|e| format!("Primary BWF write error: {e}"))?;
        if let Some(ref mut b) = backup {
            let _ = b.write_interleaved_f32(samples);
        }
        total_frames += frames as u64;
    }
    primary
        .finalize()
        .map_err(|e| format!("Primary BWF finalize error: {e}"))?;
    if let Some(b) = backup {
        let _ = b.finalize();
    }
    Ok(total_frames)
}

pub fn build_start_params(
    state: &FullStateDto,
    live_active: bool,
    live_channels: usize,
    live_sample_rate: u32,
) -> RecordStartParams {
    let mut armed: Vec<(u16, String, String, usize)> = state
        .tracks
        .iter()
        .filter(|t| t.armed && !t.ltc_channel)
        .map(|t| {
            (
                t.number as u16,
                t.name.clone(),
                t.role.clone(),
                t.input_source.unwrap_or(crate::input_route::UNPATCHED_SRC),
            )
        })
        .collect();
    if armed.is_empty() {
        armed.push((1, "MIX L".into(), "MIX".into(), 0));
        armed.push((2, "MIX R".into(), "MIX".into(), 1));
    }
    let sample_rate = if live_active && live_sample_rate >= 8_000 {
        live_sample_rate
    } else {
        state.sample_rate
    };
    let input_channels = if live_active && live_channels > 0 {
        live_channels
    } else {
        armed.len()
    };
    RecordStartParams {
        project: state.project.clone(),
        roll: state.roll.clone(),
        scene: state.scene.clone(),
        take: state.take,
        wild_track: state.wild_armed,
        notes: state.notes.clone(),
        fps: state.fps.clone(),
        tc_start: state.timecode.clone(),
        sample_rate,
        bit_depth: state.bit_depth,
        input_channels,
        armed_tracks: armed,
    }
}

fn default_primary_dir() -> PathBuf {
    if let Some(parent) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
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

//! Per-drive continuous Always-Record ("Black-Box") safety tape engine with:
//! - Selectable target drive/folder (Primary, Backup, or dedicated scratch drive)
//! - User-configurable rolling GB space quota + 20 GB minimum free-space safety floor
//! - Selectable channel scope: Mix L/R only, All Armed tracks, or Custom track selection
//! - 1-click "Rescue Missed Take" stitching into a clean Poly BWF/iXML take.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rr_bwf::{
    BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig,
};
use rr_storage::query_disk_space;
use serde::{Deserialize, Serialize};

use crate::types::{FullStateDto, TakeDto};

const MIN_FREE_GB_SAFETY_FLOOR: f64 = 20.0;
const SEGMENT_SECS: u64 = 300; // 5-minute rolling safety segments

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlwaysRecordTrackMode {
    MixOnly,
    ArmedTracks,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlwaysRecordConfigDto {
    pub enabled: bool,
    pub target_dir: String,
    pub max_gb: f64,
    pub track_mode: AlwaysRecordTrackMode,
    pub custom_track_indices: Vec<usize>,
}

impl Default for AlwaysRecordConfigDto {
    fn default() -> Self {
        Self {
            enabled: false,
            target_dir: String::new(),
            max_gb: 25.0,
            track_mode: AlwaysRecordTrackMode::MixOnly,
            custom_track_indices: vec![0, 1],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlwaysRecordStatusDto {
    pub active: bool,
    pub target_dir: String,
    pub used_gb: f64,
    pub max_gb: f64,
    pub segment_count: usize,
    pub paused_low_space: bool,
    pub status_message: String,
}

pub struct AlwaysRecordEngine {
    pub config: AlwaysRecordConfigDto,
    stop_tx: Option<mpsc::Sender<()>>,
    paused_low_space: Arc<Mutex<bool>>,
    status_message: Arc<Mutex<String>>,
}

impl Default for AlwaysRecordEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AlwaysRecordEngine {
    pub fn new() -> Self {
        Self {
            config: AlwaysRecordConfigDto::default(),
            stop_tx: None,
            paused_low_space: Arc::new(Mutex::new(false)),
            status_message: Arc::new(Mutex::new("Always-Record OFF".into())),
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Ok(mut m) = self.status_message.lock() {
            *m = "Always-Record OFF".into();
        }
    }

    /// Resolve which 0-based track indices should be captured based on the user's mode.
    pub fn resolve_selected_channels(&self, state: &FullStateDto) -> Vec<usize> {
        let mut indices: Vec<usize> = match self.config.track_mode {
            AlwaysRecordTrackMode::MixOnly => vec![0, 1],
            AlwaysRecordTrackMode::ArmedTracks => state
                .tracks
                .iter()
                .filter(|t| t.armed && !t.ltc_channel)
                .map(|t| t.index)
                .collect(),
            AlwaysRecordTrackMode::Custom => self
                .config
                .custom_track_indices
                .iter()
                .copied()
                .filter(|&idx| idx < state.tracks.len())
                .collect(),
        };
        if indices.is_empty() {
            indices.push(0);
        }
        indices
    }

    /// Start background rolling BWF writer if enabled and target_dir is set; returns non-blocking sink.
    pub fn configure_and_start(
        &mut self,
        cfg: AlwaysRecordConfigDto,
        state: &FullStateDto,
        source_channels: usize,
        sample_rate: u32,
    ) -> Result<Option<SyncSender<Vec<f32>>>, String> {
        self.stop();
        let mut clean = cfg;
        clean.max_gb = clean.max_gb.clamp(1.0, 2000.0);
        self.config = clean;

        if !self.config.enabled || self.config.target_dir.trim().is_empty() {
            return Ok(None);
        }

        let ar_dir = PathBuf::from(self.config.target_dir.trim()).join("_AlwaysRecord");
        fs::create_dir_all(&ar_dir).map_err(|e| format!("create _AlwaysRecord dir: {e}"))?;

        let selected_ch = self.resolve_selected_channels(state);
        let max_bytes = (self.config.max_gb * 1024.0 * 1024.0 * 1024.0) as u64;
        let src_ch = source_channels.max(1);
        let sr = sample_rate.max(8_000);
        let start_tc_ref =
            crate::always_record_rescue::parse_tc_to_samples(&state.timecode, sr, &state.fps)
                .unwrap_or(0);
        let mut written_total_frames: u64 = 0;

        let (audio_tx, audio_rx) = mpsc::sync_channel::<Vec<f32>>(128);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let paused_flag = Arc::clone(&self.paused_low_space);
        let status_msg = Arc::clone(&self.status_message);

        if let Ok(mut m) = status_msg.lock() {
            *m = format!(
                "ARMED ({}ch, cap {:.0} GB) → {}",
                selected_ch.len(),
                self.config.max_gb,
                ar_dir.display()
            );
        }

        std::thread::spawn(move || {
            let mut writer: Option<BwfWriter> = None;
            let mut seg_frames: u64 = 0;
            let seg_limit_frames = SEGMENT_SECS * u64::from(sr);
            let mut out_buf: Vec<f32> = Vec::with_capacity(4096);

            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                match audio_rx.recv_timeout(std::time::Duration::from_millis(200)) {
                    Ok(chunk) => {
                        if writer.is_none() {
                            if let Ok(space) = query_disk_space(&ar_dir) {
                                let free_gb = space.0 as f64 / (1024.0 * 1024.0 * 1024.0);
                                if free_gb < MIN_FREE_GB_SAFETY_FLOOR {
                                    if let Ok(mut p) = paused_flag.lock() {
                                        *p = true;
                                    }
                                    if let Ok(mut m) = status_msg.lock() {
                                        *m = format!("PAUSED — Drive free space {free_gb:.1} GB < 20 GB safety floor");
                                    }
                                    continue;
                                }
                            }
                            if let Ok(mut p) = paused_flag.lock() {
                                *p = false;
                            }
                            let _ = prune_oldest_segments(&ar_dir, max_bytes);
                            writer = open_next_segment(
                                &ar_dir,
                                selected_ch.len() as u16,
                                sr,
                                start_tc_ref.saturating_add(written_total_frames),
                            )
                            .ok();
                            seg_frames = 0;
                        }

                        if let Some(ref mut w) = writer {
                            out_buf.clear();
                            for frame in chunk.chunks_exact(src_ch) {
                                for &ch_idx in &selected_ch {
                                    out_buf.push(frame.get(ch_idx).copied().unwrap_or(0.0));
                                }
                            }
                            if w.write_interleaved_f32(&out_buf).is_ok() {
                                let added = (out_buf.len() / selected_ch.len().max(1)) as u64;
                                seg_frames += added;
                                written_total_frames += added;
                            }
                            if seg_frames >= seg_limit_frames {
                                if let Some(done) = writer.take() {
                                    let _ = done.finalize();
                                }
                                let _ = prune_oldest_segments(&ar_dir, max_bytes);
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            if let Some(done) = writer.take() {
                let _ = done.finalize();
            }
        });

        self.stop_tx = Some(stop_tx);
        Ok(Some(audio_tx))
    }

    pub fn status(&self) -> AlwaysRecordStatusDto {
        let ar_dir = PathBuf::from(self.config.target_dir.trim()).join("_AlwaysRecord");
        let (used_bytes, count) = measure_segments(&ar_dir);
        AlwaysRecordStatusDto {
            active: self.config.enabled && self.stop_tx.is_some(),
            target_dir: self.config.target_dir.clone(),
            used_gb: used_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
            max_gb: self.config.max_gb,
            segment_count: count,
            paused_low_space: self.paused_low_space.lock().map(|g| *g).unwrap_or(false),
            status_message: self
                .status_message
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default(),
        }
    }
}

fn open_next_segment(
    ar_dir: &Path,
    channels: u16,
    sample_rate: u32,
    time_reference: u64,
) -> Result<BwfWriter, String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = rr_bwf::resolve_collision(&ar_dir.join(format!("AR_{ts}.WAV")));
    let fmt = WavFormat::new(channels.max(1), sample_rate, SampleFormat::Pcm24)
        .map_err(|e| format!("wav fmt: {e}"))?;
    let ixml = IxmlMetadata {
        note: "Resonate Always-Record Safety Segment".into(),
        wild_track: true,
        ..IxmlMetadata::default()
    };
    BwfWriter::create(
        &path,
        WriterConfig::new(
            fmt,
            BextChunk {
                time_reference,
                ..BextChunk::default()
            },
            ixml,
        ),
    )
    .map_err(|e| format!("create AR segment: {e}"))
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

fn measure_segments(ar_dir: &Path) -> (u64, usize) {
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

/// Rescue the last `duration_secs` from Always-Record segments (or live RAM ring fallback)
/// into a clean Poly BWF/iXML take inside `<primary_dir>/<roll>/`.
pub fn rescue_missed_take_to_roll(
    ar_target_dir: &str,
    live_ram_buf: &[f32],
    live_ch: usize,
    live_sr: u32,
    duration_secs: u32,
    state: &FullStateDto,
    primary_dir: &Path,
) -> Result<TakeDto, String> {
    let mut samples: Vec<f32> = Vec::new();
    let mut channels = live_ch.max(1) as u16;
    let mut sample_rate = live_sr.max(8_000);

    // 1. Prefer newest Always-Record segment on disk if present
    let ar_dir = PathBuf::from(ar_target_dir.trim()).join("_AlwaysRecord");
    let segs = list_ar_segments_sorted(&ar_dir);
    if let Some((latest_seg, _)) = segs.last() {
        if let Ok(mut reader) = BwfReader::open(latest_seg) {
            channels = reader.metadata().format.channels.max(1);
            sample_rate = reader.metadata().format.sample_rate.max(8_000);
            let want_frames = u64::from(duration_secs) * u64::from(sample_rate);
            let total = reader.metadata().frame_count;
            let start = total.saturating_sub(want_frames);
            let _ = reader.seek_frame(start);
            let _ = reader.read_frames_f32((total - start) as usize, &mut samples);
        }
    }

    // 2. Fallback to live RAM ring buffer (or 2s silent marker if neither was active)
    if samples.is_empty() {
        if !live_ram_buf.is_empty() {
            samples.extend_from_slice(live_ram_buf);
        } else {
            channels = 2;
            sample_rate = state.sample_rate.max(48_000);
            samples = vec![0.0_f32; sample_rate as usize * 2 * 2];
        }
    }

    let roll_dir = primary_dir.join(&state.roll);
    fs::create_dir_all(&roll_dir).map_err(|e| format!("mkdir roll dir: {e}"))?;
    let fname = format!(
        "{}_T{:02}_RESCUE.WAV",
        rr_bwf::sanitize_component(&state.scene),
        state.take
    );
    let wav_path = rr_bwf::resolve_collision(&roll_dir.join(&fname));

    let fmt = WavFormat::new(channels, sample_rate, SampleFormat::Pcm24)
        .map_err(|e| format!("wav fmt: {e}"))?;
    let ixml = IxmlMetadata {
        project: state.project.clone(),
        scene: state.scene.clone(),
        take: format!("{:02}", state.take),
        tape: state.roll.clone(),
        wild_track: true,
        note: format!("RESCUED MISSED TAKE ({duration_secs}s Always-Record)"),
        ..IxmlMetadata::default()
    };
    let mut writer = BwfWriter::create(
        &wav_path,
        WriterConfig::new(fmt, BextChunk::default(), ixml),
    )
    .map_err(|e| format!("create rescue WAV: {e}"))?;
    writer
        .write_interleaved_f32(&samples)
        .map_err(|e| format!("write rescue frames: {e}"))?;
    let frames = writer.frames_written();
    writer
        .finalize()
        .map_err(|e| format!("finalize rescue WAV: {e}"))?;

    let dur_secs = frames as f64 / f64::from(sample_rate);
    let mins = (dur_secs as u64) / 60;
    let secs = (dur_secs as u64) % 60;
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
        tc_start: state.timecode.clone(),
        duration_secs: dur_secs,
        duration_tc: format!("00:{mins:02}:{secs:02}"),
        track_count: usize::from(channels),
        circled: false,
        wild_track: true,
        false_take: false,
        notes: format!("RESCUED MISSED TAKE ({duration_secs}s)"),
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

    #[test]
    fn prunes_oldest_segments_and_rescues_missed_take_to_roll() {
        let dir = std::env::temp_dir().join(format!("rr-ar-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let ar_dir = dir.join("_AlwaysRecord");
        fs::create_dir_all(&ar_dir).expect("mkdir");

        // Create two small valid AR segments
        for name in ["AR_1000.WAV", "AR_2000.WAV"] {
            let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
            let mut w = BwfWriter::create(
                ar_dir.join(name),
                WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default()),
            )
            .expect("create");
            w.write_interleaved_f32(&[0.2_f32; 9600]).expect("write");
            w.finalize().expect("finalize");
        }

        let segs = list_ar_segments_sorted(&ar_dir);
        assert_eq!(segs.len(), 2);
        // Set cap smaller than 2 segments -> oldest (AR_1000.WAV) pruned
        let removed = prune_oldest_segments(&ar_dir, segs[1].1 + 64);
        assert_eq!(removed, 1);
        assert_eq!(list_ar_segments_sorted(&ar_dir).len(), 1);

        let engine = DesktopEngine::new();
        let rescued = rescue_missed_take_to_roll(
            dir.to_str().expect("str"),
            &[],
            2,
            48_000,
            60,
            &engine.state,
            &dir,
        )
        .expect("rescue");
        assert!(rescued.filename.contains("RESCUE"));
        assert!(Path::new(rescued.file_path.as_deref().unwrap_or("")).is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}

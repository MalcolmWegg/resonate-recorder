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
    BwfWriter, IxmlMetadata, SampleFormat, TrackFunction, TrackInfo, WavFormat, WriterConfig,
};
use rr_storage::query_disk_space;
use serde::{Deserialize, Serialize};

use crate::audio_io::ArChunk;
use crate::recorder_meta::{bext_from, speed_info};
use crate::tc_clock::{parse_frame_rate, tc_day_samples};
use crate::types::FullStateDto;

const MIN_FREE_GB_SAFETY_FLOOR: f64 = 20.0;
const SEGMENT_SECS: u64 = 300; // 5-minute rolling safety segments

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlwaysRecordTrackMode {
    MixOnly,
    ArmedTracks,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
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
    /// Why nothing reaches the drive although the tape is on.
    fault: Arc<Mutex<Option<String>>>,
    /// (track, input) of every channel on the tape, as it was started.
    layout: Vec<(usize, Option<usize>)>,
    min_free_gb: f64,
}

fn say(slot: &Mutex<Option<String>>, what: Option<String>) {
    if let Ok(mut s) = slot.lock() {
        *s = what;
    }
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
            fault: Arc::default(),
            layout: Vec::new(),
            min_free_gb: MIN_FREE_GB_SAFETY_FLOOR,
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        self.fault = Arc::default();
        if let Ok(mut m) = self.status_message.lock() {
            *m = "Always-Record OFF".into();
        }
        if let Ok(mut p) = self.paused_low_space.lock() {
            *p = false;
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

    /// Track -> hardware input through the patchbay (same as the recorder); unpatched = silence.
    fn resolve_layout(&self, state: &FullStateDto) -> Vec<(usize, Option<usize>)> {
        self.resolve_selected_channels(state)
            .into_iter()
            .map(|i| (i, state.tracks.get(i).and_then(|t| t.input_source)))
            .collect()
    }

    /// The tape is running, but the operator has armed or patched something since it started.
    pub fn is_behind(&self, state: &FullStateDto) -> bool {
        self.stop_tx.is_some() && self.resolve_layout(state) != self.layout
    }

    /// Why the tape is not recording although it is switched on.
    pub fn fault(&self) -> Option<String> {
        if !self.config.enabled {
            return None;
        }
        if self.paused_low_space.lock().is_ok_and(|p| *p) {
            return self.status_message.lock().ok().map(|m| m.clone());
        }
        self.fault.lock().ok().and_then(|f| f.clone())
    }

    /// Start background rolling BWF writer if enabled and target_dir is set; returns non-blocking sink.
    pub fn configure_and_start(
        &mut self,
        cfg: AlwaysRecordConfigDto,
        state: &FullStateDto,
        source_channels: usize,
        sample_rate: u32,
        tr_anchor: (u64, u64),
    ) -> Result<Option<SyncSender<ArChunk>>, String> {
        self.stop();
        let mut clean = cfg;
        clean.max_gb = clean.max_gb.clamp(1.0, 2000.0);
        self.config = clean;

        if !self.config.enabled || self.config.target_dir.trim().is_empty() {
            return Ok(None);
        }

        let ar_dir = tape_folder(&self.config);

        self.layout = self.resolve_layout(state);
        let (selected_ch, sources): (Vec<usize>, Vec<Option<usize>>) =
            self.layout.iter().copied().unzip();
        // Named like the cart, so a rescued take says which mic is on which channel.
        let names: Vec<TrackInfo> = (1u16..)
            .zip(&selected_ch)
            .map(|(n, &i)| TrackInfo {
                channel_index: n,
                interleave_index: n,
                name: state
                    .tracks
                    .get(i)
                    .map_or_else(|| format!("TRACK {}", i + 1), |t| t.name.clone()),
                function: state
                    .tracks
                    .get(i)
                    .map_or(TrackFunction::Iso, |t| TrackFunction::parse(&t.role)),
            })
            .collect();
        let min_free_gb = self.min_free_gb;
        let fps = state.fps.clone();
        let max_bytes = (self.config.max_gb * 1024.0 * 1024.0 * 1024.0) as u64;
        let src_ch = source_channels.max(1);
        let sr = sample_rate.max(8_000);
        // `tr_anchor` = (absolute capture frame, its TimeReference); every segment's BEXT
        // TimeReference is derived from it so dropped blocks never shift timecode.
        let (anchor_abs, anchor_tr) = tr_anchor;
        let day = i128::from(tc_day_samples(parse_frame_rate(&state.fps), sr));
        let tr_at = move |abs: u64| -> u64 {
            (i128::from(anchor_tr) + i128::from(abs) - i128::from(anchor_abs)).rem_euclid(day)
                as u64
        };

        let (audio_tx, audio_rx) = mpsc::sync_channel::<ArChunk>(128);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let paused_flag = Arc::clone(&self.paused_low_space);
        let status_msg = Arc::clone(&self.status_message);
        let fault = Arc::clone(&self.fault);
        let armed = format!(
            "ARMED ({}ch, cap {:.0} GB) → {}",
            selected_ch.len(),
            self.config.max_gb,
            ar_dir.display()
        );

        if let Ok(mut m) = status_msg.lock() {
            m.clone_from(&armed);
        }
        // The engine is locked here, and a drive that hangs must not hold up REC and STOP.
        std::thread::spawn(move || {
            crate::fast_thread::for_disk();
            if let Err(e) = fs::create_dir_all(&ar_dir) {
                say(&fault, Some(format!("create _AlwaysRecord dir: {e}")));
            }
            // Report the real state immediately instead of "ARMED" until the first block arrives.
            if let Ok(space) = query_disk_space(&ar_dir) {
                let free_gb = space.0 as f64 / (1024.0 * 1024.0 * 1024.0);
                if free_gb < min_free_gb {
                    if let Ok(mut p) = paused_flag.lock() {
                        *p = true;
                    }
                    if let Ok(mut m) = status_msg.lock() {
                        *m = format!(
                            "PAUSED — Drive free space {free_gb:.1} GB < {min_free_gb:.0} GB safety floor (protects the take drive)"
                        );
                    }
                }
            }
            let mut writer: Option<BwfWriter> = None;
            let mut seg_frames: u64 = 0;
            let seg_limit_frames = SEGMENT_SECS * u64::from(sr);
            let mut out_buf: Vec<f32> = Vec::with_capacity(4096);
            let mut expected_abs: Option<u64> = None;
            let mut failing = false;
            let mut stopping = false;

            loop {
                // Whatever is still queued belongs to this segment: write it before letting go.
                stopping = stopping || stop_rx.try_recv().is_ok();
                let next = if stopping {
                    audio_rx
                        .try_recv()
                        .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                } else {
                    audio_rx.recv_timeout(std::time::Duration::from_millis(200))
                };
                match next {
                    Ok(ArChunk {
                        abs_frame,
                        samples: chunk,
                    }) => {
                        // A gap (dropped block or low-space pause) closes the segment so the
                        // next one starts with a correct TimeReference.
                        if expected_abs.is_some_and(|e| e != abs_frame) {
                            if let Some(done) = writer.take() {
                                let _ = done.finalize();
                            }
                        }
                        expected_abs = None;
                        if writer.is_none() {
                            if let Ok(space) = query_disk_space(&ar_dir) {
                                let free_gb = space.0 as f64 / (1024.0 * 1024.0 * 1024.0);
                                if free_gb < min_free_gb {
                                    if let Ok(mut p) = paused_flag.lock() {
                                        *p = true;
                                    }
                                    if let Ok(mut m) = status_msg.lock() {
                                        *m = format!("PAUSED — Drive free space {free_gb:.1} GB < {min_free_gb:.0} GB safety floor (protects the take drive)");
                                    }
                                    continue;
                                }
                            }
                            if let Ok(mut p) = paused_flag.lock() {
                                if std::mem::take(&mut *p) {
                                    if let Ok(mut m) = status_msg.lock() {
                                        m.clone_from(&armed);
                                    }
                                }
                            }
                            let _ = prune_oldest_segments(&ar_dir, max_bytes);
                            writer = match open_next_segment(
                                &ar_dir,
                                &names,
                                sr,
                                &fps,
                                tr_at(abs_frame),
                            ) {
                                Ok(w) => Some(w),
                                Err(e) => {
                                    say(&fault, Some(e));
                                    failing = true;
                                    None
                                }
                            };
                            seg_frames = 0;
                        }

                        if let Some(ref mut w) = writer {
                            out_buf.clear();
                            for frame in chunk.chunks_exact(src_ch) {
                                for src in &sources {
                                    out_buf.push(
                                        src.and_then(|c| frame.get(c).copied()).unwrap_or(0.0),
                                    );
                                }
                            }
                            let wrote = w.write_interleaved_f32(&out_buf);
                            if let Err(e) = wrote {
                                say(&fault, Some(format!("write to {}: {e}", ar_dir.display())));
                                failing = true;
                                if let Some(done) = writer.take() {
                                    let _ = done.finalize();
                                }
                            } else {
                                let added = (out_buf.len() / selected_ch.len().max(1)) as u64;
                                seg_frames += added;
                                expected_abs = Some(abs_frame + added);
                                if std::mem::take(&mut failing) {
                                    say(&fault, None);
                                }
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

    /// Everything but what is in the folder: see [`AlwaysRecordStatusDto::measured`].
    pub fn status(&self) -> AlwaysRecordStatusDto {
        let fault = self.fault();
        AlwaysRecordStatusDto {
            active: self.config.enabled && self.stop_tx.is_some() && fault.is_none(),
            target_dir: self.config.target_dir.clone(),
            used_gb: 0.0,
            max_gb: self.config.max_gb,
            segment_count: 0,
            paused_low_space: self.paused_low_space.lock().map(|g| *g).unwrap_or(false),
            status_message: match fault {
                Some(e) => format!("NOT RECORDING: {e}"),
                None => self
                    .status_message
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default(),
            },
        }
    }
}

impl AlwaysRecordStatusDto {
    /// Reads the folder, so not while the engine is locked.
    pub fn measured(mut self) -> Self {
        let folder = Path::new(self.target_dir.trim()).join(TAPE);
        let (bytes, count) = measure_segments(&folder);
        self.used_gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        self.segment_count = count;
        self
    }
}

const TAPE: &str = "_AlwaysRecord";

/// Where the tape of these settings lies.
pub fn tape_folder(cfg: &AlwaysRecordConfigDto) -> PathBuf {
    Path::new(cfg.target_dir.trim()).join(TAPE)
}

fn open_next_segment(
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
    let path = rr_bwf::resolve_collision(&ar_dir.join(format!("AR_{ts}.WAV")));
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
    BwfWriter::create(&path, cfg).map_err(|e| format!("create AR segment: {e}"))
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

#[cfg(test)]
#[path = "always_record_bridge_tests.rs"]
mod truth_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::DesktopEngine;
    use rr_bwf::BextChunk;

    #[test]
    fn segments_follow_patching_and_restart_with_exact_tc_after_a_gap() {
        let dir = std::env::temp_dir().join(format!("rr-ar-writer-gap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut engine = DesktopEngine::new();
        engine.state.fps = "25".into();
        // Track 1 <- input 2, track 2 <- input 1 (crossed patch).
        engine.state.tracks[0].input_source = Some(1);
        engine.state.tracks[1].input_source = Some(0);
        let mut ar = AlwaysRecordEngine::new();
        ar.min_free_gb = 0.0;
        let cfg = AlwaysRecordConfigDto {
            enabled: true,
            target_dir: dir.to_string_lossy().into_owned(),
            max_gb: 10.0,
            track_mode: AlwaysRecordTrackMode::Custom,
            custom_track_indices: vec![0, 1],
        };
        let tx = ar
            .configure_and_start(cfg, &engine.state, 2, 48_000, (1_000, 5_000_000))
            .expect("start")
            .expect("sink");
        let block = |abs_frame: u64| ArChunk {
            abs_frame,
            samples: [0.25_f32, -0.5].repeat(4_800),
        };
        tx.send(block(1_000)).expect("send");
        tx.send(block(5_800)).expect("send"); // contiguous
        tx.send(block(20_000)).expect("send"); // gap -> new segment
        drop(tx);

        let ar_dir = dir.join("_AlwaysRecord");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let metas = loop {
            let metas: Vec<_> = list_ar_segments_sorted(&ar_dir)
                .iter()
                .filter_map(|(p, _)| rr_bwf::read_metadata(p).ok())
                .collect();
            let done = metas.len() == 2 && metas[0].frame_count + metas[1].frame_count == 14_400;
            if done || std::time::Instant::now() > deadline {
                break metas;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(metas.len(), 2, "gap must start a new segment");
        assert_eq!(metas[0].frame_count, 9_600);
        assert_eq!(metas[1].frame_count, 4_800);
        let tr = |m: &rr_bwf::BwfMetadata| m.bext.as_ref().map(|b| b.time_reference);
        assert_eq!(tr(&metas[0]), Some(5_000_000));
        assert_eq!(tr(&metas[1]), Some(5_000_000 + 19_000));
        // Post must not read a 25 fps position at 23.976, or a file from 1970.
        for m in &metas {
            let speed = m.ixml.as_ref().map(|x| x.speed.timecode_rate.clone());
            assert_eq!(speed.as_deref(), Some("25/1"));
            let date = m.bext.as_ref().map(|b| b.origination_date.clone());
            assert!(date.is_some_and(|d| d.as_str() > "2020"));
        }

        let mut reader =
            rr_bwf::BwfReader::open(&list_ar_segments_sorted(&ar_dir)[0].0).expect("open");
        let mut first = Vec::new();
        reader.read_frames_f32(1, &mut first).expect("read");
        assert!((first[0] + 0.5).abs() < 1e-3, "track 1 carries input 2");
        assert!((first[1] - 0.25).abs() < 1e-3, "track 2 carries input 1");
        ar.stop();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prunes_oldest_segments() {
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

        let _ = fs::remove_dir_all(&dir);
    }
}

//! Time-Machine Rehearsal Buffer (`SIGNATURE_FEATURES.md` §3).
//!
//! Optional continuous 5–15 minute circular SSD scratch recording while idle/armed.
//! Uses bounded segmented PCM scratch files inside `<project_dir>/.resonate/time_machine/`
//! (Q54 NDA compliant) and provides 1-tap `save_last(30s / 120s / 300s)` conversion into a
//! spec-compliant Poly BWF/iXML WAV tagged `WILD / REHEARSAL`.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use rr_bwf::{
    BextChunk, BwfWriter, IxmlMetadata, SampleFormat, SpeedInfo, TrackFunction, TrackInfo,
    WavFormat, WriterConfig,
};
use serde::{Deserialize, Serialize};

use crate::error::{IntelligenceError, Result};
use crate::transcript::resolve_intelligence_dir;

/// Minimum allowed rolling rehearsal buffer capacity (5 minutes per `SIGNATURE_FEATURES.md` §3).
pub const MIN_CAPACITY_SECS: u32 = 300;
/// Maximum allowed rolling rehearsal buffer capacity (15 minutes per `SIGNATURE_FEATURES.md` §3).
pub const MAX_CAPACITY_SECS: u32 = 900;

/// Configuration for the circular SSD Time-Machine rehearsal recorder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeMachineConfig {
    pub project_dir: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
    /// Total rolling buffer capacity in seconds (clamped to `5..=15` min for prod, or custom in tests).
    pub capacity_secs: u32,
    /// Duration per circular SSD scratch segment file in seconds (default `5s`).
    pub segment_secs: u32,
    pub sample_format: SampleFormat,
}

impl TimeMachineConfig {
    pub fn new(project_dir: PathBuf, sample_rate: u32, channels: u16) -> Self {
        Self {
            project_dir,
            sample_rate: sample_rate.max(8_000),
            channels: channels.max(1),
            capacity_secs: 600,
            segment_secs: 5,
            sample_format: SampleFormat::Pcm24,
        }
    }

    /// Enforce production 5–15 minute bounds (`SIGNATURE_FEATURES.md` §3).
    pub fn with_clamped_capacity_secs(mut self, secs: u32) -> Self {
        self.capacity_secs = secs.clamp(MIN_CAPACITY_SECS, MAX_CAPACITY_SECS);
        self
    }

    /// Scratch directory strictly scoped inside the project folder (Q54 Studio NDA).
    pub fn scratch_dir(&self) -> PathBuf {
        resolve_intelligence_dir(&self.project_dir).join("time_machine")
    }
}

/// Metadata applied when promoting the last `N` seconds into a BWF/iXML Wild/Rehearsal take.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RehearsalSaveRequest {
    pub project_name: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub duration_secs: u32,
    pub frame_rate_label: String,
    pub track_names: Vec<String>,
    pub notes: String,
}

/// Receipt returned after converting buffered rehearsal audio into a verified Poly BWF WAV.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRehearsalTake {
    pub wav_path: PathBuf,
    pub frames_written: u64,
    pub duration_ms: u64,
    pub start_time_reference: u64,
    pub scene: String,
    pub take: u32,
}

#[derive(Debug, Clone)]
struct ScratchSegment {
    path: PathBuf,
    frames: u64,
    start_time_reference: u64,
}

/// Rolling segmented circular SSD scratch recorder (non-RT worker owned).
pub struct TimeMachineBuffer {
    cfg: TimeMachineConfig,
    segments: VecDeque<ScratchSegment>,
    active_writer: Option<BufWriter<File>>,
    active_seg: Option<ScratchSegment>,
    seq: u64,
    total_buffered_frames: u64,
}

impl TimeMachineBuffer {
    /// Initialize the circular SSD scratch buffer inside `<project_dir>/.resonate/time_machine/`.
    pub fn open(cfg: TimeMachineConfig) -> Result<Self> {
        fs::create_dir_all(cfg.scratch_dir())?;
        Ok(Self {
            cfg,
            segments: VecDeque::new(),
            active_writer: None,
            active_seg: None,
            seq: 0,
            total_buffered_frames: 0,
        })
    }

    /// Total currently buffered rehearsal duration in seconds.
    pub fn buffered_secs(&self) -> f64 {
        self.total_buffered_frames as f64 / self.cfg.sample_rate as f64
    }

    /// Number of rolling scratch segment files currently on SSD.
    pub fn segment_count(&self) -> usize {
        self.segments.len() + usize::from(self.active_seg.is_some())
    }

    /// Append an interleaved `f32` audio block (with its starting sample-accurate `time_reference`)
    /// into the rolling SSD scratch buffer, automatically evicting oldest segments beyond capacity.
    pub fn push_frames(&mut self, interleaved: &[f32], start_time_reference: u64) -> Result<()> {
        let ch = usize::from(self.cfg.channels);
        if ch == 0 || interleaved.is_empty() {
            return Ok(());
        }
        let frames_in = (interleaved.len() / ch) as u64;
        if frames_in == 0 {
            return Ok(());
        }
        let seg_cap_frames =
            u64::from(self.cfg.sample_rate) * u64::from(self.cfg.segment_secs.max(1));

        let mut offset_frames = 0u64;
        while offset_frames < frames_in {
            if self.active_seg.is_none() {
                self.open_next_segment(start_time_reference + offset_frames)?;
            }
            let current_frames = self.active_seg.as_ref().map_or(0, |s| s.frames);
            let room = seg_cap_frames.saturating_sub(current_frames).max(1);
            let take_frames = (frames_in - offset_frames).min(room);

            let start_sample = (offset_frames as usize) * ch;
            let end_sample = ((offset_frames + take_frames) as usize) * ch;
            let mut raw = Vec::with_capacity((end_sample - start_sample) * 4);
            for &sample in &interleaved[start_sample..end_sample] {
                raw.extend_from_slice(&sample.to_le_bytes());
            }

            if let Some(writer) = self.active_writer.as_mut() {
                writer.write_all(&raw)?;
            }
            if let Some(seg) = self.active_seg.as_mut() {
                seg.frames += take_frames;
            }
            self.total_buffered_frames += take_frames;
            offset_frames += take_frames;

            if self
                .active_seg
                .as_ref()
                .is_some_and(|s| s.frames >= seg_cap_frames)
            {
                self.rotate_active_segment()?;
                self.evict_expired_segments();
            }
        }
        Ok(())
    }

    /// 1-tap `SAVE LAST N SEC` (e.g. `30s`, `120s`, `300s`): converts the trailing buffered audio
    /// into a properly tagged Poly BWF/iXML WAV marked `WILD / REHEARSAL`.
    pub fn save_last(
        &mut self,
        output_dir: &Path,
        req: &RehearsalSaveRequest,
    ) -> Result<SavedRehearsalTake> {
        self.flush_active()?;
        let mut all_segs: Vec<ScratchSegment> = self.segments.iter().cloned().collect();
        if let Some(active) = self.active_seg.clone() {
            if active.frames > 0 {
                all_segs.push(active);
            }
        }
        let total_frames: u64 = all_segs.iter().map(|s| s.frames).sum();
        if total_frames == 0 {
            return Err(IntelligenceError::BufferEmpty(
                "time-machine rehearsal buffer has no audio yet".into(),
            ));
        }

        let want_frames = (u64::from(req.duration_secs.max(1)) * u64::from(self.cfg.sample_rate))
            .min(total_frames);
        let skip_frames = total_frames.saturating_sub(want_frames);

        let (start_tr, slices) = plan_tail_slices(&all_segs, skip_frames);
        fs::create_dir_all(output_dir)?;
        let safe_scene = rr_bwf::sanitize_component(&req.scene);
        let filename = format!("{}_T{:02}_REHEARSAL.WAV", safe_scene, req.take);
        let wav_path = rr_bwf::resolve_collision(&output_dir.join(&filename));

        let ch_count = self.cfg.channels;
        let tracks: Vec<TrackInfo> = (0..usize::from(ch_count))
            .map(|idx| {
                let name = req
                    .track_names
                    .get(idx)
                    .cloned()
                    .unwrap_or_else(|| format!("TRK {:02}", idx + 1));
                TrackInfo {
                    channel_index: (idx + 1) as u16,
                    interleave_index: (idx + 1) as u16,
                    name,
                    function: if idx < 2 {
                        TrackFunction::Mix
                    } else {
                        TrackFunction::Iso
                    },
                }
            })
            .collect();

        let note_text = if req.notes.trim().is_empty() {
            format!("TIME-MACHINE REHEARSAL ({}s)", req.duration_secs)
        } else {
            format!("TIME-MACHINE REHEARSAL: {}", req.notes.trim())
        };

        let ixml = IxmlMetadata {
            project: req.project_name.clone(),
            scene: req.scene.clone(),
            take: format!("{:02}", req.take),
            tape: req.roll.clone(),
            wild_track: true,
            note: note_text,
            tracks,
            speed: SpeedInfo {
                timecode_rate: req.frame_rate_label.clone(),
                timecode_flag: Some("NDF".to_owned()),
                sample_rate: self.cfg.sample_rate,
            },
            ..IxmlMetadata::default()
        };

        let bext = BextChunk {
            time_reference: start_tr,
            description: rr_bwf::format_sound_devices_description(&ixml, Some(&filename)),
            ..BextChunk::default()
        };

        let wav_fmt = WavFormat::new(ch_count, self.cfg.sample_rate, self.cfg.sample_format)?;
        let writer_cfg = WriterConfig::new(wav_fmt, bext, ixml);

        let mut bwf = BwfWriter::create(&wav_path, writer_cfg)?;
        let ch = usize::from(ch_count);
        let mut written_frames = 0u64;
        let mut raw_buf = vec![0u8; 4096 * ch * 4];
        let mut f32_buf = Vec::with_capacity(4096 * ch);

        for (seg_path, start_frame, count_frames) in slices {
            let file = File::open(&seg_path)?;
            let mut reader = BufReader::new(file);
            let skip_bytes = start_frame * (ch as u64) * 4;
            std::io::Seek::seek(&mut reader, std::io::SeekFrom::Start(skip_bytes))?;
            let mut remaining = count_frames;
            while remaining > 0 {
                let chunk_frames = remaining.min(4096);
                let byte_len = (chunk_frames as usize) * ch * 4;
                reader.read_exact(&mut raw_buf[..byte_len])?;
                f32_buf.clear();
                for &word in raw_buf[..byte_len].as_chunks::<4>().0 {
                    f32_buf.push(f32::from_le_bytes(word));
                }
                bwf.write_interleaved_f32(&f32_buf)?;
                written_frames += chunk_frames;
                remaining -= chunk_frames;
            }
        }
        bwf.finalize()?;

        let duration_ms = (written_frames * 1000) / u64::from(self.cfg.sample_rate);
        Ok(SavedRehearsalTake {
            wav_path,
            frames_written: written_frames,
            duration_ms,
            start_time_reference: start_tr,
            scene: req.scene.clone(),
            take: req.take,
        })
    }

    /// Purge all rolling SSD scratch files cleanly (e.g., on project close or NDA eject).
    pub fn purge(&mut self) -> Result<()> {
        self.active_writer = None;
        if let Some(seg) = self.active_seg.take() {
            let _ = fs::remove_file(seg.path);
        }
        while let Some(seg) = self.segments.pop_front() {
            let _ = fs::remove_file(seg.path);
        }
        self.total_buffered_frames = 0;
        Ok(())
    }

    fn open_next_segment(&mut self, start_tr: u64) -> Result<()> {
        self.seq += 1;
        let path = self
            .cfg
            .scratch_dir()
            .join(format!("tm_seg_{:06}.pcm", self.seq));
        let file = File::create(&path)?;
        self.active_writer = Some(BufWriter::new(file));
        self.active_seg = Some(ScratchSegment {
            path,
            frames: 0,
            start_time_reference: start_tr,
        });
        Ok(())
    }

    fn flush_active(&mut self) -> Result<()> {
        if let Some(w) = self.active_writer.as_mut() {
            w.flush()?;
        }
        Ok(())
    }

    fn rotate_active_segment(&mut self) -> Result<()> {
        self.flush_active()?;
        self.active_writer = None;
        if let Some(seg) = self.active_seg.take() {
            self.segments.push_back(seg);
        }
        Ok(())
    }

    fn evict_expired_segments(&mut self) {
        let cap_frames = u64::from(self.cfg.capacity_secs.max(1)) * u64::from(self.cfg.sample_rate);
        while self.total_buffered_frames > cap_frames {
            let Some(oldest) = self.segments.front() else {
                break;
            };
            if self.total_buffered_frames.saturating_sub(oldest.frames) < cap_frames {
                break;
            }
            if let Some(evicted) = self.segments.pop_front() {
                self.total_buffered_frames =
                    self.total_buffered_frames.saturating_sub(evicted.frames);
                let _ = fs::remove_file(evicted.path);
            }
        }
    }
}

fn plan_tail_slices(
    all_segs: &[ScratchSegment],
    mut skip_frames: u64,
) -> (u64, Vec<(PathBuf, u64, u64)>) {
    let mut slices = Vec::new();
    let mut start_tr = None;
    for seg in all_segs {
        if skip_frames >= seg.frames {
            skip_frames -= seg.frames;
            continue;
        }
        let local_start = skip_frames;
        let take_count = seg.frames - local_start;
        if start_tr.is_none() {
            start_tr = Some(seg.start_time_reference + local_start);
        }
        slices.push((seg.path.clone(), local_start, take_count));
        skip_frames = 0;
    }
    (start_tr.unwrap_or(0), slices)
}

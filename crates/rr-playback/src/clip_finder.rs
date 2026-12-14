//! Channel-by-Channel Clip & Peak Finder across recorded Poly/Mono BWF takes
//! (`docs/PLAYBACK_AND_TOOLKIT.md` §4.3).

use std::path::{Path, PathBuf};

use rr_bwf::BwfReader;
use rr_core::{dbfs_to_linear, linear_to_dbfs, CLIP_THRESHOLD_DBFS};
use rr_timecode::{FrameRate, Timecode};
use serde::{Deserialize, Serialize};

use crate::error::{PlaybackError, Result};

/// A contiguous clip region on one channel exceeding the clip threshold (`-0.5 dBFS` default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipEvent {
    pub channel: usize,
    pub start_frame: u64,
    pub duration_frames: u64,
    pub peak_dbfs: f32,
    pub timecode: Timecode,
}

/// Per-channel peak, RMS, and clip event summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelClipStats {
    pub channel: usize,
    pub track_name: String,
    pub max_peak_dbfs: f32,
    pub rms_dbfs: f32,
    pub clipped_samples: u64,
    pub clip_events: Vec<ClipEvent>,
}

/// Full clip/peak scan report for one recorded BWF file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeClipReport {
    pub path: Option<PathBuf>,
    pub sample_rate: u32,
    pub frame_rate: FrameRate,
    pub total_frames: u64,
    pub clip_threshold_dbfs: f32,
    pub channels: Vec<ChannelClipStats>,
}

impl TakeClipReport {
    /// Total number of clip events detected across all channels.
    pub fn total_clip_events(&self) -> usize {
        self.channels.iter().map(|c| c.clip_events.len()).sum()
    }

    /// Returns `true` if any channel exceeded `clip_threshold_dbfs`.
    pub fn has_clips(&self) -> bool {
        self.channels.iter().any(|c| c.clipped_samples > 0)
    }
}

/// Scan a recorded Poly/Mono BWF WAV file on disk in streaming 8192-frame blocks.
pub fn scan_bwf_clips(
    path: impl AsRef<Path>,
    clip_threshold_dbfs: Option<f32>,
) -> Result<TakeClipReport> {
    let path_ref = path.as_ref();
    let mut reader = BwfReader::open(path_ref)?;
    let meta = reader.metadata().clone();
    let channels = meta.format.channels as usize;
    let sr = meta.format.sample_rate;
    if sr == 0 {
        return Err(PlaybackError::InvalidSampleRate(sr));
    }
    if channels == 0 {
        return Err(PlaybackError::InvalidChannelCount(channels));
    }

    let threshold_db = clip_threshold_dbfs.unwrap_or(CLIP_THRESHOLD_DBFS);
    let time_ref = meta.bext.as_ref().map(|b| b.time_reference).unwrap_or(0);
    let frame_rate = infer_frame_rate(meta.ixml.as_ref().map(|x| &x.speed));
    let track_names = extract_track_names(&meta, channels);

    let mut acc = ClipAccumulator::new(
        channels,
        sr,
        frame_rate,
        time_ref,
        threshold_db,
        track_names,
    );
    let mut chunk = Vec::with_capacity(8192 * channels);
    loop {
        chunk.clear();
        let frames = reader.read_frames_f32(8192, &mut chunk)?;
        if frames == 0 {
            break;
        }
        acc.push_interleaved(&chunk, frames);
    }

    Ok(acc.finish(Some(path_ref.to_path_buf())))
}

/// Scan an in-memory interleaved PCM buffer for per-channel peaks, RMS, and clip events.
pub fn scan_pcm_clips(
    interleaved: &[f32],
    channels: usize,
    sample_rate: u32,
    frame_rate: FrameRate,
    time_reference_samples: u64,
    clip_threshold_dbfs: Option<f32>,
) -> Result<TakeClipReport> {
    if sample_rate == 0 {
        return Err(PlaybackError::InvalidSampleRate(sample_rate));
    }
    if channels == 0 {
        return Err(PlaybackError::InvalidChannelCount(channels));
    }
    let threshold_db = clip_threshold_dbfs.unwrap_or(CLIP_THRESHOLD_DBFS);
    let names = (0..channels).map(|c| format!("Track {}", c + 1)).collect();
    let mut acc = ClipAccumulator::new(
        channels,
        sample_rate,
        frame_rate,
        time_reference_samples,
        threshold_db,
        names,
    );
    let frames = interleaved.len() / channels;
    acc.push_interleaved(interleaved, frames);
    Ok(acc.finish(None))
}

struct ActiveClip {
    start_frame: u64,
    duration_frames: u64,
    peak_linear: f32,
}

struct ClipAccumulator {
    channels: usize,
    sample_rate: u32,
    frame_rate: FrameRate,
    time_ref: u64,
    threshold_db: f32,
    threshold_linear: f32,
    track_names: Vec<String>,
    total_frames: u64,
    max_peak: Vec<f32>,
    sum_sq: Vec<f64>,
    clipped_samples: Vec<u64>,
    active: Vec<Option<ActiveClip>>,
    events: Vec<Vec<ClipEvent>>,
}

impl ClipAccumulator {
    fn new(
        channels: usize,
        sample_rate: u32,
        frame_rate: FrameRate,
        time_ref: u64,
        threshold_db: f32,
        track_names: Vec<String>,
    ) -> Self {
        Self {
            channels,
            sample_rate,
            frame_rate,
            time_ref,
            threshold_db,
            threshold_linear: dbfs_to_linear(threshold_db),
            track_names,
            total_frames: 0,
            max_peak: vec![0.0; channels],
            sum_sq: vec![0.0; channels],
            clipped_samples: vec![0; channels],
            active: (0..channels).map(|_| None).collect(),
            events: (0..channels).map(|_| Vec::new()).collect(),
        }
    }

    fn push_interleaved(&mut self, interleaved: &[f32], frames: usize) {
        for f in 0..frames {
            let abs_frame = self.total_frames + f as u64;
            let base = f * self.channels;
            for ch in 0..self.channels {
                let s = interleaved.get(base + ch).copied().unwrap_or(0.0);
                let a = s.abs();
                if a > self.max_peak[ch] {
                    self.max_peak[ch] = a;
                }
                self.sum_sq[ch] += (s as f64) * (s as f64);

                if a >= self.threshold_linear {
                    self.clipped_samples[ch] += 1;
                    match &mut self.active[ch] {
                        Some(ev) => {
                            ev.duration_frames += 1;
                            if a > ev.peak_linear {
                                ev.peak_linear = a;
                            }
                        }
                        None => {
                            self.active[ch] = Some(ActiveClip {
                                start_frame: abs_frame,
                                duration_frames: 1,
                                peak_linear: a,
                            });
                        }
                    }
                } else if let Some(ev) = self.active[ch].take() {
                    self.finalize_event(ch, ev);
                }
            }
        }
        self.total_frames += frames as u64;
    }

    fn finalize_event(&mut self, ch: usize, ev: ActiveClip) {
        let sample_pos = self.time_ref.saturating_add(ev.start_frame);
        let tc = Timecode::from_time_reference(sample_pos, self.frame_rate, self.sample_rate)
            .unwrap_or_default();
        self.events[ch].push(ClipEvent {
            channel: ch,
            start_frame: ev.start_frame,
            duration_frames: ev.duration_frames,
            peak_dbfs: linear_to_dbfs(ev.peak_linear),
            timecode: tc,
        });
    }

    fn finish(mut self, path: Option<PathBuf>) -> TakeClipReport {
        for ch in 0..self.channels {
            if let Some(ev) = self.active[ch].take() {
                self.finalize_event(ch, ev);
            }
        }
        let denom = self.total_frames.max(1) as f64;
        let channels = (0..self.channels)
            .map(|ch| {
                let rms = (self.sum_sq[ch] / denom).sqrt() as f32;
                ChannelClipStats {
                    channel: ch,
                    track_name: self
                        .track_names
                        .get(ch)
                        .cloned()
                        .unwrap_or_else(|| format!("Track {}", ch + 1)),
                    max_peak_dbfs: linear_to_dbfs(self.max_peak[ch]),
                    rms_dbfs: linear_to_dbfs(rms),
                    clipped_samples: self.clipped_samples[ch],
                    clip_events: std::mem::take(&mut self.events[ch]),
                }
            })
            .collect();

        TakeClipReport {
            path,
            sample_rate: self.sample_rate,
            frame_rate: self.frame_rate,
            total_frames: self.total_frames,
            clip_threshold_dbfs: self.threshold_db,
            channels,
        }
    }
}

fn infer_frame_rate(speed: Option<&rr_bwf::SpeedInfo>) -> FrameRate {
    let Some(sp) = speed else {
        return FrameRate::Fps23_976;
    };
    let is_df = sp
        .timecode_flag
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("DF"));
    match sp.timecode_rate.as_str() {
        "24000/1001" => FrameRate::Fps23_976,
        "24/1" => FrameRate::Fps24,
        "25/1" => FrameRate::Fps25,
        "30000/1001" if is_df => FrameRate::Fps29_97Df,
        "30000/1001" => FrameRate::Fps29_97Ndf,
        "30/1" => FrameRate::Fps30,
        _ => FrameRate::Fps23_976,
    }
}

fn extract_track_names(meta: &rr_bwf::BwfMetadata, channels: usize) -> Vec<String> {
    if let Some(ixml) = &meta.ixml {
        if !ixml.tracks.is_empty() {
            return (0..channels)
                .map(|i| {
                    ixml.tracks
                        .get(i)
                        .map(|t| t.name.clone())
                        .unwrap_or_else(|| format!("Track {}", i + 1))
                })
                .collect();
        }
    }
    (0..channels).map(|i| format!("Track {}", i + 1)).collect()
}

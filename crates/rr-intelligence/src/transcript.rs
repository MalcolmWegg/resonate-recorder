//! What was said in a take, and its `.srt` and `.txt` files.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{IntelligenceError, Result};

/// One spoken word and when it was said, in seconds from the start of the take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptWord {
    pub start_sec: f64,
    pub end_sec: f64,
    pub text: String,
}

/// Single timestamped spoken phrase returned by offline `whisper.cpp` transcription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub start_sec: f64,
    pub end_sec: f64,
    /// Absolute take timecode at `start_sec` (e.g., `01:18:24:05`).
    pub timecode: String,
    pub text: String,
    pub confidence: f32,
    /// Empty when only the time of the whole phrase is known.
    #[serde(default)]
    pub words: Vec<TranscriptWord>,
}

/// Complete offline transcript associated with one recorded take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeTranscript {
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub wav_path: PathBuf,
    pub model_id: String,
    pub language: String,
    pub segments: Vec<TranscriptSegment>,
    pub full_text: String,
}

impl TakeTranscript {
    /// Build a `TakeTranscript` from timestamped segments, joining normalized `full_text`.
    #[allow(clippy::too_many_arguments)]
    pub fn from_segments(
        take_id: impl Into<String>,
        roll: impl Into<String>,
        scene: impl Into<String>,
        take: u32,
        wav_path: PathBuf,
        model_id: impl Into<String>,
        language: impl Into<String>,
        segments: Vec<TranscriptSegment>,
    ) -> Self {
        let full_text = segments
            .iter()
            .map(|s| s.text.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            take_id: take_id.into(),
            roll: roll.into(),
            scene: scene.into(),
            take,
            wav_path,
            model_id: model_id.into(),
            language: language.into(),
            segments,
            full_text,
        }
    }

    /// Format this transcript as standard SubRip (`.srt`) subtitles for NLE editors.
    pub fn to_srt(&self) -> String {
        let mut out = String::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            let start = format_srt_timestamp(seg.start_sec);
            let end = format_srt_timestamp(seg.end_sec.max(seg.start_sec + 0.1));
            out.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                idx + 1,
                start,
                end,
                seg.text.trim()
            ));
        }
        out
    }

    /// Format this transcript as human-readable timecoded `.txt` notes for Sound Reports.
    pub fn to_txt(&self) -> String {
        let mut out = format!(
            "ROLL {} | SCENE {} | TAKE T{:02} | MODEL {}\n\n",
            self.roll, self.scene, self.take, self.model_id
        );
        for seg in &self.segments {
            out.push_str(&format!(
                "[{} | {:.2}s] {}\n",
                seg.timecode,
                seg.start_sec,
                seg.text.trim()
            ));
        }
        out
    }
}

/// Format seconds into `HH:MM:SS,mmm` SubRip timestamp.
pub fn format_srt_timestamp(sec: f64) -> String {
    let clamped = if sec.is_finite() && sec >= 0.0 {
        sec
    } else {
        0.0
    };
    let total_ms = (clamped * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_secs = total_ms / 1000;
    let s = total_secs % 60;
    let total_mins = total_secs / 60;
    let m = total_mins % 60;
    let h = total_mins / 60;
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

/// Export `.srt` and `.txt` transcript files next to a take WAV (or inside `output_dir`).
pub fn export_transcript_files(
    transcript: &TakeTranscript,
    output_dir: &Path,
    stem: &str,
) -> Result<(PathBuf, PathBuf)> {
    fs::create_dir_all(output_dir)?;
    let safe_stem = rr_bwf::sanitize_component(stem);
    let srt_path = output_dir.join(format!("{safe_stem}.srt"));
    let txt_path = output_dir.join(format!("{safe_stem}.txt"));
    write_atomic(&srt_path, transcript.to_srt().as_bytes())?;
    write_atomic(&txt_path, transcript.to_txt().as_bytes())?;
    Ok((srt_path, txt_path))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| IntelligenceError::InvalidInput("path has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".tmp_{}_{}",
        uuid::Uuid::new_v4().simple(),
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("artifact")
    ));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

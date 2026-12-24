//! Offline Take Intelligence data model, `.srt`/`.txt` exporters, Q54 Studio NDA
//! project-only persistence, and Q55 roll-scoped full-text search index.

use std::collections::HashMap;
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

/// Q54 Strict Studio NDA: resolve project-scoped intelligence storage directory.
///
/// Transcripts, parsed sides, and pinned script cues ALWAYS live strictly inside
/// `<project_dir>/.resonate/intelligence/` so ejecting the project drive leaves
/// zero confidential script or dialogue data in OS AppData.
pub fn resolve_intelligence_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(".resonate").join("intelligence")
}

/// Persist a `TakeTranscript` strictly inside `<project_dir>/.resonate/intelligence/transcripts/`.
pub fn save_transcript_nda(project_dir: &Path, transcript: &TakeTranscript) -> Result<PathBuf> {
    let dir = resolve_intelligence_dir(project_dir).join("transcripts");
    fs::create_dir_all(&dir)?;
    let safe_id = rr_bwf::sanitize_component(&transcript.take_id);
    let path = dir.join(format!("{safe_id}.json"));
    let bytes = serde_json::to_vec_pretty(transcript)?;
    write_atomic(&path, &bytes)?;
    Ok(path)
}

/// Load all persisted transcripts from `<project_dir>/.resonate/intelligence/transcripts/`.
pub fn load_project_transcripts(project_dir: &Path) -> Result<Vec<TakeTranscript>> {
    let dir = resolve_intelligence_dir(project_dir).join("transcripts");
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let raw = fs::read(&path)?;
        if let Ok(parsed) = serde_json::from_slice::<TakeTranscript>(&raw) {
            out.push(parsed);
        }
    }
    out.sort_by(|a, b| {
        a.roll
            .cmp(&b.roll)
            .then_with(|| a.scene.cmp(&b.scene))
            .then_with(|| a.take.cmp(&b.take))
    });
    Ok(out)
}

/// Search match pointing straight to a spoken phrase inside a take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptSearchHit {
    pub take_id: String,
    pub roll: String,
    pub scene: String,
    pub take: u32,
    pub timecode: String,
    pub start_sec: f64,
    pub snippet: String,
}

/// In-memory full-text search index over offline take transcripts (Q55 scope aware).
#[derive(Debug, Default, Clone)]
pub struct TranscriptSearchIndex {
    by_take: HashMap<String, TakeTranscript>,
}

impl TranscriptSearchIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, transcript: TakeTranscript) {
        self.by_take.insert(transcript.take_id.clone(), transcript);
    }

    pub fn get(&self, take_id: &str) -> Option<&TakeTranscript> {
        self.by_take.get(take_id)
    }

    pub fn len(&self) -> usize {
        self.by_take.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_take.is_empty()
    }

    /// Search transcripts for a spoken phrase/word.
    ///
    /// Honors **Q55**: when `all_rolls` is `false`, restricts hits to `active_roll`.
    pub fn search(
        &self,
        query: &str,
        active_roll: Option<&str>,
        all_rolls: bool,
    ) -> Vec<TranscriptSearchHit> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for tr in self.by_take.values() {
            if !all_rolls {
                if let Some(roll) = active_roll {
                    if !tr.roll.eq_ignore_ascii_case(roll) {
                        continue;
                    }
                }
            }
            for seg in &tr.segments {
                if seg.text.to_lowercase().contains(&needle) {
                    hits.push(TranscriptSearchHit {
                        take_id: tr.take_id.clone(),
                        roll: tr.roll.clone(),
                        scene: tr.scene.clone(),
                        take: tr.take,
                        timecode: seg.timecode.clone(),
                        start_sec: seg.start_sec,
                        snippet: seg.text.trim().to_owned(),
                    });
                }
            }
        }
        hits.sort_by(|a, b| {
            a.roll
                .cmp(&b.roll)
                .then_with(|| a.scene.cmp(&b.scene))
                .then_with(|| a.take.cmp(&b.take))
                .then_with(|| {
                    a.start_sec
                        .partial_cmp(&b.start_sec)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        hits
    }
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

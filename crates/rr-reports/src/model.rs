//! Data model for Sound Reports (PDF, CSV, Avid ALE, REAPER `.RPP`, and DIT Wrap Packs).

use std::fs;
use std::path::{Path, PathBuf};

use rr_bwf::{read_metadata, TrackFunction};
use rr_storage::{hash_file_readback, TakeRecord};
use rr_timecode::{FrameRate, Timecode};
use serde::{Deserialize, Serialize};

use crate::error::{ReportError, Result};

/// Printable page geometry for PDF Sound Reports (Q22: US Letter Landscape default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PageFormat {
    /// US Letter Landscape (`11 x 8.5 in` = `792 x 612 pt`) — default.
    #[default]
    LetterLandscape,
    /// US Letter Portrait (`8.5 x 11 in` = `612 x 792 pt`).
    LetterPortrait,
    /// ISO A4 Landscape (`297 x 210 mm` = `841.89 x 595.28 pt`).
    A4Landscape,
    /// ISO A4 Portrait (`210 x 297 mm` = `595.28 x 841.89 pt`).
    A4Portrait,
}

impl PageFormat {
    /// Return `(width_pt, height_pt)` in PostScript points (`1/72 in`).
    pub const fn dimensions_pt(self) -> (f64, f64) {
        match self {
            Self::LetterLandscape => (792.0, 612.0),
            Self::LetterPortrait => (612.0, 792.0),
            Self::A4Landscape => (841.89, 595.28),
            Self::A4Portrait => (595.28, 841.89),
        }
    }
}

/// Optional production/company logo embedded in the PDF Sound Report header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogoImage {
    /// Raw PNG image bytes (8-bit RGB/Grayscale non-interlaced embedded natively as PDF XObject).
    Png(Vec<u8>),
    /// Inline SVG markup (`<rect>`, `<line>`, `<circle>`, `<text>` rendered as crisp PDF vectors).
    Svg(String),
}

/// Production and crew header metadata printed on Sound Reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionInfo {
    pub production_name: String,
    pub roll: String,
    pub date: String,
    pub director: String,
    pub location: String,
    pub sound_mixer: String,
    pub boom_op: String,
    pub fps: FrameRate,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub notes: String,
}

impl Default for ProductionInfo {
    fn default() -> Self {
        Self {
            production_name: "UNTITLED".to_owned(),
            roll: "S001".to_owned(),
            date: "2026-01-01".to_owned(),
            director: String::new(),
            location: String::new(),
            sound_mixer: String::new(),
            boom_op: String::new(),
            fps: FrameRate::Fps23_976,
            sample_rate: 48_000,
            bit_depth: 24,
            notes: String::new(),
        }
    }
}

/// Logical track entry for the Sound Report track roster & ALE/RPP exports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportTrackInfo {
    pub channel_index: u16,
    pub name: String,
    pub is_mix: bool,
}

/// Marker/cue recorded inside a take (e.g. Pre-Roll start, QC radar hit, mixer cue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportCueMarker {
    pub sample_offset: u64,
    pub label: String,
}

/// Single take row rendered in PDF, CSV, Avid ALE, and REAPER `.RPP` outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportTakeEntry {
    pub project: String,
    pub roll: String,
    pub scene: String,
    pub take: String,
    pub tc_start: String,
    pub tc_end: String,
    /// SMPTE user bits stamped in the file (`"12 22 26 00"`, empty = unknown).
    pub user_bits: String,
    pub duration_secs: f64,
    pub duration_tc: String,
    pub time_reference_samples: u64,
    pub duration_frames: u64,
    pub circled: bool,
    pub wild_track: bool,
    pub false_take: bool,
    /// Q7: Mid-take LTC loss triggered free-run fallback.
    pub ltc_free_run: bool,
    /// RELIABILITY §6: Driver auto-reset split occurred during this take.
    pub driver_auto_reset: bool,
    pub notes: String,
    pub file_uid: String,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub channels: u16,
    pub filename: String,
    pub source_path: String,
    pub sha256_hex: String,
    pub verified_mirror: bool,
    pub tracks: Vec<ReportTrackInfo>,
    pub cues: Vec<ReportCueMarker>,
}

/// Complete roll data bundle fed into every exporter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RollReportData {
    pub production: ProductionInfo,
    pub tracks: Vec<ReportTrackInfo>,
    pub takes: Vec<ReportTakeEntry>,
}

/// Configuration for PDF Sound Report rendering.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PdfReportConfig {
    pub page_format: PageFormat,
    pub logo: Option<LogoImage>,
}

impl RollReportData {
    /// Build a `RollReportData` from SQLite `TakeRecord` entries (`rr-storage`).
    pub fn from_take_records(
        production: ProductionInfo,
        tracks: Vec<ReportTrackInfo>,
        records: &[TakeRecord],
    ) -> Self {
        let takes = records
            .iter()
            .map(|r| {
                let dur_secs = if r.sample_rate > 0 {
                    r.duration_frames as f64 / r.sample_rate as f64
                } else {
                    0.0
                };
                let dur_tc = format_duration_tc(dur_secs, production.fps);
                let time_ref = Timecode::parse(&r.tc_start, production.fps)
                    .and_then(|tc| tc.to_time_reference(production.fps, r.sample_rate.max(1)))
                    .unwrap_or(0);
                let filename = Path::new(&r.relative_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&r.relative_path)
                    .to_owned();
                ReportTakeEntry {
                    project: production.production_name.clone(),
                    roll: r.roll.clone(),
                    scene: r.scene.clone(),
                    take: r.take.clone(),
                    tc_start: r.tc_start.clone(),
                    tc_end: r.tc_end.clone(),
                    user_bits: String::new(),
                    duration_secs: dur_secs,
                    duration_tc: dur_tc,
                    time_reference_samples: time_ref,
                    duration_frames: r.duration_frames,
                    circled: r.circled,
                    wild_track: r.wild_track,
                    false_take: r.false_take,
                    ltc_free_run: r.notes.contains("LTC FREE-RUN"),
                    driver_auto_reset: r.notes.contains("DRIVER AUTO-RESET"),
                    notes: r.notes.clone(),
                    file_uid: r.file_uid.clone(),
                    sample_rate: r.sample_rate,
                    bit_depth: production.bit_depth,
                    channels: r.channels,
                    filename,
                    source_path: r.relative_path.clone(),
                    sha256_hex: r.sha256_hex.clone(),
                    verified_mirror: r.verified_mirror,
                    tracks: tracks.clone(),
                    cues: Vec::new(),
                }
            })
            .collect();
        Self {
            production,
            tracks,
            takes,
        }
    }

    /// Scan a Roll directory (including `FalseTakes/` subdirectory) of real BWF/RF64 WAVs
    /// and construct a fully verified `RollReportData`.
    pub fn from_bwf_dir(production: ProductionInfo, roll_dir: &Path) -> Result<Self> {
        let mut wav_paths = Vec::new();
        collect_wav_files(roll_dir, &mut wav_paths)?;
        wav_paths.sort();

        let mut takes = Vec::with_capacity(wav_paths.len());
        let mut roster: Vec<ReportTrackInfo> = Vec::new();

        for path in wav_paths {
            let meta = read_metadata(&path)?;
            let cs = hash_file_readback(&path)?;
            let sr = meta.format.sample_rate.max(1);
            let time_ref = meta.bext.as_ref().map_or(0, |b| b.time_reference);
            let tc_start = Timecode::from_time_reference(time_ref, production.fps, sr)
                .map(|tc| tc.format(production.fps))
                .unwrap_or_else(|_| "00:00:00:00".to_owned());
            let end_ref = time_ref.saturating_add(meta.frame_count);
            let tc_end = Timecode::from_time_reference(end_ref, production.fps, sr)
                .map(|tc| tc.format(production.fps))
                .unwrap_or_else(|_| "00:00:00:00".to_owned());
            let dur_secs = meta.duration_secs();
            let dur_tc = format_duration_tc(dur_secs, production.fps);

            let (project, roll, scene, take, circled, wild, false_take, note, uid, tracks) =
                if let Some(ix) = &meta.ixml {
                    let trks: Vec<ReportTrackInfo> = ix
                        .tracks
                        .iter()
                        .map(|t| ReportTrackInfo {
                            channel_index: t.channel_index,
                            name: t.name.clone(),
                            is_mix: t.function == TrackFunction::Mix,
                        })
                        .collect();
                    (
                        ix.project.clone(),
                        ix.tape.clone(),
                        ix.scene.clone(),
                        ix.take.clone(),
                        ix.circled,
                        ix.wild_track,
                        ix.false_take,
                        ix.note.clone(),
                        ix.file_uid.clone(),
                        trks,
                    )
                } else {
                    (
                        production.production_name.clone(),
                        production.roll.clone(),
                        "1".to_owned(),
                        "T01".to_owned(),
                        false,
                        false,
                        false,
                        String::new(),
                        String::new(),
                        Vec::new(),
                    )
                };

            if roster.is_empty() && !tracks.is_empty() {
                roster = tracks.clone();
            }

            let cues = meta
                .cues
                .as_ref()
                .map(|c| {
                    c.points
                        .iter()
                        .map(|p| ReportCueMarker {
                            sample_offset: u64::from(p.sample_offset),
                            label: p.label.clone().unwrap_or_default(),
                        })
                        .collect()
                })
                .unwrap_or_default();

            let rel = path
                .strip_prefix(roll_dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let filename = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&rel)
                .to_owned();

            takes.push(ReportTakeEntry {
                project,
                roll,
                scene,
                take,
                tc_start,
                tc_end,
                user_bits: meta
                    .ixml
                    .as_ref()
                    .map(|ix| ix.ubits.clone())
                    .unwrap_or_default(),
                duration_secs: dur_secs,
                duration_tc: dur_tc,
                time_reference_samples: time_ref,
                duration_frames: meta.frame_count,
                circled,
                wild_track: wild,
                false_take,
                ltc_free_run: note.contains("LTC FREE-RUN"),
                driver_auto_reset: note.contains("DRIVER AUTO-RESET"),
                notes: note,
                file_uid: uid,
                sample_rate: meta.format.sample_rate,
                bit_depth: meta.format.sample_format.bits_per_sample(),
                channels: meta.format.channels,
                filename,
                source_path: rel,
                sha256_hex: cs.sha256_hex,
                verified_mirror: true,
                tracks,
                cues,
            });
        }

        takes.sort_by(|a, b| {
            a.time_reference_samples
                .cmp(&b.time_reference_samples)
                .then_with(|| a.filename.cmp(&b.filename))
        });

        Ok(Self {
            production,
            tracks: roster,
            takes,
        })
    }

    /// Count active (non-False) takes in the roll.
    pub fn good_take_count(&self) -> usize {
        self.takes.iter().filter(|t| !t.false_take).count()
    }

    /// Count False Takes in the roll (Q21: always retained on reports).
    pub fn false_take_count(&self) -> usize {
        self.takes.iter().filter(|t| t.false_take).count()
    }

    /// Total duration of all takes in seconds.
    pub fn total_duration_secs(&self) -> f64 {
        self.takes.iter().map(|t| t.duration_secs).sum()
    }
}

/// Format duration in seconds as `HH:MM:SS:FF` at the roll's nominal framerate.
pub fn format_duration_tc(duration_secs: f64, fps: FrameRate) -> String {
    let clamped = if duration_secs.is_finite() && duration_secs >= 0.0 {
        duration_secs
    } else {
        0.0
    };
    let total_frames = (clamped * fps.exact_fps_f64()).round() as u64;
    // Drop frame skips numbers in a duration too, or Start + Duration is not End.
    let tc = Timecode::from_frame_count(total_frames, fps);
    let hh = u64::from(tc.hours) + 24 * (total_frames / fps.frames_per_day());
    let sep = if fps.is_drop_frame() { ';' } else { ':' };
    format!(
        "{hh:02}:{:02}:{:02}{sep}{:02}",
        tc.minutes, tc.seconds, tc.frames
    )
}

/// Validate a production roll report has non-empty roll name.
pub fn validate_report_data(data: &RollReportData) -> Result<()> {
    if data.production.roll.trim().is_empty() {
        return Err(ReportError::InvalidData(
            "production.roll cannot be empty".into(),
        ));
    }
    Ok(())
}

fn collect_wav_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_wav_files(&path, out)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        {
            out.push(path);
        }
    }
    Ok(())
}

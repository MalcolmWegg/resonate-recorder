//! Data model for Sound Reports (PDF, CSV, Avid ALE and REAPER `.RPP`).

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

//! Bridges UI take rows to `rr-reports` (PDF, CSV, ALE, RPP) and `rr-diagnostics` Pre-Flight.

use rr_diagnostics::{run_preflight, HostAuditInputs, PreflightReport};
use rr_reports::{
    format_duration_tc, render_avid_ale, render_reaper_rpp, render_sound_report_csv,
    render_sound_report_pdf, PageFormat, PdfReportConfig, ProductionInfo, ReportTakeEntry,
    ReportTrackInfo, RollReportData,
};
use rr_timecode::FrameRate;

use crate::types::{FullStateDto, ReportExportResultDto};

pub fn export_roll_report(
    state: &FullStateDto,
    format: &str,
) -> Result<ReportExportResultDto, String> {
    let fps = parse_fps(&state.fps);
    let tracks: Vec<ReportTrackInfo> = state
        .tracks
        .iter()
        .filter(|t| t.armed)
        .map(|t| ReportTrackInfo {
            channel_index: t.number as u16,
            name: t.name.clone(),
            is_mix: t.role == "MIX",
        })
        .collect();

    let takes: Vec<ReportTakeEntry> = state
        .takes
        .iter()
        .map(|t| ReportTakeEntry {
            project: state.project.clone(),
            roll: t.roll.clone(),
            scene: t.scene.clone(),
            take: format!("{:02}", t.take),
            tc_start: t.tc_start.clone(),
            tc_end: t.tc_start.clone(),
            duration_secs: t.duration_secs,
            duration_tc: format_duration_tc(t.duration_secs, fps),
            time_reference_samples: 0,
            duration_frames: (t.duration_secs * f64::from(state.sample_rate)) as u64,
            circled: t.circled,
            wild_track: t.wild_track,
            false_take: t.false_take,
            ltc_free_run: false,
            driver_auto_reset: false,
            notes: t.notes.clone(),
            file_uid: t.id.clone(),
            sample_rate: state.sample_rate,
            bit_depth: state.bit_depth,
            channels: t.track_count as u16,
            filename: t.filename.clone(),
            source_path: format!("{}/{}/{}", state.project, t.roll, t.filename),
            sha256_hex: String::new(),
            verified_mirror: t.verified,
            tracks: tracks.clone(),
            cues: Vec::new(),
        })
        .collect();

    let data = RollReportData {
        production: ProductionInfo {
            production_name: state.project.clone(),
            roll: state.roll.clone(),
            date: "2026-12-14".into(),
            director: "Production Director".into(),
            location: "Stage A".into(),
            sound_mixer: "Malcolm".into(),
            boom_op: "Boom 1".into(),
            fps,
            sample_rate: state.sample_rate,
            bit_depth: state.bit_depth,
            notes: state.notes.clone(),
        },
        tracks,
        takes,
    };

    match format.to_ascii_lowercase().as_str() {
        "csv" => {
            let csv = render_sound_report_csv(&data).map_err(|e| e.to_string())?;
            Ok(ReportExportResultDto {
                format: "CSV".into(),
                filename: format!("{}_{}_SoundReport.csv", state.project, state.roll),
                byte_len: csv.len(),
                preview: csv,
            })
        }
        "ale" => {
            let ale = render_avid_ale(&data).map_err(|e| e.to_string())?;
            Ok(ReportExportResultDto {
                format: "ALE".into(),
                filename: format!("{}_{}.ale", state.project, state.roll),
                byte_len: ale.len(),
                preview: ale,
            })
        }
        "rpp" => {
            let rpp = render_reaper_rpp(&data).map_err(|e| e.to_string())?;
            Ok(ReportExportResultDto {
                format: "RPP".into(),
                filename: format!("{}_{}.RPP", state.project, state.roll),
                byte_len: rpp.len(),
                preview: rpp,
            })
        }
        "pdf" => {
            let cfg = PdfReportConfig {
                page_format: PageFormat::LetterLandscape,
                logo: None,
            };
            let bytes = render_sound_report_pdf(&data, &cfg).map_err(|e| e.to_string())?;
            Ok(ReportExportResultDto {
                format: "PDF".into(),
                filename: format!("{}_{}_SoundReport.pdf", state.project, state.roll),
                byte_len: bytes.len(),
                preview: format!(
                    "PDF 1.4 Landscape generated ({} bytes, {} takes)",
                    bytes.len(),
                    data.takes.len()
                ),
            })
        }
        other => Err(format!("unsupported report format: {other}")),
    }
}

pub fn run_cart_preflight(state: &FullStateDto) -> PreflightReport {
    let armed = state.tracks.iter().filter(|t| t.armed).count().max(1);
    let inputs = HostAuditInputs {
        active_channels: armed,
        sample_rate: state.sample_rate,
        bytes_per_sample: usize::from(state.bit_depth / 8).max(3),
        measured_jitter_p99_us: state.dpc_p99_us.max(180),
        benchmark_bytes: 0,
        ..HostAuditInputs::default()
    };
    run_preflight(&inputs)
}

fn parse_fps(fps: &str) -> FrameRate {
    match fps {
        "24" => FrameRate::Fps24,
        "25" => FrameRate::Fps25,
        "29.97 DF" => FrameRate::Fps29_97Df,
        "29.97 NDF" => FrameRate::Fps29_97Ndf,
        "30" => FrameRate::Fps30,
        _ => FrameRate::Fps23_976,
    }
}

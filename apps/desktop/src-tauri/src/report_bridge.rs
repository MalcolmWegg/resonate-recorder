//! Bridges UI take rows to `rr-reports` (PDF, CSV, ALE, RPP) and `rr-diagnostics` Pre-Flight.

use crate::tc_clock::{
    local_date_time_strings, local_utc_offset_secs, parse_frame_rate, tc_end_str, tc_str_to_samples,
};
use rr_diagnostics::{run_preflight, HostAuditInputs, PreflightReport};
use rr_reports::{
    format_duration_tc, render_avid_ale, render_reaper_rpp, render_sound_report_csv,
    render_sound_report_pdf, PageFormat, PdfReportConfig, ProductionInfo, ReportTakeEntry,
    ReportTrackInfo, RollReportData,
};

use crate::types::{FullStateDto, ReportExportResultDto};

/// User bits as stamped in the take's own WAV (empty if the file is gone).
fn file_user_bits(path: Option<&str>) -> String {
    path.and_then(|p| rr_bwf::read_metadata(p).ok())
        .and_then(|m| m.ixml)
        .map(|ix| ix.ubits)
        .unwrap_or_default()
}

pub fn export_roll_report(
    state: &FullStateDto,
    format: &str,
) -> Result<ReportExportResultDto, String> {
    let fps = parse_frame_rate(&state.fps);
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
        .map(|t| {
            let sr = t.sample_rate.unwrap_or(state.sample_rate).max(1);
            let duration_frames = (t.duration_secs.max(0.0) * f64::from(sr)).round() as u64;
            ReportTakeEntry {
                project: state.project.clone(),
                roll: t.roll.clone(),
                scene: t.scene.clone(),
                take: format!("{:02}", t.take),
                tc_start: t.tc_start.clone(),
                tc_end: tc_end_str(&t.tc_start, &state.fps, sr, duration_frames),
                user_bits: file_user_bits(t.file_path.as_deref()),
                duration_secs: t.duration_secs,
                duration_tc: format_duration_tc(t.duration_secs, fps),
                time_reference_samples: tc_str_to_samples(&t.tc_start, &state.fps, sr).unwrap_or(0),
                duration_frames,
                circled: t.circled,
                wild_track: t.wild_track,
                false_take: t.false_take,
                ltc_free_run: t.notes.contains(crate::tc_engine::LTC_LOST_NOTE),
                driver_auto_reset: false,
                notes: t.notes.clone(),
                file_uid: t.id.clone(),
                sample_rate: sr,
                bit_depth: state.bit_depth,
                channels: t.track_count as u16,
                filename: t.filename.clone(),
                source_path: t
                    .file_path
                    .clone()
                    .unwrap_or_else(|| format!("{}/{}/{}", state.project, t.roll, t.filename)),
                sha256_hex: t.sha256.clone().unwrap_or_default(),
                verified_mirror: t.mirror_verified == Some(true),
                tracks: tracks.clone(),
                cues: Vec::new(),
            }
        })
        .collect();

    let data = RollReportData {
        production: ProductionInfo {
            production_name: state.project.clone(),
            roll: state.roll.clone(),
            // Only facts the app actually knows; blank fields print as "-" on the report.
            date: local_date_time_strings(local_utc_offset_secs()).0,
            director: String::new(),
            location: String::new(),
            sound_mixer: String::new(),
            boom_op: String::new(),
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

/// Live audio facts for the pre-flight (`None` when no stream is open).
#[derive(Debug, Clone, Copy, Default)]
pub struct LiveAudioFacts {
    pub buffer_frames: Option<u32>,
    pub jitter_p99_us: Option<u64>,
}

/// Run the pre-flight against real host measurements and the real record destinations.
pub fn run_cart_preflight(
    state: &FullStateDto,
    record_paths: Vec<std::path::PathBuf>,
    live: LiveAudioFacts,
) -> PreflightReport {
    let armed = state.tracks.iter().filter(|t| t.armed).count().max(1);
    let probe = rr_diagnostics::probe_host(&record_paths);
    let inputs = HostAuditInputs {
        high_performance_power_plan: probe.high_performance_power_plan,
        usb_selective_suspend_enabled: probe.usb_selective_suspend_enabled,
        pcie_aspm_enabled: probe.pcie_aspm_enabled,
        defender_excluded_paths: probe.defender_excluded_paths,
        wifi_or_bt_active: probe.wifi_or_bt_active,
        filesystem_types: probe.filesystem_types,
        record_paths,
        active_channels: armed,
        sample_rate: state.sample_rate,
        bytes_per_sample: match state.bit_depth {
            16 => 2,
            32 => 4,
            _ => 3,
        },
        current_buffer_frames: live.buffer_frames.map(|f| f as usize),
        measured_jitter_p99_us: live.jitter_p99_us,
        // Real sequential-write probe on each record drive (temp file, always deleted).
        benchmark_bytes: 16 * 1024 * 1024,
    };
    run_preflight(&inputs)
}

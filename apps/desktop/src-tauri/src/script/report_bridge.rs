//! Bridges UI take rows to `rr-reports` (PDF, CSV, ALE, RPP) and `rr-diagnostics` Pre-Flight.

use std::path::{Path, PathBuf};

use crate::timecode::tc_clock::{
    local_date_time_strings, local_utc_offset_secs, parse_frame_rate, samples_to_tc_str,
    tc_str_to_samples,
};
use rr_bwf::{sanitize_component, TrackFunction};
use rr_diagnostics::{run_preflight, HostAuditInputs, PreflightReport};
use rr_reports::{
    format_duration_tc, render_avid_ale, render_reaper_rpp, render_sound_report_csv,
    render_sound_report_pdf, PageFormat, PdfReportConfig, ProductionInfo, ReportTakeEntry,
    ReportTrackInfo, RollReportData,
};
use rr_timecode::FrameRate;

use crate::cart::types::{FullStateDto, ReportExportResultDto};

/// What the take's own WAV says. The settings may have changed since it was recorded.
struct FileFacts {
    rate: FrameRate,
    time_reference: u64,
    bit_depth: u16,
    user_bits: String,
    tracks: Vec<ReportTrackInfo>,
}

fn file_facts(path: Option<&str>) -> Option<FileFacts> {
    let meta = rr_bwf::read_metadata(path?).ok()?;
    let ixml = meta.ixml?;
    let drop_frame = ixml.speed.timecode_flag.as_deref() == Some("DF");
    Some(FileFacts {
        rate: FrameRate::parse(&ixml.speed.timecode_rate, drop_frame).ok()?,
        time_reference: meta.bext?.time_reference,
        bit_depth: meta.format.sample_format.bits_per_sample(),
        tracks: ixml
            .tracks
            .iter()
            .map(|t| ReportTrackInfo {
                channel_index: t.channel_index,
                name: t.name.clone(),
                is_mix: t.function == TrackFunction::Mix,
            })
            .collect(),
        user_bits: ixml.ubits,
    })
}

/// Write the report of `roll` next to its takes, on every recording drive.
/// `filename` in the result is the full path of the first copy.
pub fn save_roll_report(
    state: &FullStateDto,
    roll: &str,
    format: &str,
    folders: &[PathBuf],
) -> Result<ReportExportResultDto, String> {
    let (mut report, bytes) = render_roll_report(state, roll, format)?;
    let name = sanitize_component(&report.filename);
    let mut saved: Option<PathBuf> = None;
    let mut failed: Vec<String> = Vec::new();
    for folder in folders {
        match save_report_in(folder, roll, &name, &bytes) {
            Ok(path) => {
                saved.get_or_insert(path);
            }
            Err(e) => failed.push(format!("{}: {e}", folder.display())),
        }
    }
    let failed = failed.join("; ");
    let Some(path) = saved else {
        return Err(if failed.is_empty() {
            "there is no recording folder".into()
        } else {
            failed
        });
    };
    report.filename = path.to_string_lossy().into_owned();
    report.not_saved = (!failed.is_empty()).then_some(failed);
    Ok(report)
}

fn save_report_in(folder: &Path, roll: &str, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    // Never create a drive that is not connected: that would write to the system drive.
    std::fs::metadata(folder)?;
    let dir = folder.join(sanitize_component(roll));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[cfg(test)]
pub fn export_roll_report(
    state: &FullStateDto,
    format: &str,
) -> Result<ReportExportResultDto, String> {
    render_roll_report(state, &state.roll, format).map(|(report, _)| report)
}

fn render_roll_report(
    state: &FullStateDto,
    roll: &str,
    format: &str,
) -> Result<(ReportExportResultDto, Vec<u8>), String> {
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
        // The app keeps the newest take first; a report runs in recording order.
        .rev()
        .filter(|t| t.roll == roll)
        .map(|t| {
            let sr = t.sample_rate.unwrap_or(state.sample_rate).max(1);
            let duration_frames = (t.duration_secs.max(0.0) * f64::from(sr)).round() as u64;
            // Without the file, all that is left is the take list and today's settings.
            let facts = file_facts(t.file_path.as_deref()).unwrap_or_else(|| FileFacts {
                rate: fps,
                time_reference: tc_str_to_samples(&t.tc_start, &state.fps, sr).unwrap_or(0),
                bit_depth: state.bit_depth,
                user_bits: String::new(),
                tracks: (1u16..)
                    .zip(&t.track_names)
                    .map(|(channel_index, name)| ReportTrackInfo {
                        channel_index,
                        name: name.clone(),
                        is_mix: tracks.iter().any(|a| a.is_mix && a.name == *name),
                    })
                    .collect(),
            });
            let end = facts.time_reference.saturating_add(duration_frames);
            ReportTakeEntry {
                project: state.project.clone(),
                roll: t.roll.clone(),
                scene: t.scene.clone(),
                take: format!("{:02}", t.take),
                tc_start: t.tc_start.clone(),
                tc_end: samples_to_tc_str(end, facts.rate, sr),
                user_bits: facts.user_bits,
                duration_secs: t.duration_secs,
                duration_tc: format_duration_tc(t.duration_secs, facts.rate),
                time_reference_samples: facts.time_reference,
                duration_frames,
                circled: t.circled,
                wild_track: t.wild_track,
                false_take: t.false_take,
                ltc_free_run: t.notes.contains(crate::timecode::tc_engine::LTC_LOST_NOTE),
                driver_auto_reset: false,
                notes: t.notes.clone(),
                file_uid: t.id.clone(),
                sample_rate: sr,
                bit_depth: facts.bit_depth,
                channels: t.track_count as u16,
                filename: t.filename.clone(),
                source_path: t
                    .file_path
                    .clone()
                    .unwrap_or_else(|| format!("{}/{}/{}", state.project, t.roll, t.filename)),
                sha256_hex: t.sha256.clone().unwrap_or_default(),
                verified_mirror: t.mirror_verified == Some(true),
                tracks: facts.tracks,
                cues: Vec::new(),
            }
        })
        .collect();

    // The roster of the page: as last recorded, not as named by now.
    let tracks = takes
        .last()
        .map(|t| t.tracks.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or(tracks);
    let data = RollReportData {
        production: ProductionInfo {
            production_name: state.project.clone(),
            roll: roll.to_owned(),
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
            // The mark at the start lets Excel show accents.
            let bytes = format!("\u{feff}{csv}").into_bytes();
            let report = ReportExportResultDto {
                format: "CSV".into(),
                filename: format!("{}_{roll}_SoundReport.csv", state.project),
                byte_len: bytes.len(),
                not_saved: None,
                preview: csv,
            };
            Ok((report, bytes))
        }
        "ale" => {
            let ale = render_avid_ale(&data).map_err(|e| e.to_string())?;
            let bytes = ale.clone().into_bytes();
            let report = ReportExportResultDto {
                format: "ALE".into(),
                filename: format!("{}_{roll}.ale", state.project),
                byte_len: ale.len(),
                not_saved: None,
                preview: ale,
            };
            Ok((report, bytes))
        }
        "rpp" => {
            let rpp = render_reaper_rpp(&data).map_err(|e| e.to_string())?;
            let bytes = rpp.clone().into_bytes();
            let report = ReportExportResultDto {
                format: "RPP".into(),
                filename: format!("{}_{roll}.RPP", state.project),
                byte_len: rpp.len(),
                not_saved: None,
                preview: rpp,
            };
            Ok((report, bytes))
        }
        "pdf" => {
            let cfg = PdfReportConfig {
                page_format: PageFormat::LetterLandscape,
                logo: None,
            };
            let bytes = render_sound_report_pdf(&data, &cfg).map_err(|e| e.to_string())?;
            let report = ReportExportResultDto {
                format: "PDF".into(),
                filename: format!("{}_{roll}_SoundReport.pdf", state.project),
                byte_len: bytes.len(),
                not_saved: None,
                preview: format!(
                    "PDF 1.4 Landscape generated ({} bytes, {} takes)",
                    bytes.len(),
                    data.takes.len()
                ),
            };
            Ok((report, bytes))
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

#[cfg(test)]
#[path = "report_bridge_tests.rs"]
mod tests;

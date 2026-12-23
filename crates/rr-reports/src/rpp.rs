//! REAPER `.RPP` review session exporter (`BUILD_PLAN.md` Milestone 4, `SIGNATURE_FEATURES.md` §4).
//!
//! Places every take at its exact BEXT `TimeReference` position on the timeline so mixers and
//! post-production teams can open a full Roll review session in 1 click.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use rr_timecode::FrameRate;

use crate::error::Result;
use crate::model::{validate_report_data, ReportTakeEntry, RollReportData};

/// Render a REAPER `.RPP` project file placing all takes by exact BEXT `TimeReference`.
pub fn render_reaper_rpp(data: &RollReportData) -> Result<String> {
    validate_report_data(data)?;
    let p = &data.production;

    let mut out = String::with_capacity(2048 + data.takes.len() * 512);
    let saved_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = writeln!(
        out,
        "<REAPER_PROJECT 0.1 \"7.0/resonate-recorder\" {saved_at}"
    );
    let _ = writeln!(out, "  SAMPLERATE {} 1 0", p.sample_rate.max(1));
    let _ = writeln!(
        out,
        "  SMPTESYNC 0 {} 100 40 1000 300 0 0 1 0 0",
        rpp_sync_rate(p.fps)
    );
    let (base, kind) = rpp_time_base(p.fps);
    let _ = writeln!(out, "  TIMEMODE 5 5 -1 {base} {kind} 0 -1");
    let _ = writeln!(
        out,
        "  NOTES 0 0\n  |Resonate Recorder Review Session — {} / Roll {}\n  |Mixer: {} | Boom: {}\n",
        sanitize_rpp_line(&p.production_name),
        sanitize_rpp_line(&p.roll),
        sanitize_rpp_line(&p.sound_mixer),
        sanitize_rpp_line(&p.boom_op),
    );

    // Project timeline markers for take starts and embedded cue points
    let mut marker_id = 1u32;
    for take in &data.takes {
        let start_sec = samples_to_seconds(take.time_reference_samples, take.sample_rate);
        let color = if take.false_take {
            0x0180_8080u32
        } else if take.circled {
            0x012E_CC71u32
        } else if take.wild_track {
            0x01F3_9C12u32
        } else {
            0x0134_98DBu32
        };
        let label = format!("Sc{} {}", take.scene, take.take);
        let _ = writeln!(
            out,
            "  MARKER {marker_id} {start_sec:.6} \"{}\" 0 {color} 1 R",
            escape_rpp_quoted(&label)
        );
        marker_id = marker_id.saturating_add(1);

        for cue in &take.cues {
            let cue_sec = start_sec + samples_to_seconds(cue.sample_offset, take.sample_rate);
            let _ = writeln!(
                out,
                "  MARKER {marker_id} {cue_sec:.6} \"{}\" 0 16777215 1 R",
                escape_rpp_quoted(&cue.label)
            );
            marker_id = marker_id.saturating_add(1);
        }
    }

    // Track 1: Polyphonic Roll Timeline (plays all channels or routes via REAPER multichannel track)
    let max_ch = data
        .takes
        .iter()
        .map(|t| t.channels)
        .max()
        .unwrap_or(2)
        .max(2);
    let rpp_ch = if max_ch % 2 == 1 { max_ch + 1 } else { max_ch };

    out.push_str("  <TRACK\n");
    let _ = writeln!(
        out,
        "    NAME \"Roll {} Poly Takes\"",
        escape_rpp_quoted(&p.roll)
    );
    let _ = writeln!(out, "    NCHAN {rpp_ch}");
    out.push_str("    VOLPAN 1 0 -1 -1 1\n");
    out.push_str("    MUTESOLO 0 0 0\n");

    for take in &data.takes {
        write_rpp_item(&mut out, take);
    }

    out.push_str("  >\n");
    out.push_str(">\n");
    Ok(out)
}

/// Write a REAPER `.RPP` project file to `output_path`.
pub fn write_reaper_rpp(data: &RollReportData, output_path: &Path) -> Result<usize> {
    let rpp = render_reaper_rpp(data)?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, rpp.as_bytes())?;
    Ok(rpp.len())
}

fn write_rpp_item(out: &mut String, take: &ReportTakeEntry) {
    let pos = samples_to_seconds(take.time_reference_samples, take.sample_rate);
    let len = take.duration_secs.max(0.001);
    let mute = if take.false_take { 1 } else { 0 };
    let item_name = if take.false_take {
        format!("[FALSE] Sc{} {} ({})", take.scene, take.take, take.filename)
    } else {
        format!("Sc{} {} ({})", take.scene, take.take, take.filename)
    };

    out.push_str("    <ITEM\n");
    let _ = writeln!(out, "      POSITION {pos:.6}");
    let _ = writeln!(out, "      LENGTH {len:.6}");
    let _ = writeln!(out, "      MUTE {mute} 0");
    let _ = writeln!(out, "      NAME \"{}\"", escape_rpp_quoted(&item_name));
    if !take.notes.trim().is_empty() {
        let _ = writeln!(
            out,
            "      <NOTES\n        |{}\n      >",
            sanitize_rpp_line(&take.notes)
        );
    }
    out.push_str("      <SOURCE WAVE\n");
    let _ = writeln!(
        out,
        "        FILE \"{}\"",
        escape_rpp_quoted(&take.source_path)
    );
    out.push_str("      >\n");
    out.push_str("    >\n");
}

fn samples_to_seconds(samples: u64, sample_rate: u32) -> f64 {
    if sample_rate == 0 {
        0.0
    } else {
        samples as f64 / sample_rate as f64
    }
}

/// Project frame rate as REAPER stores it: whole frames per second, and 0 = exactly that,
/// 1 = 29.97 drop frame, 2 = 0.1 % slower without dropping (23.976, 29.97 ND).
fn rpp_time_base(fps: FrameRate) -> (u8, u8) {
    match fps {
        FrameRate::Fps23_976 => (24, 2),
        FrameRate::Fps24 => (24, 0),
        FrameRate::Fps25 => (25, 0),
        FrameRate::Fps29_97Df => (30, 1),
        FrameRate::Fps29_97Ndf => (30, 2),
        FrameRate::Fps30 => (30, 0),
    }
}

/// Frames per second in the timecode synchronisation settings.
fn rpp_sync_rate(fps: FrameRate) -> &'static str {
    match fps {
        FrameRate::Fps23_976 => "23.976024",
        FrameRate::Fps24 => "24",
        FrameRate::Fps25 => "25",
        FrameRate::Fps29_97Df | FrameRate::Fps29_97Ndf => "29.970030",
        FrameRate::Fps30 => "30",
    }
}

fn escape_rpp_quoted(s: &str) -> String {
    s.replace('\\', "/")
        .replace('"', "'")
        .replace(['\r', '\n'], " ")
}

fn sanitize_rpp_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

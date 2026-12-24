//! Avid Log Exchange (ALE) exporter for Avid Media Composer (`SPEC.md` §2.2.5, MIXER_JUDGMENT §5).

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use rr_timecode::FrameRate;

use crate::error::Result;
use crate::model::{validate_report_data, ReportTakeEntry, RollReportData};

/// Render a `RollReportData` as a standards-compliant tab-delimited Avid ALE file.
pub fn render_avid_ale(data: &RollReportData) -> Result<String> {
    validate_report_data(data)?;
    let p = &data.production;

    let max_tracks = data
        .takes
        .iter()
        .map(|t| t.tracks.len())
        .max()
        .unwrap_or(data.tracks.len())
        .min(64);

    let mut out = String::with_capacity(512 + data.takes.len() * 256);
    out.push_str("Heading\r\n");
    out.push_str("FIELD_DELIM\tTABS\r\n");
    out.push_str("VIDEO_FORMAT\t1080\r\n");
    let _ = writeln!(
        out,
        "AUDIO_FORMAT\t{}kHz\r",
        f64::from(p.sample_rate) / 1000.0
    );
    let _ = writeln!(out, "FPS\t{}\r", ale_fps_header(p.fps));
    out.push_str("\r\n");

    let mut columns = vec![
        "Name".to_owned(),
        "Tracks".to_owned(),
        "Start".to_owned(),
        "End".to_owned(),
        "Duration".to_owned(),
        "Tape".to_owned(),
        "Soundroll".to_owned(),
        "Scene".to_owned(),
        "Take".to_owned(),
        "Circled".to_owned(),
        "Wild".to_owned(),
        "FalseTake".to_owned(),
        "Comments".to_owned(),
        "Source File".to_owned(),
        "Audio SR".to_owned(),
        "Audio Bit Depth".to_owned(),
        "File UID".to_owned(),
        "Project".to_owned(),
    ];
    for idx in 1..=max_tracks {
        columns.push(format!("Trk{idx}"));
    }

    out.push_str("Column\r\n");
    out.push_str(&columns.join("\t"));
    out.push_str("\r\n\r\n");
    out.push_str("Data\r\n");

    for take in &data.takes {
        let mut row = Vec::with_capacity(columns.len());
        row.push(sanitize_ale(&take.filename));
        row.push(format_ale_tracks(take.channels));
        row.push(sanitize_ale(&take.tc_start));
        row.push(sanitize_ale(&take.tc_end));
        row.push(sanitize_ale(&take.duration_tc));
        row.push(sanitize_ale(&take.roll));
        row.push(sanitize_ale(&take.roll));
        row.push(sanitize_ale(&take.scene));
        row.push(sanitize_ale(&take.take));
        row.push(if take.circled { "TRUE" } else { "FALSE" }.to_owned());
        row.push(if take.wild_track { "TRUE" } else { "FALSE" }.to_owned());
        row.push(if take.false_take { "TRUE" } else { "FALSE" }.to_owned());
        row.push(sanitize_ale(&build_ale_comment(take)));
        row.push(sanitize_ale(&take.source_path));
        row.push(take.sample_rate.to_string());
        row.push(take.bit_depth.to_string());
        row.push(sanitize_ale(&take.file_uid));
        row.push(sanitize_ale(&take.project));

        for idx in 0..max_tracks {
            let name = take
                .tracks
                .get(idx)
                .map(|t| sanitize_ale(&t.name))
                .unwrap_or_default();
            row.push(name);
        }

        out.push_str(&row.join("\t"));
        out.push_str("\r\n");
    }

    Ok(out)
}

/// Write an Avid ALE file to `output_path`.
pub fn write_avid_ale(data: &RollReportData, output_path: &Path) -> Result<usize> {
    let ale = render_avid_ale(data)?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, ale.as_bytes())?;
    Ok(ale.len())
}

fn ale_fps_header(fps: FrameRate) -> &'static str {
    match fps {
        FrameRate::Fps23_976 => "23.976",
        FrameRate::Fps24 => "24",
        FrameRate::Fps25 => "25",
        FrameRate::Fps29_97Df | FrameRate::Fps29_97Ndf => "29.97",
        FrameRate::Fps30 => "30",
    }
}

fn format_ale_tracks(channels: u16) -> String {
    let mut s = String::from("A");
    for ch in 1..=channels.min(64) {
        let _ = write!(s, "{ch}");
    }
    s
}

fn build_ale_comment(take: &ReportTakeEntry) -> String {
    let mut parts = Vec::new();
    if take.false_take {
        parts.push("[FALSE TAKE]".to_owned());
    }
    if take.ltc_free_run {
        parts.push("[LTC FREE-RUN]".to_owned());
    }
    if take.driver_auto_reset {
        parts.push("[DRIVER AUTO-RESET]".to_owned());
    }
    if !take.notes.trim().is_empty() {
        parts.push(take.notes.trim().to_owned());
    }
    parts.join(" ")
}

fn sanitize_ale(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\t' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect()
}

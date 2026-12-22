//! RFC 4180 CSV Sound Report exporter (`SPEC.md` §2.2.5, Q21).

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::error::Result;
use crate::model::{validate_report_data, RollReportData};

/// Standard CSV header matching `SPEC.md` §2.2.5 plus verification & diagnostic columns.
pub const CSV_HEADER: &str = "Project,Roll,Scene,Take,Timecode Start,Timecode End,Duration,\
Circled,Wild Track,False Take,LTC Free-Run,Driver Auto-Reset,Notes,File UID,\
Sample Rate,Bit Depth,Channel Count,Filename,SHA-256,Verified Mirror,User Bits";

/// Render a `RollReportData` into an RFC 4180 CSV string (CRLF line endings).
pub fn render_sound_report_csv(data: &RollReportData) -> Result<String> {
    validate_report_data(data)?;
    let mut out = String::with_capacity(256 + data.takes.len() * 192);
    out.push_str(CSV_HEADER);
    out.push_str("\r\n");

    for take in &data.takes {
        let fields = [
            csv_escape(&take.project),
            csv_escape(&take.roll),
            csv_escape(&take.scene),
            csv_escape(&take.take),
            csv_escape(&take.tc_start),
            csv_escape(&take.tc_end),
            csv_escape(&take.duration_tc),
            bool_str(take.circled).to_owned(),
            bool_str(take.wild_track).to_owned(),
            bool_str(take.false_take).to_owned(),
            bool_str(take.ltc_free_run).to_owned(),
            bool_str(take.driver_auto_reset).to_owned(),
            csv_escape(&take.notes),
            csv_escape(&take.file_uid),
            take.sample_rate.to_string(),
            take.bit_depth.to_string(),
            take.channels.to_string(),
            csv_escape(&take.filename),
            csv_escape(&take.sha256_hex),
            bool_str(take.verified_mirror).to_owned(),
            csv_escape(&take.user_bits),
        ];
        let _ = writeln!(out, "{}\r", fields.join(","));
    }

    Ok(out)
}

/// Write a CSV Sound Report to `output_path`.
pub fn write_sound_report_csv(data: &RollReportData, output_path: &Path) -> Result<usize> {
    let csv = render_sound_report_csv(data)?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, csv.as_bytes())?;
    Ok(csv.len())
}

/// RFC 4180 field escaper: quotes any field containing comma, quote, CR, or LF.
pub fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\r', '\n']) {
        let mut escaped = String::with_capacity(field.len() + 2);
        escaped.push('"');
        for ch in field.chars() {
            if ch == '"' {
                escaped.push_str("\"\"");
            } else {
                escaped.push(ch);
            }
        }
        escaped.push('"');
        escaped
    } else {
        field.to_owned()
    }
}

fn bool_str(v: bool) -> &'static str {
    if v {
        "TRUE"
    } else {
        "FALSE"
    }
}

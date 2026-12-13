//! Sound Devices-compatible `bext.Description` dual-metadata key-value formatting & parsing.

use crate::ixml::IxmlMetadata;

/// Format Sound Devices-compatible `bext.Description` key-value lines bounded strictly to 256 bytes.
pub fn format_sound_devices_description(ixml: &IxmlMetadata, filename: Option<&str>) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(8 + ixml.tracks.len());
    lines.push(format!("sPROJECT={}", clean_desc_val(&ixml.project)));
    lines.push(format!("sSCENE={}", clean_desc_val(&ixml.scene)));
    lines.push(format!("sTAKE={}", clean_desc_val(&ixml.take)));
    lines.push(format!("sTAPE={}", clean_desc_val(&ixml.tape)));
    lines.push(format!(
        "sCIRCLED={}",
        if ixml.circled { "TRUE" } else { "FALSE" }
    ));
    if ixml.wild_track {
        lines.push("sWILD=TRUE".to_owned());
    }
    if ixml.false_take {
        lines.push("sFALSE=TRUE".to_owned());
    }
    if let Some(fname) = filename {
        if !fname.is_empty() {
            lines.push(format!("sFILENAME={}", clean_desc_val(fname)));
        }
    }
    for trk in &ixml.tracks {
        lines.push(format!(
            "sTRK{}={}",
            trk.interleave_index,
            clean_desc_val(&trk.name)
        ));
    }
    if !ixml.note.is_empty() {
        lines.push(format!("sNOTE={}", clean_desc_val(&ixml.note)));
    }

    let mut out = String::new();
    for line in lines {
        let sep = if out.is_empty() { "" } else { "\r\n" };
        if out.len() + sep.len() + line.len() <= 256 {
            out.push_str(sep);
            out.push_str(&line);
        } else {
            break;
        }
    }
    out
}

/// Parse `key=value` lines from a Sound Devices-formatted `bext.Description`.
pub fn parse_sound_devices_description(desc: &str) -> Vec<(String, String)> {
    desc.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let (k, v) = trimmed.split_once('=')?;
            Some((k.trim().to_owned(), v.trim().to_owned()))
        })
        .collect()
}

fn clean_desc_val(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\r' | '\n' => ' ',
            c if c.is_ascii() && !c.is_ascii_control() => c,
            _ => '?',
        })
        .collect()
}

//! Pure-Rust PDF text extraction with FlateDecode decompression and 2-up half-page
//! coordinate splitting (`SIDES_INTEGRATION.md` §1).
//!
//! Parses standard PDF `BT ... ET` text objects (`Tj`, `TJ`, `Td`, `TD`, `Tm`, `'`) from
//! both uncompressed and zlib/FlateDecode compressed content streams using pure-Rust `flate2`
//! (`miniz_oxide`), keeping zero C/native dependencies for instant Windows x64 cross-compiles.

use std::io::Read;

use flate2::read::{DeflateDecoder, ZlibDecoder};

use crate::error::{IntelligenceError, Result};

const MAX_DECOMPRESSED_STREAM_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_PDF_STREAM_BYTES: usize = 32 * 1024 * 1024;
const MAX_PDF_STREAMS: usize = 4096;

/// Extracted raw pages and layout metadata from a PDF byte buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedPdfText {
    pub pages: Vec<String>,
    pub two_up_detected: bool,
}

#[derive(Debug, Clone)]
struct PositionedSpan {
    x: f32,
    y: f32,
    text: String,
}

/// Extract ordered text pages from raw PDF bytes, auto-detecting and splitting 2-up half-page sides.
pub fn extract_pdf_text(pdf_bytes: &[u8]) -> Result<ExtractedPdfText> {
    if !pdf_bytes.starts_with(b"%PDF") {
        return Err(IntelligenceError::Parser(
            "input does not start with %PDF header".into(),
        ));
    }

    let streams = collect_content_streams(pdf_bytes);
    let mut pages = Vec::new();
    let mut two_up_any = false;

    for stream in streams {
        let spans = parse_text_spans(&stream);
        if spans.is_empty() {
            continue;
        }
        let (page_texts, is_two_up) = layout_spans_to_pages(&spans);
        if is_two_up {
            two_up_any = true;
        }
        pages.extend(page_texts);
    }

    if pages.is_empty() {
        return Err(IntelligenceError::Parser(
            "no readable PDF text streams found (use Raw PDF toggle or FDX/text)".into(),
        ));
    }

    Ok(ExtractedPdfText {
        pages,
        two_up_detected: two_up_any,
    })
}

fn collect_content_streams(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut total_bytes = 0usize;
    let mut pos = 0usize;
    while out.len() < MAX_PDF_STREAMS && total_bytes < MAX_TOTAL_PDF_STREAM_BYTES {
        let Some(rel) = find_bytes(&data[pos..], b"stream") else {
            break;
        };
        let start_kw = pos + rel;
        let dict_start = start_kw.saturating_sub(512);
        let dict_slice = &data[dict_start..start_kw];
        let mut s = start_kw + 6;
        if s < data.len() && data[s] == b'\r' {
            s += 1;
        }
        if s < data.len() && data[s] == b'\n' {
            s += 1;
        }
        let Some(end_rel) = find_bytes(&data[s..], b"endstream") else {
            break;
        };
        let raw_slice = trim_trailing_eol(&data[s..s + end_rel]);
        let is_flate = find_bytes(dict_slice, b"FlateDecode").is_some();

        let candidate = if !is_flate && looks_like_text_stream(raw_slice) {
            Some(raw_slice.to_vec())
        } else if let Some(decompressed) = try_flate_decompress(raw_slice) {
            looks_like_text_stream(&decompressed).then_some(decompressed)
        } else if looks_like_text_stream(raw_slice) {
            Some(raw_slice.to_vec())
        } else {
            None
        };
        if let Some(buf) = candidate {
            if total_bytes.saturating_add(buf.len()) <= MAX_TOTAL_PDF_STREAM_BYTES {
                total_bytes += buf.len();
                out.push(buf);
            } else {
                break;
            }
        }
        pos = s + end_rel + 9;
    }
    out
}

fn trim_trailing_eol(mut slice: &[u8]) -> &[u8] {
    while let Some(&last) = slice.last() {
        if last == b'\r' || last == b'\n' {
            slice = &slice[..slice.len() - 1];
        } else {
            break;
        }
    }
    slice
}

fn looks_like_text_stream(bytes: &[u8]) -> bool {
    (find_bytes(bytes, b"BT").is_some() && find_bytes(bytes, b"ET").is_some())
        || find_bytes(bytes, b"Tj").is_some()
        || find_bytes(bytes, b"TJ").is_some()
}

fn try_flate_decompress(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() < 2 {
        return None;
    }
    let mut out = Vec::new();
    let mut zlib = ZlibDecoder::new(raw).take(MAX_DECOMPRESSED_STREAM_BYTES);
    if zlib.read_to_end(&mut out).is_ok() && !out.is_empty() {
        return Some(out);
    }
    out.clear();
    let mut deflate = DeflateDecoder::new(raw).take(MAX_DECOMPRESSED_STREAM_BYTES);
    if deflate.read_to_end(&mut out).is_ok() && !out.is_empty() {
        return Some(out);
    }
    None
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Split inline PDF content streams into operator-aligned lines so single-line streams parse cleanly.
fn normalize_stream_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut paren_depth = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && paren_depth > 0 && i + 1 < bytes.len() {
            current.push(b as char);
            current.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if b == b'(' {
            paren_depth += 1;
            current.push('(');
            i += 1;
            continue;
        }
        if b == b')' && paren_depth > 0 {
            paren_depth -= 1;
            current.push(')');
            i += 1;
            continue;
        }
        if paren_depth == 0 && (b == b'\n' || b == b'\r') {
            if !current.trim().is_empty() {
                lines.push(current.trim().to_owned());
            }
            current.clear();
            i += 1;
            continue;
        }
        current.push(b as char);
        i += 1;
        // After a space there is nothing new to find, and looking again for each one of a long
        // run would take forever.
        if paren_depth == 0
            && !b.is_ascii_whitespace()
            && is_operator_boundary(&current, bytes.get(i).copied())
        {
            lines.push(current.trim().to_owned());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        lines.push(current.trim().to_owned());
    }
    lines
}

fn is_operator_boundary(buf: &str, next: Option<u8>) -> bool {
    let next_is_sep =
        next.is_none_or(|c| c.is_ascii_whitespace() || c == b'[' || c == b'(' || c == b'/');
    if !next_is_sep {
        return false;
    }
    let trimmed = buf.trim_end();
    for op in ["BT", "ET", "Tm", "Td", "TD", "TL", "T*", "TJ", "Tj"] {
        if let Some(prefix) = trimmed.strip_suffix(op) {
            if prefix.is_empty()
                || prefix.ends_with(|c: char| c.is_ascii_whitespace() || c == ']' || c == ')')
            {
                return true;
            }
        }
    }
    false
}

fn parse_text_spans(stream: &[u8]) -> Vec<PositionedSpan> {
    let text = String::from_utf8_lossy(stream);
    let mut spans = Vec::new();
    let mut cur_x = 0.0f32;
    let mut cur_y = 700.0f32;
    let mut leading = 12.0f32;
    let mut in_bt = false;

    for line in normalize_stream_lines(&text) {
        if line == "BT" || line.ends_with(" BT") || line.starts_with("BT ") {
            in_bt = true;
            cur_x = 0.0;
            cur_y = 700.0;
        }
        if !in_bt {
            continue;
        }
        if line.ends_with("Tm") {
            if let Some((tx, ty)) = parse_tm_coords(&line) {
                cur_x = tx;
                cur_y = ty;
            }
        } else if line.ends_with("Td") || line.ends_with("TD") {
            if let Some((dx, dy)) = parse_td_coords(&line) {
                cur_x += dx;
                cur_y += dy;
            }
        } else if line.ends_with("TL") {
            if let Some(val) = line
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f32>().ok())
            {
                leading = val.abs().max(6.0);
            }
        } else if line == "T*" {
            cur_y -= leading;
        }

        if line.ends_with("TJ") || line.ends_with("Tj") || line.ends_with('\'') {
            if line.ends_with('\'') {
                cur_y -= leading;
            }
            let extracted = extract_pdf_literals(&line);
            if !extracted.trim().is_empty() {
                spans.push(PositionedSpan {
                    x: cur_x,
                    y: cur_y,
                    text: extracted,
                });
            }
        }

        if line == "ET" || line.ends_with(" ET") {
            in_bt = false;
        }
    }
    spans
}

fn parse_tm_coords(line: &str) -> Option<(f32, f32)> {
    let idx = line.rfind("Tm")?;
    let nums: Vec<f32> = line[..idx]
        .split_whitespace()
        .filter_map(|t| t.parse::<f32>().ok())
        .collect();
    if nums.len() >= 6 {
        Some((nums[nums.len() - 2], nums[nums.len() - 1]))
    } else {
        None
    }
}

fn parse_td_coords(line: &str) -> Option<(f32, f32)> {
    let idx = line.rfind("Td").or_else(|| line.rfind("TD"))?;
    let nums: Vec<f32> = line[..idx]
        .split_whitespace()
        .filter_map(|t| t.parse::<f32>().ok())
        .collect();
    if nums.len() >= 2 {
        Some((nums[nums.len() - 2], nums[nums.len() - 1]))
    } else {
        None
    }
}

fn extract_pdf_literals(line: &str) -> String {
    let mut out = String::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let in_array = line.contains('[') && line.contains(']');

    while i < bytes.len() {
        if bytes[i] == b'(' {
            i += 1;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                match bytes[i] {
                    b'\\' if i + 1 < bytes.len() => {
                        i += 1;
                        let ch = match bytes[i] {
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            other => other as char,
                        };
                        out.push(ch);
                    }
                    b'(' => {
                        depth += 1;
                        out.push('(');
                    }
                    b')' => {
                        depth -= 1;
                        if depth > 0 {
                            out.push(')');
                        }
                    }
                    other => out.push(other as char),
                }
                i += 1;
            }
        } else if in_array && bytes[i] == b'-' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            if let Ok(kern) = line[start..i].parse::<f32>() {
                if kern <= -180.0 && !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Detect 2-up half-page landscape sides (left x < 390pt, right x >= 390pt) and emit left then right.
fn layout_spans_to_pages(spans: &[PositionedSpan]) -> (Vec<String>, bool) {
    let mut left_count = 0usize;
    let mut right_count = 0usize;
    let gutter_x = 390.0f32;
    for sp in spans {
        if sp.x < gutter_x - 20.0 {
            left_count += 1;
        } else if sp.x >= gutter_x + 20.0 {
            right_count += 1;
        }
    }
    let is_two_up = left_count >= 3 && right_count >= 3;
    if !is_two_up {
        return (vec![spans_to_text(spans)], false);
    }
    let left: Vec<PositionedSpan> = spans.iter().filter(|s| s.x < gutter_x).cloned().collect();
    let right: Vec<PositionedSpan> = spans.iter().filter(|s| s.x >= gutter_x).cloned().collect();
    (vec![spans_to_text(&left), spans_to_text(&right)], true)
}

fn spans_to_text(spans: &[PositionedSpan]) -> String {
    let mut sorted = spans.to_vec();
    sorted.sort_by(|a, b| {
        b.y.partial_cmp(&a.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut lines: Vec<String> = Vec::new();
    let mut last_y: Option<f32> = None;
    for sp in sorted {
        let same_row = last_y.is_some_and(|ly| (ly - sp.y).abs() < 4.0);
        if same_row {
            if let Some(last) = lines.last_mut() {
                last.push_str("  ");
                last.push_str(&sp.text);
            }
        } else {
            lines.push(sp.text);
            last_y = Some(sp.y);
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::write::ZlibEncoder;
    use flate2::Compression;

    use super::*;

    #[test]
    fn extracts_flatedecode_compressed_tj_and_tj_array_streams() {
        let content = concat!(
            "BT /F1 12 Tf 72 720 Td (12A INT. WAREHOUSE - NIGHT) Tj ",
            "0 -24 Td (ALEX) Tj ",
            "0 -14 Td [(Keep) -240 (the) -240 (generator) -240 (quiet.)] TJ ET"
        );
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(content.as_bytes()).expect("zlib write");
        let compressed = enc.finish().expect("zlib finish");

        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n1 0 obj\n<< /Filter /FlateDecode /Length ");
        pdf.extend_from_slice(compressed.len().to_string().as_bytes());
        pdf.extend_from_slice(b" >>\nstream\n");
        pdf.extend_from_slice(&compressed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n%%EOF\n");

        let extracted = extract_pdf_text(&pdf).expect("flate pdf extract");
        assert_eq!(extracted.pages.len(), 1);
        assert!(extracted.pages[0].contains("12A INT. WAREHOUSE - NIGHT"));
        assert!(extracted.pages[0].contains("ALEX"));
        assert!(extracted.pages[0].contains("Keep the generator quiet."));
    }
}

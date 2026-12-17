//! Pure-Rust PDF text extraction with 2-up half-page coordinate splitting (`SIDES_INTEGRATION.md` §1).
//!
//! Parses standard PDF `BT ... ET` text objects (`Tj`, `TJ`, `Td`, `TD`, `Tm`, `'`) from
//! uncompressed content streams (and falls back gracefully on plain UTF-8 screenplay text),
//! keeping zero C/native dependencies so Windows x64 cross-compile stays instant.

use crate::error::{IntelligenceError, Result};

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
            "no readable uncompressed PDF text streams found (use Raw PDF toggle or FDX/text)"
                .into(),
        ));
    }

    Ok(ExtractedPdfText {
        pages,
        two_up_detected: two_up_any,
    })
}

fn collect_content_streams(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = find_bytes(&data[pos..], b"stream") {
        let start_kw = pos + rel;
        // Skip dictionary check: ignore FlateDecode binary streams that lack BT/ET markers.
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
        let slice = &data[s..s + end_rel];
        if find_bytes(slice, b"BT").is_some() && find_bytes(slice, b"ET").is_some() {
            out.push(slice.to_vec());
        }
        pos = s + end_rel + 9;
    }
    out
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_text_spans(stream: &[u8]) -> Vec<PositionedSpan> {
    let text = String::from_utf8_lossy(stream);
    let mut spans = Vec::new();
    let mut cur_x = 0.0f32;
    let mut cur_y = 700.0f32;
    let mut leading = 12.0f32;
    let mut in_bt = false;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line == "BT" || line.starts_with("BT ") {
            in_bt = true;
            cur_x = 0.0;
            cur_y = 700.0;
        }
        if !in_bt {
            continue;
        }
        if line.contains("Tm") {
            if let Some((tx, ty)) = parse_tm_coords(line) {
                cur_x = tx;
                cur_y = ty;
            }
        } else if line.contains("Td") || line.contains("TD") {
            if let Some((dx, dy)) = parse_td_coords(line) {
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

        if line.contains("TJ") || line.contains("Tj") || line.ends_with('\'') {
            if line.ends_with('\'') {
                cur_y -= leading;
            }
            let extracted = extract_pdf_literals(line);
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
    let idx = line.find("Tm")?;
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
    let idx = line.find("Td").or_else(|| line.find("TD"))?;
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

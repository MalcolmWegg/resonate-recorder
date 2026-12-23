//! Pure-Rust PDF 1.4 low-level document writer with Type1 fonts, PNG XObject embedding
//! (via PDF `/FlateDecode` PNG Predictor 15), and vector SVG primitive rendering.

use std::fmt::Write as _;

use crate::error::{ReportError, Result};

/// Built-in PDF Type1 standard font aliases registered on every page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfFont {
    Helvetica,
    HelveticaBold,
    HelveticaOblique,
    Courier,
    CourierBold,
}

impl PdfFont {
    pub const fn resource_name(self) -> &'static str {
        match self {
            Self::Helvetica => "/F1",
            Self::HelveticaBold => "/F2",
            Self::HelveticaOblique => "/F3",
            Self::Courier => "/F4",
            Self::CourierBold => "/F5",
        }
    }
}

/// Decoded metadata + raw compressed IDAT payload of a PNG logo image.
#[derive(Debug, Clone)]
pub struct ParsedPng {
    pub width: u32,
    pub height: u32,
    pub color_space: &'static str,
    pub colors: u8,
    pub bits_per_component: u8,
    pub idat: Vec<u8>,
}

/// Parse an 8-bit non-interlaced RGB or Grayscale PNG for direct PDF XObject embedding.
pub fn parse_png_for_pdf(bytes: &[u8]) -> Result<ParsedPng> {
    const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 33 || bytes[..8] != SIG {
        return Err(ReportError::InvalidLogo("missing PNG signature".into()));
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut color_type = 0u8;
    let mut bit_depth = 0u8;
    let mut saw_ihdr = false;
    let mut idat = Vec::new();

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(len);
        if data_end + 4 > bytes.len() {
            return Err(ReportError::InvalidLogo("truncated PNG chunk".into()));
        }
        let chunk = &bytes[data_start..data_end];
        match kind {
            b"IHDR" => {
                if chunk.len() < 13 {
                    return Err(ReportError::InvalidLogo("invalid PNG IHDR length".into()));
                }
                width = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                height = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                bit_depth = chunk[8];
                color_type = chunk[9];
                let interlace = chunk[12];
                if width == 0 || height == 0 {
                    return Err(ReportError::InvalidLogo("zero PNG dimensions".into()));
                }
                if bit_depth != 8 || interlace != 0 {
                    return Err(ReportError::InvalidLogo(
                        "only 8-bit non-interlaced PNG logos are supported".into(),
                    ));
                }
                saw_ihdr = true;
            }
            b"IDAT" => idat.extend_from_slice(chunk),
            b"IEND" => break,
            _ => {}
        }
        pos = data_end + 4;
    }

    if !saw_ihdr || idat.is_empty() {
        return Err(ReportError::InvalidLogo(
            "PNG missing IHDR or IDAT payload".into(),
        ));
    }

    let (color_space, colors) = match color_type {
        0 => ("/DeviceGray", 1),
        2 => ("/DeviceRGB", 3),
        other => {
            return Err(ReportError::InvalidLogo(format!(
                "unsupported PNG color type {other} (use 8-bit RGB or Grayscale)"
            )));
        }
    };

    Ok(ParsedPng {
        width,
        height,
        color_space,
        colors,
        bits_per_component: bit_depth,
        idat,
    })
}

/// Content stream builder for a single PDF page.
#[derive(Debug, Default, Clone)]
pub struct PageCanvas {
    ops: String,
}

impl PageCanvas {
    pub fn new() -> Self {
        Self {
            ops: String::with_capacity(4096),
        }
    }

    pub fn set_fill_rgb(&mut self, r: f64, g: f64, b: f64) {
        let _ = writeln!(self.ops, "{r:.3} {g:.3} {b:.3} rg");
    }

    pub fn set_stroke_rgb(&mut self, r: f64, g: f64, b: f64) {
        let _ = writeln!(self.ops, "{r:.3} {g:.3} {b:.3} RG");
    }

    pub fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let _ = writeln!(self.ops, "{x:.2} {y:.2} {w:.2} {h:.2} re f");
    }

    pub fn stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64, line_width: f64) {
        let _ = writeln!(
            self.ops,
            "{line_width:.2} w {x:.2} {y:.2} {w:.2} {h:.2} re S"
        );
    }

    pub fn draw_line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, line_width: f64) {
        let _ = writeln!(
            self.ops,
            "{line_width:.2} w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S"
        );
    }

    pub fn draw_text(&mut self, font: PdfFont, size: f64, x: f64, y: f64, text: &str) {
        let escaped = escape_pdf_string(text);
        let _ = writeln!(
            self.ops,
            "BT {} {size:.2} Tf {x:.2} {y:.2} Td ({escaped}) Tj ET",
            font.resource_name()
        );
    }

    /// Place the registered `/Im1` PNG logo XObject at `(x, y)` sized `(w, h)`.
    pub fn draw_logo_xobject(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let _ = writeln!(self.ops, "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im1 Do Q");
    }

    /// Render a minimal SVG logo (`<rect>`, `<line>`, `<text>`) inside the target box.
    pub fn draw_svg_logo(&mut self, svg: &str, box_x: f64, box_y: f64, box_w: f64, box_h: f64) {
        let (vb_w, vb_h) = parse_svg_viewbox(svg).unwrap_or((100.0, 40.0));
        let scale_x = box_w / vb_w.max(1.0);
        let scale_y = box_h / vb_h.max(1.0);
        let scale = scale_x.min(scale_y);

        self.set_stroke_rgb(0.85, 0.85, 0.88);
        self.set_fill_rgb(0.18, 0.22, 0.28);
        let mut cursor = svg;
        let mut drew_any = false;

        while let Some(open) = cursor.find('<') {
            let rest = &cursor[open + 1..];
            let Some(close) = rest.find('>') else {
                break;
            };
            let tag = &rest[..close];
            if tag.starts_with("rect") {
                let x = parse_attr_f64(tag, "x").unwrap_or(0.0);
                let y = parse_attr_f64(tag, "y").unwrap_or(0.0);
                let w = parse_attr_f64(tag, "width").unwrap_or(vb_w);
                let h = parse_attr_f64(tag, "height").unwrap_or(vb_h);
                let px = box_x + x * scale;
                let py = box_y + box_h - (y + h) * scale;
                self.fill_rect(px, py, w * scale, h * scale);
                drew_any = true;
            } else if tag.starts_with("line") {
                let x1 = parse_attr_f64(tag, "x1").unwrap_or(0.0);
                let y1 = parse_attr_f64(tag, "y1").unwrap_or(0.0);
                let x2 = parse_attr_f64(tag, "x2").unwrap_or(vb_w);
                let y2 = parse_attr_f64(tag, "y2").unwrap_or(vb_h);
                self.draw_line(
                    box_x + x1 * scale,
                    box_y + box_h - y1 * scale,
                    box_x + x2 * scale,
                    box_y + box_h - y2 * scale,
                    1.0,
                );
                drew_any = true;
            } else if tag.starts_with("text") {
                let after = &rest[close + 1..];
                if let Some(end_idx) = after.find("</text>") {
                    let content = after[..end_idx].trim();
                    if !content.is_empty() {
                        self.set_fill_rgb(0.95, 0.95, 0.98);
                        self.draw_text(
                            PdfFont::HelveticaBold,
                            (box_h * 0.36).clamp(7.0, 12.0),
                            box_x + 4.0,
                            box_y + box_h * 0.38,
                            content,
                        );
                        drew_any = true;
                    }
                }
            }
            cursor = &rest[close + 1..];
        }

        if !drew_any {
            self.stroke_rect(box_x, box_y, box_w, box_h, 0.75);
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.ops.into_bytes()
    }
}

/// Assemble a complete, spec-compliant PDF 1.4 byte stream with exact `xref` table.
pub fn assemble_pdf(
    width_pt: f64,
    height_pt: f64,
    pages: Vec<PageCanvas>,
    png_logo: Option<&ParsedPng>,
) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = Vec::new();
    // Object 1: Catalog (placeholder, filled below)
    objects.push(Vec::new());
    // Object 2: Pages tree (placeholder)
    objects.push(Vec::new());
    // Objects 3..7: Standard Type1 fonts
    let font_specs = [
        "Helvetica",
        "Helvetica-Bold",
        "Helvetica-Oblique",
        "Courier",
        "Courier-Bold",
    ];
    for base_font in font_specs {
        objects
            .push(
                format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} /Encoding /WinAnsiEncoding >>"
                )
                .into_bytes(),
            );
    }

    // Optional Object 8: PNG Image XObject
    let logo_obj_id = if let Some(png) = png_logo {
        let mut obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} \
             /BitsPerComponent {} /Filter /FlateDecode \
             /DecodeParms << /Predictor 15 /Colors {} /BitsPerComponent {} /Columns {} >> \
             /Length {} >>\nstream\n",
            png.width,
            png.height,
            png.color_space,
            png.bits_per_component,
            png.colors,
            png.bits_per_component,
            png.width,
            png.idat.len()
        )
        .into_bytes();
        obj.extend_from_slice(&png.idat);
        obj.extend_from_slice(b"\nendstream");
        objects.push(obj);
        Some(objects.len())
    } else {
        None
    };

    let mut page_obj_ids = Vec::with_capacity(pages.len());
    for page in pages {
        let stream_bytes = page.into_bytes();
        let mut content_obj =
            format!("<< /Length {} >>\nstream\n", stream_bytes.len()).into_bytes();
        content_obj.extend_from_slice(&stream_bytes);
        content_obj.extend_from_slice(b"\nendstream");
        objects.push(content_obj);
        let content_id = objects.len();

        let xobj_entry = match logo_obj_id {
            Some(id) => format!(" /XObject << /Im1 {id} 0 R >>"),
            None => String::new(),
        };
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width_pt:.2} {height_pt:.2}] \
             /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R /F5 7 0 R >>{xobj_entry} >> \
             /Contents {content_id} 0 R >>"
        );
        objects.push(page_dict.into_bytes());
        page_obj_ids.push(objects.len());
    }

    let kids: Vec<String> = page_obj_ids.iter().map(|id| format!("{id} 0 R")).collect();
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        page_obj_ids.len()
    )
    .into_bytes();

    // Serialize header, numbered objects, exact xref, trailer, and %%EOF.
    let mut out = Vec::with_capacity(16_384);
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets = Vec::with_capacity(objects.len() + 1);
    offsets.push(0usize);

    for (idx, body) in objects.iter().enumerate() {
        let obj_num = idx + 1;
        offsets.push(out.len());
        let _ = writeln!(out_string_adapter(&mut out), "{obj_num} 0 obj");
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }

    let xref_offset = out.len();
    let total_objs = objects.len() + 1;
    let mut tail = format!("xref\n0 {total_objs}\n0000000000 65535 f \n");
    for off in &offsets[1..] {
        let _ = writeln!(tail, "{off:010} 00000 n ");
    }
    let _ = write!(
        tail,
        "trailer\n<< /Size {total_objs} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
    );
    out.extend_from_slice(tail.as_bytes());
    out
}

/// Escape PDF literal string characters. Western accents print as they are (the fonts use
/// WinAnsi, where they have the same numbers); anything else prints as `?`.
pub fn escape_pdf_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_ascii() && (c as u8) >= 0x20 => out.push(c),
            c @ '\u{A0}'..='\u{FF}' => {
                let _ = write!(out, "\\{:03o}", c as u32);
            }
            '✓' => out.push_str("OK"),
            '—' | '–' => out.push('-'),
            _ => out.push('?'),
        }
    }
    out
}

struct VecWriter<'a>(&'a mut Vec<u8>);

fn out_string_adapter(v: &mut Vec<u8>) -> VecWriter<'_> {
    VecWriter(v)
}

impl std::fmt::Write for VecWriter<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

fn parse_svg_viewbox(svg: &str) -> Option<(f64, f64)> {
    let idx = svg.find("viewBox=")?;
    let rest = &svg[idx + 8..];
    let quote = rest.chars().next()?;
    let inner = rest[1..].split(quote).next()?;
    let nums: Vec<f64> = inner
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    if nums.len() == 4 {
        Some((nums[2], nums[3]))
    } else {
        None
    }
}

fn parse_attr_f64(tag: &str, name: &str) -> Option<f64> {
    let needle = format!("{name}=");
    let idx = tag.find(&needle)?;
    let rest = &tag[idx + needle.len()..];
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = rest[1..].split(quote).next()?;
    inner.trim_end_matches("px").parse::<f64>().ok()
}

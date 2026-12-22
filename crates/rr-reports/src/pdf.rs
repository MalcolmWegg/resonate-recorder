//! Broadcast-grade PDF Sound Report renderer (Q21 strikethrough False Takes, Q22 Landscape/A4/Portrait).

use std::fs;
use std::path::Path;

use crate::error::Result;
use crate::model::{
    format_duration_tc, validate_report_data, LogoImage, PdfReportConfig, ReportTakeEntry,
    RollReportData,
};
use crate::pdf_writer::{assemble_pdf, parse_png_for_pdf, PageCanvas, ParsedPng, PdfFont};

const MARGIN_X: f64 = 32.0;
const MARGIN_TOP: f64 = 28.0;
const MARGIN_BOTTOM: f64 = 34.0;
const HEADER_HEIGHT: f64 = 82.0;
const TRACK_STRIP_HEIGHT: f64 = 22.0;
const TABLE_HEADER_HEIGHT: f64 = 18.0;
const ROW_HEIGHT: f64 = 16.0;

/// Render a `RollReportData` into a complete, multi-page PDF 1.4 byte vector.
pub fn render_sound_report_pdf(data: &RollReportData, config: &PdfReportConfig) -> Result<Vec<u8>> {
    validate_report_data(data)?;
    let (page_w, page_h) = config.page_format.dimensions_pt();
    let content_w = page_w - 2.0 * MARGIN_X;

    let parsed_png: Option<ParsedPng> = match &config.logo {
        Some(LogoImage::Png(bytes)) => Some(parse_png_for_pdf(bytes)?),
        _ => None,
    };
    let svg_logo: Option<&str> = match &config.logo {
        Some(LogoImage::Svg(markup)) => Some(markup.as_str()),
        _ => None,
    };

    let body_top = page_h - MARGIN_TOP - HEADER_HEIGHT - TRACK_STRIP_HEIGHT - 10.0;
    let body_bottom = MARGIN_BOTTOM + 16.0;
    let available_rows = ((body_top - TABLE_HEADER_HEIGHT - body_bottom) / ROW_HEIGHT)
        .floor()
        .max(1.0) as usize;

    let total_pages = data.takes.len().max(1).div_ceil(available_rows);
    let mut pages = Vec::with_capacity(total_pages);
    let cols = column_layout(content_w);
    let mut flags_buf = String::with_capacity(32);

    for page_idx in 0..total_pages {
        let start = page_idx * available_rows;
        let end = (start + available_rows).min(data.takes.len());
        let slice = if data.takes.is_empty() {
            &[][..]
        } else {
            &data.takes[start..end]
        };

        let mut canvas = PageCanvas::new();
        draw_header(
            &mut canvas,
            data,
            page_h,
            content_w,
            parsed_png.is_some(),
            svg_logo,
        );
        draw_track_roster(&mut canvas, data, page_h, content_w);
        draw_table_header(&mut canvas, body_top, content_w, &cols);

        if slice.is_empty() {
            canvas.set_fill_rgb(0.45, 0.48, 0.52);
            canvas.draw_text(
                PdfFont::HelveticaOblique,
                9.0,
                MARGIN_X + 6.0,
                body_top - TABLE_HEADER_HEIGHT - 14.0,
                "No takes recorded in this roll.",
            );
        } else {
            for (row_offset, take) in slice.iter().enumerate() {
                let row_top = body_top - TABLE_HEADER_HEIGHT - (row_offset as f64) * ROW_HEIGHT;
                draw_take_row(
                    &mut canvas,
                    take,
                    row_top,
                    content_w,
                    &cols,
                    row_offset,
                    &mut flags_buf,
                );
            }
        }

        draw_footer(
            &mut canvas,
            data,
            page_w,
            page_idx + 1,
            total_pages,
            content_w,
        );
        pages.push(canvas);
    }

    Ok(assemble_pdf(page_w, page_h, pages, parsed_png.as_ref()))
}

/// Render and write a PDF Sound Report to `output_path`.
pub fn write_sound_report_pdf(
    data: &RollReportData,
    config: &PdfReportConfig,
    output_path: &Path,
) -> Result<usize> {
    let bytes = render_sound_report_pdf(data, config)?;
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output_path, &bytes)?;
    Ok(bytes.len())
}

struct ColumnLayout {
    scene_x: f64,
    take_x: f64,
    tc_start_x: f64,
    tc_end_x: f64,
    dur_x: f64,
    flags_x: f64,
    notes_x: f64,
    notes_max_chars: usize,
}

fn column_layout(content_w: f64) -> ColumnLayout {
    let notes_x = MARGIN_X + 448.0;
    let notes_w = (MARGIN_X + content_w - notes_x).max(60.0);
    ColumnLayout {
        scene_x: MARGIN_X + 4.0,
        take_x: MARGIN_X + 58.0,
        tc_start_x: MARGIN_X + 104.0,
        tc_end_x: MARGIN_X + 188.0,
        dur_x: MARGIN_X + 272.0,
        flags_x: MARGIN_X + 344.0,
        notes_x,
        notes_max_chars: (notes_w / 4.4).floor().max(12.0) as usize,
    }
}

fn draw_header(
    canvas: &mut PageCanvas,
    data: &RollReportData,
    page_h: f64,
    content_w: f64,
    has_png_logo: bool,
    svg_logo: Option<&str>,
) {
    let p = &data.production;
    let header_y = page_h - MARGIN_TOP - HEADER_HEIGHT;

    canvas.set_fill_rgb(0.09, 0.11, 0.14);
    canvas.fill_rect(MARGIN_X, header_y, content_w, HEADER_HEIGHT);
    canvas.set_stroke_rgb(0.24, 0.28, 0.34);
    canvas.stroke_rect(MARGIN_X, header_y, content_w, HEADER_HEIGHT, 0.8);

    canvas.set_fill_rgb(0.96, 0.97, 0.99);
    canvas.draw_text(
        PdfFont::HelveticaBold,
        15.0,
        MARGIN_X + 12.0,
        header_y + HEADER_HEIGHT - 22.0,
        &format!("SOUND REPORT - {}", truncate(&p.production_name, 42)),
    );

    canvas.set_fill_rgb(0.32, 0.78, 0.56);
    canvas.draw_text(
        PdfFont::CourierBold,
        12.0,
        MARGIN_X + 12.0,
        header_y + HEADER_HEIGHT - 39.0,
        &format!(
            "ROLL: {}   DATE: {}   {} Hz / {}-bit / {} fps",
            p.roll,
            p.date,
            p.sample_rate,
            p.bit_depth,
            p.fps.label()
        ),
    );

    canvas.set_fill_rgb(0.82, 0.85, 0.90);
    canvas.draw_text(
        PdfFont::Helvetica,
        8.5,
        MARGIN_X + 12.0,
        header_y + 24.0,
        &format!(
            "Sound Mixer: {}   |   Boom Op: {}   |   Director: {}",
            non_empty(&p.sound_mixer, "-"),
            non_empty(&p.boom_op, "-"),
            non_empty(&p.director, "-")
        ),
    );
    canvas.draw_text(
        PdfFont::Helvetica,
        8.5,
        MARGIN_X + 12.0,
        header_y + 10.0,
        &format!(
            "Location: {}   |   User Bits: {}   |   Notes: {}",
            non_empty(&p.location, "-"),
            roll_user_bits(&data.takes),
            truncate(non_empty(&p.notes, "-"), 48)
        ),
    );

    let (logo_w, logo_h) = (96.0, 56.0);
    let logo_x = MARGIN_X + content_w - logo_w - 12.0;
    let logo_y = header_y + (HEADER_HEIGHT - logo_h) * 0.5;
    if has_png_logo {
        canvas.draw_logo_xobject(logo_x, logo_y, logo_w, logo_h);
    } else if let Some(svg) = svg_logo {
        canvas.draw_svg_logo(svg, logo_x, logo_y, logo_w, logo_h);
    }
}

fn draw_track_roster(canvas: &mut PageCanvas, data: &RollReportData, page_h: f64, content_w: f64) {
    let strip_y = page_h - MARGIN_TOP - HEADER_HEIGHT - TRACK_STRIP_HEIGHT - 4.0;
    canvas.set_fill_rgb(0.94, 0.95, 0.97);
    canvas.fill_rect(MARGIN_X, strip_y, content_w, TRACK_STRIP_HEIGHT);
    canvas.set_stroke_rgb(0.78, 0.80, 0.84);
    canvas.stroke_rect(MARGIN_X, strip_y, content_w, TRACK_STRIP_HEIGHT, 0.5);

    let roster = if data.tracks.is_empty() {
        "TRACKS: (per-take track metadata embedded in BWF/iXML)".to_owned()
    } else {
        let items: Vec<String> = data
            .tracks
            .iter()
            .take(12)
            .map(|t| {
                let role = if t.is_mix { "M" } else { "I" };
                format!("{}:{}({})", t.channel_index, truncate(&t.name, 12), role)
            })
            .collect();
        let suffix = if data.tracks.len() > 12 {
            format!(" +{} more", data.tracks.len() - 12)
        } else {
            String::new()
        };
        format!("TRACKS: {}{}", items.join("  "), suffix)
    };

    canvas.set_fill_rgb(0.15, 0.18, 0.22);
    canvas.draw_text(
        PdfFont::Courier,
        7.5,
        MARGIN_X + 6.0,
        strip_y + 7.5,
        &truncate(&roster, (content_w / 4.6) as usize),
    );
}

fn draw_table_header(canvas: &mut PageCanvas, body_top: f64, content_w: f64, cols: &ColumnLayout) {
    let y = body_top - TABLE_HEADER_HEIGHT;
    canvas.set_fill_rgb(0.18, 0.21, 0.26);
    canvas.fill_rect(MARGIN_X, y, content_w, TABLE_HEADER_HEIGHT);
    canvas.set_fill_rgb(0.98, 0.98, 0.99);

    let ty = y + 5.5;
    for (x, label) in [
        (cols.scene_x, "SCENE"),
        (cols.take_x, "TAKE"),
        (cols.tc_start_x, "TC START"),
        (cols.tc_end_x, "TC END"),
        (cols.dur_x, "DUR"),
        (cols.flags_x, "FLAGS"),
        (cols.notes_x, "NOTES"),
    ] {
        canvas.draw_text(PdfFont::HelveticaBold, 8.0, x, ty, label);
    }
}

fn draw_take_row(
    canvas: &mut PageCanvas,
    take: &ReportTakeEntry,
    row_top: f64,
    content_w: f64,
    cols: &ColumnLayout,
    row_offset: usize,
    flags_buf: &mut String,
) {
    let y = row_top - ROW_HEIGHT;
    if take.false_take {
        canvas.set_fill_rgb(0.95, 0.95, 0.96);
        canvas.fill_rect(MARGIN_X, y, content_w, ROW_HEIGHT);
    } else if row_offset % 2 == 1 {
        canvas.set_fill_rgb(0.97, 0.98, 0.99);
        canvas.fill_rect(MARGIN_X, y, content_w, ROW_HEIGHT);
    }

    canvas.set_stroke_rgb(0.84, 0.86, 0.89);
    canvas.draw_line(MARGIN_X, y, MARGIN_X + content_w, y, 0.4);

    let (text_font, tc_font) = if take.false_take {
        canvas.set_fill_rgb(0.54, 0.54, 0.58);
        (PdfFont::HelveticaOblique, PdfFont::Courier)
    } else if take.circled {
        canvas.set_fill_rgb(0.06, 0.08, 0.12);
        (PdfFont::HelveticaBold, PdfFont::CourierBold)
    } else {
        canvas.set_fill_rgb(0.12, 0.14, 0.18);
        (PdfFont::Helvetica, PdfFont::Courier)
    };

    write_flags_into(take, flags_buf);
    let ty = y + 4.8;
    canvas.draw_text(text_font, 8.2, cols.scene_x, ty, &truncate(&take.scene, 10));
    canvas.draw_text(text_font, 8.2, cols.take_x, ty, &truncate(&take.take, 8));
    canvas.draw_text(tc_font, 8.0, cols.tc_start_x, ty, &take.tc_start);
    canvas.draw_text(tc_font, 8.0, cols.tc_end_x, ty, &take.tc_end);
    canvas.draw_text(tc_font, 8.0, cols.dur_x, ty, &take.duration_tc);
    canvas.draw_text(text_font, 7.5, cols.flags_x, ty, &truncate(flags_buf, 22));
    canvas.draw_text(
        text_font,
        7.8,
        cols.notes_x,
        ty,
        &truncate(&take.notes, cols.notes_max_chars),
    );

    // Q21: Visual strikethrough across False Take rows
    if take.false_take {
        canvas.set_stroke_rgb(0.52, 0.52, 0.56);
        let strike_y = y + ROW_HEIGHT * 0.48;
        canvas.draw_line(
            MARGIN_X + 3.0,
            strike_y,
            MARGIN_X + content_w - 3.0,
            strike_y,
            0.75,
        );
    }
}

fn draw_footer(
    canvas: &mut PageCanvas,
    data: &RollReportData,
    page_w: f64,
    page_num: usize,
    total_pages: usize,
    content_w: f64,
) {
    canvas.set_stroke_rgb(0.72, 0.75, 0.80);
    canvas.draw_line(
        MARGIN_X,
        MARGIN_BOTTOM + 6.0,
        MARGIN_X + content_w,
        MARGIN_BOTTOM + 6.0,
        0.6,
    );

    let verified = data.takes.iter().filter(|t| t.verified_mirror).count();
    let total_tc = format_duration_tc(data.total_duration_secs(), data.production.fps);
    let summary = format!(
        "Takes: {} good, {} false (strikethrough)   |   Total Runtime: {}   |   Mirror Verified: {}/{}   |   Generated by Resonate Recorder",
        data.good_take_count(), data.false_take_count(), total_tc, verified, data.takes.len()
    );
    canvas.set_fill_rgb(0.32, 0.35, 0.40);
    canvas.draw_text(
        PdfFont::Helvetica,
        7.5,
        MARGIN_X,
        MARGIN_BOTTOM - 5.0,
        &summary,
    );
    canvas.draw_text(
        PdfFont::HelveticaBold,
        7.5,
        page_w - MARGIN_X - 52.0,
        MARGIN_BOTTOM - 5.0,
        &format!("Page {page_num} of {total_pages}"),
    );
}

/// The roll's user bits for the header: one value, or "various" (the CSV lists every take).
fn roll_user_bits(takes: &[ReportTakeEntry]) -> &str {
    let mut all = takes
        .iter()
        .map(|t| t.user_bits.as_str())
        .filter(|u| !u.is_empty());
    match all.next() {
        None => "-",
        Some(first) if all.all(|u| u == first) => first,
        Some(_) => "various",
    }
}

fn write_flags_into(take: &ReportTakeEntry, buf: &mut String) {
    buf.clear();
    for (active, label) in [
        (take.false_take, "FALSE"),
        (take.circled, "CIRCLED"),
        (take.wild_track, "WILD"),
        (take.ltc_free_run, "LTC-FREE"),
        (take.driver_auto_reset, "DRV-RST"),
        (!take.verified_mirror, "UNVER"),
    ] {
        if active {
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(label);
        }
    }
}

fn non_empty<'a>(val: &'a str, fallback: &'a str) -> &'a str {
    if val.trim().is_empty() {
        fallback
    } else {
        val
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    if max_chars <= 3 {
        return s.chars().take(max_chars).collect();
    }
    let mut out: String = s.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

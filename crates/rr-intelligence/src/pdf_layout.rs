//! Positioned-glyph PDF reader for production sides.
//!
//! Uses the pure-Rust `pdf-extract`/`lopdf` stack, so every real-world encoding works:
//! base-14 and embedded TrueType/Type1 fonts, CID/Identity-H fonts with `ToUnicode` maps,
//! ASCII85/LZW/Flate filters and compressed object streams. Each glyph keeps its page
//! position, which lets us:
//! - drop rotated glyphs (diagonal "CAST COPY" watermarks),
//! - split 2-up landscape pages into their two half pages,
//! - rebuild every line with canonical screenplay indentation (action col 0, dialogue
//!   col 10, parenthetical col 15, character cue col 22), relative to the page's own
//!   action margin and character width so scaled or reduced pages read the same,
//! - mark side-by-side dual dialogue with `//`,
//! - skip pages that are not screenplay pages (cover sheets, call sheets).

use std::panic::{catch_unwind, AssertUnwindSafe};

use pdf_extract::{output_doc, Document, MediaBox, OutputDev, OutputError, Transform};

use crate::pdf_fonts::spell_out_widths;
use crate::pdf_layout_lines::{build_lines, char_width, render_page, Glyph};

/// Text pages rebuilt from glyph positions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayoutPages {
    pub pages: Vec<String>,
    pub two_up: bool,
    pub rotated_glyphs_dropped: usize,
    pub non_script_pages_skipped: usize,
    pub glyph_count: usize,
}

struct RawPage {
    width: f64,
    height: f64,
    glyphs: Vec<Glyph>,
}

#[derive(Default)]
struct Collector {
    pages: Vec<RawPage>,
    rotated: usize,
}

impl OutputDev for Collector {
    fn begin_page(
        &mut self,
        _page_num: u32,
        media_box: &MediaBox,
        _art_box: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.pages.push(RawPage {
            width: (media_box.urx - media_box.llx).abs(),
            height: (media_box.ury - media_box.lly).abs(),
            glyphs: Vec::new(),
        });
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        text: &str,
    ) -> Result<(), OutputError> {
        let scale = trm.m11.hypot(trm.m12);
        if trm.m11 <= 0.0 || trm.m12.abs() > 0.05 * trm.m11 {
            if !text.trim().is_empty() {
                self.rotated += 1;
            }
            return Ok(());
        }
        let Some(page) = self.pages.last_mut() else {
            return Ok(());
        };
        let size = (font_size * scale).abs();
        for ch in text
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control())
        {
            page.glyphs.push(Glyph {
                x: trm.m31,
                y: trm.m32,
                adv: (width * font_size * scale).abs(),
                size,
                ch,
            });
        }
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// Read a PDF into screenplay-indented text pages. `None` when the document cannot be
/// opened by the structured reader (the caller then falls back to the stream scanner).
pub fn read_pdf_layout(pdf_bytes: &[u8]) -> Option<LayoutPages> {
    let mut doc = Document::load_mem(pdf_bytes).ok()?;
    if doc.get_pages().is_empty() {
        return None;
    }
    spell_out_widths(&mut doc);
    let mut collector = Collector::default();
    // `pdf-extract` can panic on malformed fonts; contain it so a bad PDF is an import
    // error, never a crash. Pages read before the failure are still used.
    let run = catch_unwind(AssertUnwindSafe(|| output_doc(&doc, &mut collector)));
    if run.is_err() && collector.pages.iter().all(|p| p.glyphs.is_empty()) {
        return None;
    }

    let mut out = LayoutPages {
        rotated_glyphs_dropped: collector.rotated,
        ..LayoutPages::default()
    };
    for page in collector.pages {
        out.glyph_count += page.glyphs.len();
        for half in split_two_up(page, &mut out.two_up) {
            let lines = build_lines(&half);
            if lines.is_empty() {
                continue;
            }
            match render_page(&lines, char_width(&half)) {
                Some(text) => out.pages.push(text),
                None => out.non_script_pages_skipped += 1,
            }
        }
    }
    Some(out)
}

/// Split a landscape page carrying two reduced portrait pages into left and right halves.
fn split_two_up(page: RawPage, two_up: &mut bool) -> Vec<Vec<Glyph>> {
    if page.width <= page.height * 1.1 || page.glyphs.len() < 40 {
        return vec![page.glyphs];
    }
    let Some(mid) = find_gutter(&page.glyphs, page.width) else {
        return vec![page.glyphs];
    };
    let left = page.glyphs.iter().filter(|g| g.x < mid).count();
    let right = page.glyphs.len() - left;
    if left < 20 || right < 20 {
        return vec![page.glyphs];
    }
    *two_up = true;
    let (l, r): (Vec<Glyph>, Vec<Glyph>) = page.glyphs.into_iter().partition(|g| g.x < mid);
    let r = r.into_iter().map(|g| Glyph { x: g.x - mid, ..g }).collect();
    vec![l, r]
}

/// Centre of the widest glyph-free vertical band in the middle 40% of a landscape page.
fn find_gutter(glyphs: &[Glyph], width: f64) -> Option<f64> {
    let (lo, hi) = (width * 0.3, width * 0.7);
    let mut edges: Vec<(f64, f64)> = glyphs
        .iter()
        .map(|g| (g.x, g.x + g.adv.max(g.size * 0.5)))
        .filter(|(a, b)| *b > lo && *a < hi)
        .collect();
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Option<(f64, f64)> = None;
    let mut reach = lo;
    for (a, b) in edges {
        if a > reach && best.is_none_or(|(s, e)| a - reach > e - s) {
            best = Some((reach, a));
        }
        reach = reach.max(b);
    }
    if hi > reach && best.is_none_or(|(s, e)| hi - reach > e - s) {
        best = Some((reach, hi));
    }
    best.filter(|(s, e)| e - s >= width * 0.015)
        .map(|(s, e)| (s + e) / 2.0)
}

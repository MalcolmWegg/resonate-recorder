//! Takes page headers, footers, watermarks and page numbers out of the script text.

use std::collections::{HashMap, HashSet};

use crate::sides_blocks::indent_of;
use crate::sides_model::RevisionColor;
use crate::sides_parser::{is_character_cue, is_number_name, parse_scene_heading};

/// Known production watermark phrases stripped automatically (`SIDES_INTEGRATION.md` §1).
const WATERMARK_PHRASES: &[&str] = &[
    "DO NOT COPY",
    "DO NOT DISTRIBUTE",
    "CONFIDENTIAL",
    "PROPERTY OF",
    "WATERMARK",
    "FOR INTERNAL USE ONLY",
];

/// Rows at the top and bottom of a page where headers and footers are printed.
const TOP_ROWS: usize = 3;
const BOTTOM_ROWS: usize = 2;

/// The script lines of all pages, how many lines were taken out, and the revision colour.
pub(crate) fn clean_pages(pages: &[String]) -> (Vec<String>, usize, RevisionColor) {
    let mut color = RevisionColor::White;
    let mut stripped = 0usize;
    let (repeats, distinct) = repeated_lines(pages);

    let mut out = Vec::new();
    for page in pages {
        let rows: Vec<&str> = page.lines().collect();
        let text_rows = rows.iter().filter(|r| !r.trim().is_empty()).count();
        let mut nth = 0usize;
        for (i, raw) in rows.iter().enumerate() {
            let t = raw.trim();
            if t.is_empty() {
                out.push(String::new());
                continue;
            }
            nth += 1;
            let edge = nth <= TOP_ROWS || nth + BOTTOM_ROWS > text_rows;
            let up = t.to_uppercase();
            let spoken = i > 0 && is_cue_row(rows[i - 1], raw);
            if edge && (up.contains("REV") || up.contains("DRAFT") || up.contains("PAGES")) {
                if let Some(c) = RevisionColor::from_header_text(&up) {
                    color = c;
                    stripped += 1;
                    continue;
                }
            }
            let watermark = WATERMARK_PHRASES.iter().any(|w| up.contains(w))
                && !spoken
                && (edge || !t.chars().any(char::is_lowercase));
            let seen = repeats.get(&up).copied().unwrap_or(0);
            let header = !spoken
                && ((edge && seen >= 2) || (seen >= 3 && seen * 2 > distinct))
                && !is_character_cue(t)
                && parse_scene_heading(t).is_none();
            let number =
                is_page_marker(&up) && !rows.get(i + 1).is_some_and(|next| is_cue_row(raw, next));
            if watermark || header || number {
                stripped += 1;
                continue;
            }
            out.push((*raw).to_owned());
        }
        out.push(String::new());
    }
    (out, stripped, color)
}

/// `row` names a speaker and `next` is what they say, going by where both are printed.
fn is_cue_row(row: &str, next: &str) -> bool {
    let name = row.trim();
    (12..=32).contains(&indent_of(row))
        && (is_character_cue(name) || is_number_name(name))
        && !next.trim().is_empty()
        && (6..=18).contains(&indent_of(next))
}

/// On how many different pages each line stands, and how many different pages there are.
/// A page that is in the sides twice counts once: its lines are not headers.
fn repeated_lines(pages: &[String]) -> (HashMap<String, usize>, usize) {
    let mut kept: Vec<HashSet<String>> = Vec::new();
    for page in pages {
        let lines: HashSet<String> = page
            .lines()
            .map(|l| l.trim().to_uppercase())
            .filter(|l| !l.is_empty())
            .collect();
        let copy = kept
            .iter()
            .any(|k| lines.intersection(k).count() * 5 >= lines.len().max(k.len()) * 4);
        if !copy {
            kept.push(lines);
        }
    }
    let mut on = HashMap::new();
    for line in kept.iter().flatten() {
        *on.entry(line.clone()).or_insert(0) += 1;
    }
    (on, kept.len())
}

fn is_page_marker(up: &str) -> bool {
    if up == "(MORE)" || up.starts_with("CONTINUED:") {
        return true;
    }
    let no_dot = up.trim_end_matches('.');
    !no_dot.is_empty() && no_dot.len() <= 4 && no_dot.chars().all(|c| c.is_ascii_digit())
}

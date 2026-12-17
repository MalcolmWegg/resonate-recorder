//! Courier Screenplay Sides parser: 2-up text splitting, watermark stripping, revision `*`
//! & color detection, Scene/Character/Dialogue/Action AST, and Q51 Dual Dialogue extraction.

use std::collections::HashMap;

use crate::error::Result;
use crate::pdf_extract::extract_pdf_text;
use crate::sides_model::{DialogueBlock, RevisionColor, ScriptElement, SidesDocument, SidesScene};

/// Known production watermark phrases stripped automatically (`SIDES_INTEGRATION.md` §1).
const WATERMARK_PHRASES: &[&str] = &[
    "DO NOT COPY",
    "DO NOT DISTRIBUTE",
    "CONFIDENTIAL",
    "PROPERTY OF",
    "WATERMARK",
    "FOR INTERNAL USE ONLY",
];

/// Parse either raw PDF bytes (`%PDF-...`) or plain Courier screenplay text into a `SidesDocument`.
pub fn parse_sides_bytes(title: impl Into<String>, bytes: &[u8]) -> Result<SidesDocument> {
    if bytes.starts_with(b"%PDF") {
        let extracted = extract_pdf_text(bytes)?;
        let mut doc = parse_sides_pages(title, &extracted.pages, extracted.two_up_detected);
        doc.raw_pdf_available = true;
        return Ok(doc);
    }
    let text = String::from_utf8_lossy(bytes);
    Ok(parse_sides_text(title, &text))
}

/// Parse plain-text Courier screenplay sides (auto-detecting 2-up `||` or wide-gutter columns).
pub fn parse_sides_text(title: impl Into<String>, text: &str) -> SidesDocument {
    let (pages, two_up) = split_two_up_plain_text(text);
    parse_sides_pages(title, &pages, two_up)
}

fn split_two_up_plain_text(text: &str) -> (Vec<String>, bool) {
    let lines: Vec<&str> = text.lines().collect();
    // Detect explicit 2-up pipe separator or wide-gutter (>= 8 spaces after col 32) across >= 4 lines.
    let split_hits = lines
        .iter()
        .filter(|l| split_two_up_line(l).is_some())
        .count();
    if split_hits < 4 {
        let raw_pages: Vec<String> = text.split('\u{000C}').map(ToOwned::to_owned).collect();
        return (raw_pages, false);
    }
    let mut left = Vec::new();
    let mut right = Vec::new();
    for line in lines {
        if let Some((l, r)) = split_two_up_line(line) {
            left.push(l);
            right.push(r);
        } else {
            left.push(line.to_owned());
        }
    }
    (vec![left.join("\n"), right.join("\n")], true)
}

fn split_two_up_line(line: &str) -> Option<(String, String)> {
    if let Some((l, r)) = line.split_once(" | ") {
        if !l.trim().is_empty() && !r.trim().is_empty() {
            return Some((l.trim_end().to_owned(), r.trim_start().to_owned()));
        }
    }
    if line.len() >= 56 {
        // Look for an 8+ space gutter in the middle region (columns 26..64).
        let bytes = line.as_bytes();
        let start = 24.min(bytes.len());
        let end = 68.min(bytes.len());
        let mut run = 0usize;
        for (idx, &b) in bytes[start..end].iter().enumerate() {
            if b == b' ' {
                run += 1;
                if run >= 8 {
                    let cut = start + idx + 1 - run;
                    let left = line[..cut].trim_end();
                    let right = line[cut..].trim_start();
                    if !left.is_empty() && !right.is_empty() {
                        return Some((left.to_owned(), right.to_owned()));
                    }
                }
            } else {
                run = 0;
            }
        }
    }
    None
}

fn parse_sides_pages(title: impl Into<String>, pages: &[String], two_up: bool) -> SidesDocument {
    let (cleaned_lines, watermarks_stripped, revision_color) = clean_and_strip_watermarks(pages);
    let mut scenes: Vec<SidesScene> = Vec::new();
    let mut current_scene = SidesScene {
        scene_number: "1".to_owned(),
        heading: "OPENING".to_owned(),
        revised: false,
        elements: Vec::new(),
    };
    let mut has_explicit_scene = false;
    let mut elem_counter = 0usize;

    let mut idx = 0usize;
    while idx < cleaned_lines.len() {
        let (line, revised) = strip_revision_asterisk(&cleaned_lines[idx]);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }

        if let Some((scene_num, heading)) = parse_scene_heading(trimmed) {
            if has_explicit_scene || !current_scene.elements.is_empty() {
                scenes.push(current_scene);
            }
            has_explicit_scene = true;
            current_scene = SidesScene {
                scene_number: scene_num,
                heading,
                revised,
                elements: Vec::new(),
            };
            idx += 1;
            continue;
        }

        // Q51 Dual Dialogue marker syntax: `CHARACTER A  //  CHARACTER B` or `CHARACTER A ^`
        if let Some((left_char, right_char)) = parse_dual_character_header(trimmed) {
            idx += 1;
            let mut left_lines = Vec::new();
            let mut right_lines = Vec::new();
            let mut any_rev = revised;
            while idx < cleaned_lines.len() {
                let (dl, drev) = strip_revision_asterisk(&cleaned_lines[idx]);
                let dt = dl.trim();
                if dt.is_empty() || parse_scene_heading(dt).is_some() {
                    break;
                }
                if drev {
                    any_rev = true;
                }
                if let Some((l, r)) = dt.split_once("//") {
                    if !l.trim().is_empty() {
                        left_lines.push(l.trim().to_owned());
                    }
                    if !r.trim().is_empty() {
                        right_lines.push(r.trim().to_owned());
                    }
                } else {
                    left_lines.push(dt.to_owned());
                }
                idx += 1;
            }
            elem_counter += 1;
            current_scene.elements.push(ScriptElement::DualDialogue {
                id: format!("el-{elem_counter:04}"),
                left: DialogueBlock {
                    character: left_char,
                    parenthetical: None,
                    lines: left_lines,
                    revised: any_rev,
                    take_links: Vec::new(),
                },
                right: DialogueBlock {
                    character: right_char,
                    parenthetical: None,
                    lines: right_lines,
                    revised: any_rev,
                    take_links: Vec::new(),
                },
                revised: any_rev,
            });
            continue;
        }

        if is_character_cue(trimmed) {
            let character = clean_character_name(trimmed);
            let mut parenthetical = None;
            let mut dlines = Vec::new();
            let mut any_rev = revised;
            idx += 1;
            while idx < cleaned_lines.len() {
                let (dl, drev) = strip_revision_asterisk(&cleaned_lines[idx]);
                let dt = dl.trim();
                if dt.is_empty() {
                    idx += 1;
                    break;
                }
                if parse_scene_heading(dt).is_some() || is_character_cue(dt) {
                    break;
                }
                if drev {
                    any_rev = true;
                }
                if dt.starts_with('(') && dt.ends_with(')') && dlines.is_empty() {
                    parenthetical = Some(dt.to_owned());
                } else {
                    dlines.push(dt.to_owned());
                }
                idx += 1;
            }
            if !dlines.is_empty() {
                elem_counter += 1;
                current_scene.elements.push(ScriptElement::Dialogue {
                    id: format!("el-{elem_counter:04}"),
                    block: DialogueBlock {
                        character,
                        parenthetical,
                        lines: dlines,
                        revised: any_rev,
                        take_links: Vec::new(),
                    },
                });
                continue;
            }
        }

        elem_counter += 1;
        current_scene.elements.push(ScriptElement::Action {
            id: format!("el-{elem_counter:04}"),
            text: trimmed.to_owned(),
            revised,
        });
        idx += 1;
    }

    if !current_scene.elements.is_empty() || has_explicit_scene {
        scenes.push(current_scene);
    }

    SidesDocument {
        title: title.into(),
        revision_color,
        two_up_detected: two_up,
        watermarks_stripped,
        raw_pdf_available: false,
        scenes,
    }
}

fn clean_and_strip_watermarks(pages: &[String]) -> (Vec<String>, usize, RevisionColor) {
    let mut rev_color = RevisionColor::White;
    let mut stripped = 0usize;

    // Count exact trimmed lines appearing across >= 2 pages (repeated headers/footers/watermarks).
    let mut page_freq: HashMap<String, usize> = HashMap::new();
    if pages.len() >= 2 {
        for page in pages {
            let mut seen = Vec::new();
            for line in page.lines() {
                let key = line.trim().to_uppercase();
                if !key.is_empty() && !seen.contains(&key) {
                    seen.push(key.clone());
                    *page_freq.entry(key).or_insert(0) += 1;
                }
            }
        }
    }

    let mut out = Vec::new();
    for page in pages {
        for raw in page.lines() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                out.push(String::new());
                continue;
            }
            let up = trimmed.to_uppercase();
            if up.contains("REV") || up.contains("DRAFT") || up.contains("PAGES") {
                if let Some(c) = RevisionColor::from_header_text(&up) {
                    rev_color = c;
                    stripped += 1;
                    continue;
                }
            }
            if WATERMARK_PHRASES.iter().any(|w| up.contains(w))
                || is_page_marker(&up)
                || (pages.len() >= 2
                    && page_freq.get(&up).copied().unwrap_or(0) >= 2
                    && !is_character_cue(trimmed)
                    && parse_scene_heading(trimmed).is_none())
            {
                stripped += 1;
                continue;
            }
            out.push(raw.to_owned());
        }
        out.push(String::new());
    }
    (out, stripped, rev_color)
}

fn is_page_marker(up: &str) -> bool {
    if up == "(MORE)" || up == "CONTINUED:" || up.starts_with("CONTINUED:") {
        return true;
    }
    let no_dot = up.trim_end_matches('.');
    !no_dot.is_empty() && no_dot.len() <= 4 && no_dot.chars().all(|c| c.is_ascii_digit())
}

fn strip_revision_asterisk(line: &str) -> (String, bool) {
    let trimmed_end = line.trim_end();
    if let Some(without) = trimmed_end.strip_suffix('*') {
        (without.trim_end().to_owned(), true)
    } else if let Some(without) = line.trim_start().strip_prefix("* ") {
        (without.to_owned(), true)
    } else {
        (line.to_owned(), false)
    }
}

fn parse_scene_heading(line: &str) -> Option<(String, String)> {
    let up = line.to_uppercase();
    let tokens: Vec<&str> = up.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    let slug_markers = ["INT.", "EXT.", "INT./EXT.", "I/E."];
    if slug_markers.contains(&tokens[0]) {
        let last = tokens[tokens.len() - 1];
        let scene_num = if is_scene_num_token(last) {
            last.to_owned()
        } else {
            "1".to_owned()
        };
        return Some((scene_num, line.to_owned()));
    }
    if is_scene_num_token(tokens[0]) && slug_markers.contains(&tokens[1]) {
        let scene_num = tokens[0].to_owned();
        let heading_end = if tokens.len() > 2 && tokens[tokens.len() - 1] == tokens[0] {
            line.rfind(tokens[0]).unwrap_or(line.len())
        } else {
            line.len()
        };
        let heading = line[tokens[0].len()..heading_end].trim().to_owned();
        return Some((scene_num, heading));
    }
    None
}

fn is_scene_num_token(tok: &str) -> bool {
    let clean = tok.trim_matches(|c: char| c == '.' || c == '#');
    !clean.is_empty()
        && clean.len() <= 6
        && clean.chars().next().is_some_and(|c| c.is_ascii_digit())
        && clean.chars().all(|c| c.is_ascii_alphanumeric())
}

fn parse_dual_character_header(line: &str) -> Option<(String, String)> {
    let (left, right) = line.split_once("//")?;
    let l = left.trim();
    let r = right.trim();
    if is_character_cue(l) && is_character_cue(r) {
        Some((clean_character_name(l), clean_character_name(r)))
    } else {
        None
    }
}

fn is_character_cue(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.len() > 36 || t.ends_with(':') || t.ends_with('.') {
        return false;
    }
    if parse_scene_heading(t).is_some() {
        return false;
    }
    let base = clean_character_name(t);
    !base.is_empty()
        && base.chars().any(|c| c.is_ascii_alphabetic())
        && base
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || " .'-".contains(c))
}

fn clean_character_name(raw: &str) -> String {
    let without_paren = raw.split('(').next().unwrap_or(raw);
    without_paren
        .trim()
        .trim_end_matches('^')
        .trim()
        .to_uppercase()
}

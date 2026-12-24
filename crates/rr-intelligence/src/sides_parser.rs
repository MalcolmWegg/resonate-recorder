//! Courier Screenplay Sides parser: 2-up text splitting, watermark stripping, revision `*`
//! & color detection, Scene/Character/Dialogue/Action AST, and Q51 Dual Dialogue extraction.

use crate::error::{IntelligenceError, Result};
use crate::pdf_extract::extract_pdf_text;
use crate::pdf_layout::read_pdf_layout;
use crate::sides_blocks::{continues_previous, strip_revision_asterisk, Reader};
use crate::sides_clean::clean_pages;
use crate::sides_model::{ScriptElement, SidesDocument, SidesScene};

/// Parse either raw PDF bytes (`%PDF-...`) or plain Courier screenplay text into a `SidesDocument`.
pub fn parse_sides_bytes(title: impl Into<String>, bytes: &[u8]) -> Result<SidesDocument> {
    if bytes.starts_with(b"%PDF") {
        if let Some(layout) = read_pdf_layout(bytes) {
            if !layout.pages.is_empty() {
                let mut doc = parse_sides_pages(title, &layout.pages, layout.two_up);
                doc.watermarks_stripped += layout.non_script_pages_skipped
                    + usize::from(layout.rotated_glyphs_dropped > 0);
                doc.raw_pdf_available = true;
                return Ok(doc);
            }
            return Err(IntelligenceError::Parser(if layout.glyph_count == 0 {
                "this PDF has no text layer (it looks like a scan). Import the script as FDX, \
                 Fountain or a text-based PDF instead"
                    .into()
            } else {
                "no screenplay pages found in this PDF (no scene headings or character cues)".into()
            }));
        }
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
    if crate::sides_fountain::looks_like_fountain(text) {
        return crate::sides_fountain::parse_fountain(title, text);
    }
    let (mut pages, two_up) = split_two_up_plain_text(text);
    if !two_up {
        pages = pages
            .iter()
            .map(|p| crate::sides_text_dual::normalize_side_by_side_dual(p))
            .collect();
    }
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
                    let words = right.chars().filter(char::is_ascii_alphabetic).count();
                    if !left.is_empty() && words >= 3 {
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

/// Heading given to lines printed before the first scene heading.
const OPENING: &str = "OPENING";

fn put_back(scenes: &mut Vec<SidesScene>, scene: SidesScene, at: &mut Option<usize>) {
    let at = at.take().unwrap_or(scenes.len()).min(scenes.len());
    scenes.insert(at, scene);
}

/// Number for a heading printed without one: its place in the script.
fn free_number(scenes: &[SidesScene]) -> String {
    let mut n = scenes.iter().filter(|s| s.heading != OPENING).count() + 1;
    while scenes
        .iter()
        .any(|s| s.heading != OPENING && s.scene_number == n.to_string())
    {
        n += 1;
    }
    n.to_string()
}

fn parse_sides_pages(title: impl Into<String>, pages: &[String], two_up: bool) -> SidesDocument {
    let (cleaned_lines, watermarks_stripped, revision_color) = clean_pages(pages);
    let mut scenes: Vec<SidesScene> = Vec::new();
    let mut current_scene = SidesScene {
        scene_number: "1".to_owned(),
        heading: OPENING.to_owned(),
        revised: false,
        elements: Vec::new(),
    };
    let mut has_explicit_scene = false;
    let mut resume_at: Option<usize> = None;
    let mut elem_counter = 0usize;
    let mut next_id = || {
        elem_counter += 1;
        format!("el-{elem_counter:04}")
    };

    let mut rd = Reader::new(&cleaned_lines);
    while rd.idx < cleaned_lines.len() {
        let (line, revised) = strip_revision_asterisk(&cleaned_lines[rd.idx]);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            rd.idx += 1;
            continue;
        }
        rd.idx += 1;

        if let Some((scene_num, heading)) = parse_scene_heading(trimmed) {
            if has_explicit_scene || !current_scene.elements.is_empty() {
                put_back(&mut scenes, current_scene, &mut resume_at);
            }
            has_explicit_scene = true;
            let number = scene_num.unwrap_or_else(|| free_number(&scenes));
            if let Some(at) = scenes
                .iter()
                .position(|s| s.scene_number == number && s.heading != OPENING)
            {
                // The scene goes on further back (or is printed twice): one scene, its
                // heading repeated as a line. Every screen finds a scene by its number.
                current_scene = scenes.remove(at);
                resume_at = Some(at);
                current_scene.elements.push(ScriptElement::Action {
                    id: next_id(),
                    text: heading,
                    revised,
                });
                continue;
            }
            if let Some(opening) = scenes.iter_mut().find(|s| s.scene_number == number) {
                opening.scene_number = "0".to_owned();
            }
            current_scene = SidesScene {
                scene_number: number,
                heading,
                revised,
                elements: Vec::new(),
            };
            continue;
        }

        // Q51 Dual Dialogue: `CHARACTER A  //  CHARACTER B` (PDF layout emits this form).
        if let Some((left_char, right_char)) = parse_dual_character_header(trimmed) {
            let mut el = rd.read_dual(left_char, right_char, revised);
            if let ScriptElement::DualDialogue { id, .. } = &mut el {
                *id = next_id();
            }
            current_scene.elements.push(el);
            continue;
        }

        if rd.is_cue(&line) {
            let character = clean_character_name(trimmed);
            let block = rd.read_dialogue(character.clone(), revised);
            if block.lines.is_empty() {
                continue;
            }
            if continues_previous(&current_scene.elements, trimmed, &character) {
                if let Some(ScriptElement::Dialogue { block: prev, .. }) =
                    current_scene.elements.last_mut()
                {
                    prev.lines.extend(block.lines);
                    prev.revised |= block.revised;
                }
                continue;
            }
            current_scene.elements.push(ScriptElement::Dialogue {
                id: next_id(),
                block,
            });
            continue;
        }

        let one_line = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
        let (text, revised) = rd.read_action(&one_line, revised);
        current_scene.elements.push(ScriptElement::Action {
            id: next_id(),
            text,
            revised,
        });
    }

    if !current_scene.elements.is_empty() || has_explicit_scene {
        put_back(&mut scenes, current_scene, &mut resume_at);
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

/// `INT.`, `EXT.`, `INT./EXT.`, `INT/EXT`, `I/E.` and the like.
pub(crate) fn is_slug(token: &str) -> bool {
    let bare = token.to_uppercase().replace('.', "");
    match bare.as_str() {
        "INT" | "EXT" => token.ends_with('.'),
        "INT/EXT" | "EXT/INT" | "I/E" | "E/I" => true,
        _ => false,
    }
}

/// The number (if one is printed) and text of a scene heading.
pub(crate) fn parse_scene_heading(line: &str) -> Option<(Option<String>, String)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    let last = tokens[tokens.len() - 1];
    if is_slug(tokens[0]) {
        let number = is_scene_number(last).then(|| last.to_uppercase());
        return Some((number, line.to_owned()));
    }
    if is_scene_number(tokens[0]) && is_slug(tokens[1]) {
        let end = if tokens.len() > 2 && last == tokens[0] {
            line.rfind(last).unwrap_or(line.len())
        } else {
            line.len()
        };
        let start = line.find(tokens[1]).unwrap_or(0).min(end);
        return Some((
            Some(tokens[0].to_uppercase()),
            line[start..end].trim().to_owned(),
        ));
    }
    None
}

/// `12`, `12A`, `A29`, `8.24`, `108-12`, with or without a full stop or `#` around it.
pub(crate) fn is_scene_number(token: &str) -> bool {
    let t = token.trim_matches(|c: char| c == '.' || c == '#');
    let digits = t.trim_start_matches(|c: char| c.is_ascii_uppercase());
    t.len() <= 8
        && t.len() - digits.len() <= 2
        && digits.starts_with(|c: char| c.is_ascii_digit())
        && digits
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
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

pub(crate) fn is_character_cue(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.len() > 36 || t.ends_with(':') || t.ends_with('.') {
        return false;
    }
    if parse_scene_heading(t).is_some() {
        return false;
    }
    let base = clean_character_name(t);
    // Two texts with a wide gap between them are a title card, not a name.
    !base.is_empty()
        && !base.contains("  ")
        && base.chars().any(|c| c.is_ascii_alphabetic())
        && base
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || " .'-".contains(c))
}

pub(crate) fn clean_character_name(raw: &str) -> String {
    let without_paren = raw.split('(').next().unwrap_or(raw);
    without_paren
        .trim()
        .trim_end_matches('^')
        .trim()
        .to_uppercase()
}

/// A character known by a number ("11"). Only its place on the page tells it from a page number.
pub(crate) fn is_number_name(line: &str) -> bool {
    let base = clean_character_name(line);
    !base.is_empty() && base.len() <= 4 && base.chars().all(|c| c.is_ascii_digit())
}

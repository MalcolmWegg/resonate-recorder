//! Fountain (`.fountain`) screenplay reader: title page, `#12#` scene numbers, forced
//! elements (`.` `@` `!` `>`), `^` dual dialogue, notes, boneyard and emphasis markers.

use crate::sides_model::{DialogueBlock, RevisionColor, ScriptElement, SidesDocument, SidesScene};
use crate::sides_parser::clean_character_name;

/// True when the text looks like Fountain rather than a plain-text export of a PDF.
pub fn looks_like_fountain(text: &str) -> bool {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first_is_key = lines.next().is_some_and(|l| title_key(l).is_some());
    first_is_key
        || text
            .lines()
            .any(|l| scene_heading(l.trim()).is_some_and(|(n, _)| n.is_some()))
}

/// Parse a Fountain screenplay into the same document model as the PDF / FDX readers.
pub fn parse_fountain(title: impl Into<String>, text: &str) -> SidesDocument {
    let cleaned = strip_boneyard_and_notes(text);
    let mut lines: Vec<&str> = cleaned.lines().collect();
    let mut revision_color = RevisionColor::White;
    let body_start = title_page_end(&lines, &mut revision_color);
    lines.drain(..body_start);

    let mut scenes: Vec<SidesScene> = Vec::new();
    let mut scene = new_scene("1", "OPENING");
    let mut counter = 0usize;
    let mut next_id = || {
        counter += 1;
        format!("el-{counter:04}")
    };
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i].trim_end();
        let t = line.trim();
        let prev_blank = i == 0 || lines[i - 1].trim().is_empty();
        let next_text = lines.get(i + 1).is_some_and(|l| !l.trim().is_empty());
        if t.is_empty() || skip_line(t) {
            i += 1;
            continue;
        }
        if prev_blank {
            if let Some((num, heading)) = scene_heading(t) {
                if !scene.elements.is_empty() || scene.scene_number != "1" {
                    scenes.push(scene);
                }
                let n = num.unwrap_or_else(|| (scenes.len() + 1).to_string());
                scene = new_scene(&n, &heading);
                i += 1;
                continue;
            }
            if next_text && is_character(t) {
                let (name, dual) = character_name(t);
                let mut block = DialogueBlock {
                    character: name,
                    parenthetical: None,
                    lines: Vec::new(),
                    revised: false,
                    take_links: Vec::new(),
                };
                i += 1;
                while i < lines.len() && !lines[i].trim().is_empty() {
                    let d = lines[i].trim();
                    if d.starts_with('(')
                        && d.ends_with(')')
                        && block.parenthetical.is_none()
                        && block.lines.is_empty()
                    {
                        block.parenthetical = Some(d.to_owned());
                    } else {
                        block
                            .lines
                            .push(strip_emphasis(d.trim_start_matches('~').trim()));
                    }
                    i += 1;
                }
                push_dialogue(&mut scene, block, dual, &mut next_id);
                continue;
            }
        }
        // Action paragraph (forced with `!`, centred `>text<`), joined until a blank line.
        let mut text = clean_action(t);
        i += 1;
        while i < lines.len() && !lines[i].trim().is_empty() && !skip_line(lines[i].trim()) {
            text.push(' ');
            text.push_str(&clean_action(lines[i].trim()));
            i += 1;
        }
        if !text.trim().is_empty() {
            scene.elements.push(ScriptElement::Action {
                id: next_id(),
                text,
                revised: false,
            });
        }
    }
    if !scene.elements.is_empty() || scenes.is_empty() {
        scenes.push(scene);
    }
    SidesDocument {
        title: title.into(),
        revision_color,
        two_up_detected: false,
        watermarks_stripped: 0,
        raw_pdf_available: false,
        scenes,
    }
}

fn new_scene(num: &str, heading: &str) -> SidesScene {
    SidesScene {
        scene_number: num.to_owned(),
        heading: heading.to_owned(),
        revised: false,
        elements: Vec::new(),
    }
}

fn push_dialogue(
    scene: &mut SidesScene,
    block: DialogueBlock,
    dual: bool,
    next_id: &mut impl FnMut() -> String,
) {
    if dual {
        if let Some(ScriptElement::Dialogue { .. }) = scene.elements.last() {
            if let Some(ScriptElement::Dialogue { id, block: left }) = scene.elements.pop() {
                scene.elements.push(ScriptElement::DualDialogue {
                    id,
                    left,
                    right: block,
                    revised: false,
                });
                return;
            }
        }
    }
    scene.elements.push(ScriptElement::Dialogue {
        id: next_id(),
        block,
    });
}

fn title_key(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split_once(':')?;
    let k = k.trim();
    let ok =
        !k.is_empty() && k.len() <= 24 && k.chars().all(|c| c.is_ascii_alphabetic() || c == ' ');
    ok.then_some((k, v.trim()))
}

/// Index of the first body line; reads a revision colour from the title page values.
fn title_page_end(lines: &[&str], color: &mut RevisionColor) -> usize {
    let Some(first) = lines.iter().position(|l| !l.trim().is_empty()) else {
        return 0;
    };
    if title_key(lines[first].trim()).is_none() {
        return 0;
    }
    let mut i = first;
    while i < lines.len() && !lines[i].trim().is_empty() {
        let up = lines[i].to_uppercase();
        if let Some(c) = RevisionColor::from_header_text(&up) {
            *color = c;
        }
        i += 1;
    }
    i
}

/// `(scene number, heading)` for `INT. ... #12#` or a forced `.HEADING`.
fn scene_heading(t: &str) -> Option<(Option<String>, String)> {
    let forced = t.strip_prefix('.').filter(|r| !r.starts_with('.'));
    let up = t.to_uppercase();
    let slug = ["INT", "EXT", "EST", "INT./EXT", "INT/EXT", "I/E"]
        .iter()
        .any(|p| {
            up.strip_prefix(p)
                .is_some_and(|r| r.starts_with('.') || r.starts_with(' '))
        });
    let body = match forced {
        Some(r) => r.trim(),
        None if slug => t,
        None => return None,
    };
    let (heading, num) = match body
        .trim_end()
        .strip_suffix('#')
        .and_then(|b| b.rsplit_once('#'))
    {
        Some((h, n)) if !n.trim().is_empty() && !n.contains(' ') => {
            (h.trim().to_owned(), Some(n.trim().to_owned()))
        }
        _ => (body.trim().to_owned(), None),
    };
    Some((num, heading))
}

fn is_character(t: &str) -> bool {
    if let Some(rest) = t.strip_prefix('@') {
        return !rest.trim().is_empty();
    }
    let name = t
        .split('(')
        .next()
        .unwrap_or(t)
        .trim()
        .trim_end_matches('^')
        .trim();
    !name.is_empty()
        && name.len() <= 40
        && name.chars().any(|c| c.is_ascii_alphabetic())
        && name.chars().all(|c| !c.is_lowercase())
        && !name.ends_with("TO:")
        && !t.starts_with('!')
        && !t.starts_with('>')
}

fn character_name(t: &str) -> (String, bool) {
    let t = t.trim_start_matches('@');
    let dual = t.trim_end().ends_with('^');
    (
        clean_character_name(t.trim_end().trim_end_matches('^')),
        dual,
    )
}

/// Transitions, page breaks, sections and synopses carry no script text for the sides.
fn skip_line(t: &str) -> bool {
    let transition = (t.ends_with("TO:") && t.chars().all(|c| !c.is_lowercase()))
        || (t.starts_with('>') && !t.ends_with('<'));
    transition
        || t.starts_with("===")
        || t.starts_with('#')
        || (t.starts_with('=') && !t.starts_with("=="))
}

fn clean_action(t: &str) -> String {
    let t = t.strip_prefix('!').unwrap_or(t);
    let t = t
        .strip_prefix('>')
        .and_then(|r| r.strip_suffix('<'))
        .map_or(t, str::trim);
    strip_emphasis(t)
}

/// Remove `*`/`_` emphasis markers when they come in pairs.
fn strip_emphasis(t: &str) -> String {
    let mut out = t.to_owned();
    for m in ['*', '_'] {
        if out.matches(m).count() % 2 == 0 {
            out = out.replace(m, "");
        }
    }
    out
}

fn strip_boneyard_and_notes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let next = [
            rest.find("/*").map(|i| (i, "/*", "*/")),
            rest.find("[[").map(|i| (i, "[[", "]]")),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|(i, _, _)| *i);
        let Some((i, open, close)) = next else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i]);
        let after = &rest[i + open.len()..];
        match after.find(close) {
            Some(j) => rest = &after[j + close.len()..],
            None => return out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Title: LOW TIDE\nDraft date: BLUE REVISION\n\n\nINT. TRUCK - LATER #14#\n\nHeater roaring. [[note]]\n\nMARA\nYou're going to say it.\n\nJUNE\n(beat)\nI'm not.\n\nJUNE\nWhere?\n\nTHEO ^\nWait.\n\nCUT TO:\n\n.FLASHBACK #14A#\n\nRADIO VOICE (V.O.)\nOver.\n";

    #[test]
    fn reads_scene_numbers_title_page_dual_and_parentheticals() {
        assert!(looks_like_fountain(SAMPLE));
        let doc = parse_fountain("t", SAMPLE);
        let nums: Vec<_> = doc.scenes.iter().map(|s| s.scene_number.as_str()).collect();
        assert_eq!(nums, ["14", "14A"]);
        assert_eq!(doc.scenes[0].heading, "INT. TRUCK - LATER");
        assert_eq!(doc.revision_color, RevisionColor::Blue);
        let els = &doc.scenes[0].elements;
        assert_eq!(els.len(), 4);
        assert!(matches!(&els[0], ScriptElement::Action { text, .. } if text == "Heater roaring."));
        assert!(
            matches!(&els[2], ScriptElement::Dialogue { block, .. } if block.parenthetical.as_deref() == Some("(beat)"))
        );
        assert!(
            matches!(&els[3], ScriptElement::DualDialogue { left, right, .. } if left.character == "JUNE" && right.character == "THEO")
        );
        assert!(
            matches!(&doc.scenes[1].elements[0], ScriptElement::Dialogue { block, .. } if block.character == "RADIO VOICE")
        );
    }

    #[test]
    fn plain_screenplay_text_is_not_fountain() {
        assert!(!looks_like_fountain(
            "12    INT. OFFICE - NIGHT    12\n\n          JUNE\n     Hello.\n"
        ));
    }
}

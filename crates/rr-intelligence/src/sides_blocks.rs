//! Element builders for the sides parser: dialogue, dual dialogue and action paragraphs.
//!
//! Lines arrive cleaned (watermarks and headers removed). When the text carries screenplay
//! indentation (PDF layout output or indented plain text), indentation decides what is a
//! character cue and where a speech ends; otherwise the classic capitalisation rules apply.

use crate::sides_model::{DialogueBlock, ScriptElement};
use crate::sides_parser::{
    clean_character_name, is_character_cue, is_number_name, parse_scene_heading,
};

/// Column of the first non-space character.
pub(crate) fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Strip a trailing (or leading `* `) revision mark.
pub(crate) fn strip_revision_asterisk(line: &str) -> (String, bool) {
    let trimmed_end = line.trim_end();
    if let Some(without) = trimmed_end.strip_suffix('*') {
        (without.trim_end().to_owned(), true)
    } else if let Some(without) = line.trim_start().strip_prefix("* ") {
        (without.to_owned(), true)
    } else {
        (line.to_owned(), false)
    }
}

/// Reading context shared by the element builders.
pub(crate) struct Reader<'a> {
    pub lines: &'a [String],
    pub idx: usize,
    /// The text uses screenplay indentation (cues around col 22, action at col 0).
    pub indented: bool,
}

impl Reader<'_> {
    pub fn new(lines: &[String]) -> Reader<'_> {
        let indented = lines.iter().any(|l| {
            let (l, _) = strip_revision_asterisk(l);
            indent_of(&l) >= 15 && is_character_cue(l.trim())
        });
        Reader {
            lines,
            idx: 0,
            indented,
        }
    }

    /// Whether `raw` (untrimmed) is a character cue under the active rules.
    pub fn is_cue(&self, raw: &str) -> bool {
        let t = raw.trim();
        let column = indent_of(raw) >= 12;
        (is_character_cue(t) && (!self.indented || column))
            || (self.indented && column && is_number_name(t))
    }

    fn ends_speech(&self, raw: &str) -> bool {
        let t = raw.trim();
        t.is_empty()
            || parse_scene_heading(t).is_some()
            || self.is_cue(raw)
            || (self.indented && indent_of(raw) < 5)
    }

    /// Read the speech under a cue at `self.idx` (already consumed by the caller).
    pub fn read_dialogue(&mut self, character: String, cue_revised: bool) -> DialogueBlock {
        let mut block = DialogueBlock {
            character,
            parenthetical: None,
            lines: Vec::new(),
            revised: cue_revised,
            take_links: Vec::new(),
        };
        while self.idx < self.lines.len() {
            let (dl, drev) = strip_revision_asterisk(&self.lines[self.idx]);
            if dl.trim().is_empty() {
                self.idx += 1;
                break;
            }
            if self.ends_speech(&dl) {
                break;
            }
            block.revised |= drev;
            push_speech_line(&mut block, dl.trim());
            self.idx += 1;
        }
        block
    }

    /// Read `LEFT // RIGHT` dual dialogue lines after a dual cue header.
    pub fn read_dual(&mut self, left: String, right: String, revised: bool) -> ScriptElement {
        let mut l = DialogueBlock {
            character: left,
            parenthetical: None,
            lines: Vec::new(),
            revised,
            take_links: Vec::new(),
        };
        let mut r = DialogueBlock {
            character: right,
            ..l.clone()
        };
        while self.idx < self.lines.len() {
            let (dl, drev) = strip_revision_asterisk(&self.lines[self.idx]);
            let dt = dl.trim();
            if dt.is_empty() || parse_scene_heading(dt).is_some() {
                break;
            }
            if self.indented && indent_of(&dl) < 5 && !dt.contains("//") {
                break;
            }
            l.revised |= drev;
            r.revised |= drev;
            match dt.split_once("//") {
                Some((a, b)) => {
                    push_speech_line(&mut l, a.trim());
                    push_speech_line(&mut r, b.trim());
                }
                None => push_speech_line(&mut l, dt),
            }
            self.idx += 1;
        }
        let any = l.revised || r.revised;
        ScriptElement::DualDialogue {
            id: String::new(),
            left: l,
            right: r,
            revised: any,
        }
    }

    /// Join action lines into one paragraph until a blank line or another element starts.
    pub fn read_action(&mut self, first: &str, first_revised: bool) -> (String, bool) {
        let mut text = first.trim().to_owned();
        let mut revised = first_revised;
        while self.idx < self.lines.len() {
            let (al, arev) = strip_revision_asterisk(&self.lines[self.idx]);
            let at = al.trim();
            if at.is_empty()
                || parse_scene_heading(at).is_some()
                || self.is_cue(&al)
                || at.contains("//")
                || (self.indented && indent_of(&al) >= 5)
            {
                break;
            }
            text.push(' ');
            text.push_str(at);
            revised |= arev;
            self.idx += 1;
        }
        (text, revised)
    }
}

fn push_speech_line(block: &mut DialogueBlock, text: &str) {
    if text.is_empty() {
        return;
    }
    let is_paren = text.starts_with('(') && text.ends_with(')');
    if is_paren && block.lines.is_empty() && block.parenthetical.is_none() {
        block.parenthetical = Some(text.to_owned());
    } else {
        block.lines.push(text.to_owned());
    }
}

/// Merge `NAME (CONT'D)` after a page break into the speech it continues.
pub(crate) fn continues_previous(elements: &[ScriptElement], cue_raw: &str, name: &str) -> bool {
    let up = cue_raw.to_uppercase();
    if !(up.contains("CONT'D") || up.contains("CONT\u{2019}D") || up.contains("CONTD")) {
        return false;
    }
    matches!(elements.last(), Some(ScriptElement::Dialogue { block, .. }) if clean_character_name(&block.character) == name)
}

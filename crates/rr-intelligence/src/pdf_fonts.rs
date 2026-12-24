//! Rewrites the letter widths of composite fonts into the one form `pdf-extract` reads.
//!
//! A `/W` table may say `first [w w w]` or `first last w`. `pdf-extract` 0.12 reads the second
//! form wrongly and takes every letter of it for a full em wide, so neighbouring words run
//! into each other.

use pdf_extract::{Dictionary, Document, Object, ObjectId};

/// More letters than any font has; stops a broken file from filling the memory.
const MAX_LETTERS: i64 = 65_536;

/// Deeper than any font sits inside another object.
const MAX_DEPTH: usize = 12;

pub(crate) fn spell_out_widths(doc: &mut Document) {
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in ids {
        // Taken out for the time being, so that its references can be followed.
        let Some(mut object) = doc.objects.remove(&id) else {
            continue;
        };
        fix_fonts(doc, &mut object, 0);
        doc.objects.insert(id, object);
    }
}

/// A font is an object of its own, or written out inside the one that uses it.
fn fix_fonts(doc: &Document, object: &mut Object, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    match object {
        Object::Array(items) => {
            for item in items {
                fix_fonts(doc, item, depth + 1);
            }
        }
        Object::Dictionary(dict) => {
            if is_composite(dict) {
                if let Some(widths) = widths_of(doc, dict).and_then(|w| spell_out(doc, &w)) {
                    dict.set("W", Object::Array(widths));
                }
                return;
            }
            for (_, item) in dict.iter_mut() {
                fix_fonts(doc, item, depth + 1);
            }
        }
        _ => {}
    }
}

fn is_composite(font: &Dictionary) -> bool {
    font.get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|n| n.starts_with(b"CIDFontType"))
}

fn widths_of(doc: &Document, font: &Dictionary) -> Option<Vec<Object>> {
    let table = resolve(doc, font.get(b"W").ok()?)?;
    table.as_array().ok().cloned()
}

fn resolve<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Object> {
    match object {
        Object::Reference(id) => doc.get_object(*id).ok(),
        other => Some(other),
    }
}

/// The table in `first [w ...]` form only, or `None` when it already is (or is broken).
fn spell_out(doc: &Document, table: &[Object]) -> Option<Vec<Object>> {
    let mut out = Vec::new();
    let mut changed = false;
    let mut letters = 0;
    let mut i = 0;
    while i + 1 < table.len() {
        let first = resolve(doc, &table[i])?.as_i64().ok()?;
        let second = resolve(doc, &table[i + 1])?;
        if second.as_array().is_ok() {
            changed |= matches!(table[i + 1], Object::Reference(_));
            out.extend([Object::Integer(first), second.clone()]);
            i += 2;
            continue;
        }
        let last = second.as_i64().ok()?;
        let width = resolve(doc, table.get(i + 2)?)?.clone();
        let count = last.checked_sub(first)?.checked_add(1)?;
        letters += count.max(0);
        if letters > MAX_LETTERS {
            return None;
        }
        if count > 0 {
            let same = vec![width; usize::try_from(count).ok()?];
            out.extend([Object::Integer(first), Object::Array(same)]);
        }
        changed = true;
        i += 3;
    }
    changed.then_some(out)
}

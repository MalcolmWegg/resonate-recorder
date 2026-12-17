//! Final Draft (`.fdx`) XML parser using `quick-xml` (`SIGNATURE_FEATURES.md` §9, Q51 Dual Dialogue).

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::error::{IntelligenceError, Result};
use crate::sides_model::{DialogueBlock, RevisionColor, ScriptElement, SidesDocument, SidesScene};

#[derive(Debug, Default)]
struct FdxParagraph {
    kind: String,
    scene_number: Option<String>,
    revised: bool,
    text: String,
}

/// Parse Final Draft `.fdx` XML into a structured `SidesDocument`.
pub fn parse_fdx(title: impl Into<String>, xml: &str) -> Result<SidesDocument> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut scenes: Vec<SidesScene> = Vec::new();
    let mut current_scene = SidesScene {
        scene_number: "1".to_owned(),
        heading: "OPENING".to_owned(),
        revised: false,
        elements: Vec::new(),
    };
    let mut has_scene = false;
    let mut rev_color = RevisionColor::White;
    let mut elem_counter = 0usize;

    let mut in_dual = false;
    let mut dual_paras: Vec<FdxParagraph> = Vec::new();
    let mut cur_para: Option<FdxParagraph> = None;
    let mut pending_dialogue: Option<DialogueBlock> = None;
    let mut in_text = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                match name.as_str() {
                    "DualDialogue" => {
                        flush_dialogue(
                            &mut current_scene,
                            &mut pending_dialogue,
                            &mut elem_counter,
                        );
                        in_dual = true;
                        dual_paras.clear();
                    }
                    "Paragraph" => {
                        let mut p = FdxParagraph::default();
                        for attr in e.attributes().flatten() {
                            let k = String::from_utf8_lossy(attr.key.as_ref());
                            let v = String::from_utf8_lossy(&attr.value).into_owned();
                            match k.as_ref() {
                                "Type" => p.kind = v,
                                "Number" => p.scene_number = Some(v),
                                "RevisionID" if !v.is_empty() => p.revised = true,
                                _ => {}
                            }
                        }
                        if p.kind == "DualDialogue" {
                            flush_dialogue(
                                &mut current_scene,
                                &mut pending_dialogue,
                                &mut elem_counter,
                            );
                            in_dual = true;
                            dual_paras.clear();
                        } else {
                            cur_para = Some(p);
                        }
                    }
                    "Text" => {
                        in_text = true;
                        if let Some(p) = cur_para.as_mut() {
                            for attr in e.attributes().flatten() {
                                if attr.key.as_ref() == b"RevisionID" && !attr.value.is_empty() {
                                    p.revised = true;
                                }
                            }
                        }
                    }
                    "Revision" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"Name" || attr.key.as_ref() == b"Color" {
                                let v = String::from_utf8_lossy(&attr.value);
                                if let Some(c) = RevisionColor::from_header_text(&v) {
                                    rev_color = c;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if in_text {
                    if let Some(p) = cur_para.as_mut() {
                        if let Ok(decoded) = e.unescape() {
                            if !p.text.is_empty() {
                                p.text.push(' ');
                            }
                            p.text.push_str(decoded.trim());
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                match name.as_str() {
                    "Text" => in_text = false,
                    "Paragraph" => {
                        if let Some(p) = cur_para.take() {
                            if in_dual {
                                dual_paras.push(p);
                            } else {
                                apply_paragraph(
                                    p,
                                    &mut scenes,
                                    &mut current_scene,
                                    &mut has_scene,
                                    &mut pending_dialogue,
                                    &mut elem_counter,
                                );
                            }
                        } else if in_dual {
                            in_dual = false;
                            if let Some(elem) = build_dual_element(&dual_paras, &mut elem_counter) {
                                current_scene.elements.push(elem);
                            }
                            dual_paras.clear();
                        }
                    }
                    "DualDialogue" => {
                        in_dual = false;
                        if let Some(elem) = build_dual_element(&dual_paras, &mut elem_counter) {
                            current_scene.elements.push(elem);
                        }
                        dual_paras.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                if e.name().as_ref() == b"Revision" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"Name" || attr.key.as_ref() == b"Color" {
                            let v = String::from_utf8_lossy(&attr.value);
                            if let Some(c) = RevisionColor::from_header_text(&v) {
                                rev_color = c;
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(IntelligenceError::Parser(format!(
                    "FDX XML parse error: {err}"
                )));
            }
            _ => {}
        }
        buf.clear();
    }

    flush_dialogue(&mut current_scene, &mut pending_dialogue, &mut elem_counter);
    if has_scene || !current_scene.elements.is_empty() {
        scenes.push(current_scene);
    }

    Ok(SidesDocument {
        title: title.into(),
        revision_color: rev_color,
        two_up_detected: false,
        watermarks_stripped: 0,
        raw_pdf_available: false,
        scenes,
    })
}

fn apply_paragraph(
    p: FdxParagraph,
    scenes: &mut Vec<SidesScene>,
    current_scene: &mut SidesScene,
    has_scene: &mut bool,
    pending_dialogue: &mut Option<DialogueBlock>,
    elem_counter: &mut usize,
) {
    let text = p.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    match p.kind.as_str() {
        "Scene Heading" => {
            flush_dialogue(current_scene, pending_dialogue, elem_counter);
            if *has_scene || !current_scene.elements.is_empty() {
                let finished = std::mem::replace(
                    current_scene,
                    SidesScene {
                        scene_number: String::new(),
                        heading: String::new(),
                        revised: false,
                        elements: Vec::new(),
                    },
                );
                scenes.push(finished);
            }
            *has_scene = true;
            current_scene.scene_number = p
                .scene_number
                .unwrap_or_else(|| (scenes.len() + 1).to_string());
            current_scene.heading = text;
            current_scene.revised = p.revised;
        }
        "Character" => {
            flush_dialogue(current_scene, pending_dialogue, elem_counter);
            let clean = text
                .split('(')
                .next()
                .unwrap_or(&text)
                .trim()
                .to_uppercase();
            *pending_dialogue = Some(DialogueBlock {
                character: clean,
                parenthetical: None,
                lines: Vec::new(),
                revised: p.revised,
                take_links: Vec::new(),
            });
        }
        "Parenthetical" => {
            if let Some(d) = pending_dialogue.as_mut() {
                d.parenthetical = Some(text);
                d.revised |= p.revised;
            }
        }
        "Dialogue" => {
            if let Some(d) = pending_dialogue.as_mut() {
                d.lines.push(text);
                d.revised |= p.revised;
            }
        }
        _ => {
            flush_dialogue(current_scene, pending_dialogue, elem_counter);
            *elem_counter += 1;
            current_scene.elements.push(ScriptElement::Action {
                id: format!("el-{:04}", *elem_counter),
                text,
                revised: p.revised,
            });
        }
    }
}

fn flush_dialogue(
    scene: &mut SidesScene,
    pending: &mut Option<DialogueBlock>,
    elem_counter: &mut usize,
) {
    if let Some(block) = pending.take() {
        if !block.lines.is_empty() {
            *elem_counter += 1;
            scene.elements.push(ScriptElement::Dialogue {
                id: format!("el-{:04}", *elem_counter),
                block,
            });
        }
    }
}

fn build_dual_element(paras: &[FdxParagraph], elem_counter: &mut usize) -> Option<ScriptElement> {
    let mut blocks: Vec<DialogueBlock> = Vec::new();
    for p in paras {
        let text = p.text.trim();
        if text.is_empty() {
            continue;
        }
        match p.kind.as_str() {
            "Character" => {
                let clean = text.split('(').next().unwrap_or(text).trim().to_uppercase();
                blocks.push(DialogueBlock {
                    character: clean,
                    parenthetical: None,
                    lines: Vec::new(),
                    revised: p.revised,
                    take_links: Vec::new(),
                });
            }
            "Parenthetical" => {
                if let Some(b) = blocks.last_mut() {
                    b.parenthetical = Some(text.to_owned());
                    b.revised |= p.revised;
                }
            }
            "Dialogue" => {
                if let Some(b) = blocks.last_mut() {
                    b.lines.push(text.to_owned());
                    b.revised |= p.revised;
                }
            }
            _ => {}
        }
    }
    if blocks.len() >= 2 {
        let right = blocks.remove(1);
        let left = blocks.remove(0);
        let revised = left.revised || right.revised;
        *elem_counter += 1;
        Some(ScriptElement::DualDialogue {
            id: format!("el-{:04}", *elem_counter),
            left,
            right,
            revised,
        })
    } else if blocks.len() == 1 {
        *elem_counter += 1;
        Some(ScriptElement::Dialogue {
            id: format!("el-{:04}", *elem_counter),
            block: blocks.remove(0),
        })
    } else {
        None
    }
}

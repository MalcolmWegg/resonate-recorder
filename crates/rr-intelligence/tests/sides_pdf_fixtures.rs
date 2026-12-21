//! Regression tests over made-up production sides ("LOW TIDE", see fixtures/sides/gen.py),
//! written the ways real tools write PDFs: base-14 Courier with ASCII85, an embedded
//! TrueType subset, CID/Identity-H fonts, a production pack (cover, diagonal watermark,
//! call sheet), 2-up landscape, and an image-only scan.

use std::path::PathBuf;

use rr_intelligence::{parse_sides_bytes, RevisionColor, ScriptElement, SidesDocument};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sides")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Flatten dialogue (dual dialogue as two speeches) to (scene, character, text, revised).
fn speeches(doc: &SidesDocument) -> Vec<(String, String, String, bool)> {
    let mut out = Vec::new();
    for sc in &doc.scenes {
        for el in &sc.elements {
            let blocks = match el {
                ScriptElement::Dialogue { block, .. } => vec![block],
                ScriptElement::DualDialogue { left, right, .. } => vec![left, right],
                ScriptElement::Action { .. } => Vec::new(),
            };
            for b in blocks {
                out.push((
                    sc.scene_number.clone(),
                    b.character.clone(),
                    b.lines.join(" "),
                    b.revised,
                ));
            }
        }
    }
    out
}

fn all_text(doc: &SidesDocument) -> String {
    serde_json::to_string(doc)
        .unwrap_or_default()
        .to_uppercase()
}

fn assert_low_tide(name: &str, expect_two_up: bool) {
    let doc = parse_sides_bytes(name, &fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let scenes: Vec<&str> = doc.scenes.iter().map(|s| s.scene_number.as_str()).collect();
    assert_eq!(scenes, ["12", "12A", "14"], "{name}: scenes");
    assert_eq!(
        doc.scenes[0].heading, "INT. HARBOR MASTER'S OFFICE - NIGHT",
        "{name}"
    );
    assert_eq!(doc.revision_color, RevisionColor::Blue, "{name}");
    assert_eq!(doc.two_up_detected, expect_two_up, "{name}: two_up");

    let sp = speeches(&doc);
    assert_eq!(sp.len(), 16, "{name}: speeches {sp:#?}");
    let find = |scene: &str, ch: &str, starts: &str| {
        sp.iter()
            .find(|s| s.0 == scene && s.1 == ch && s.2.starts_with(starts))
            .unwrap_or_else(|| panic!("{name}: missing {scene} {ch} '{starts}' in {sp:#?}"))
            .clone()
    };
    assert_eq!(
        find("12", "THEO", "I rang").2,
        "I rang the coast guard. They outrank you."
    );
    assert!(
        find("12", "JUNE", "And you didn't").3,
        "{name}: revised speech not flagged"
    );
    assert!(
        find("12A", "MARA", "The buoy").3,
        "{name}: revised speech not flagged"
    );
    find("12A", "JUNE", "Where are they?");
    find("12A", "THEO", "Give them a minute.");
    // (MORE) / JUNE (CONT'D) across the page break is one speech.
    assert!(find("12A", "JUNE", "You absolute fool")
        .2
        .ends_with("what that does to a person?"));
    find("12", "RADIO VOICE", "Harbor, this is Marigold.");

    let text = all_text(&doc);
    for junk in [
        "CAST COPY",
        "CALL SHEET",
        "CREW CALL",
        "HOSPITAL",
        "(MORE)",
        "BLUE REVISION",
    ] {
        assert!(!text.contains(junk), "{name}: leaked '{junk}'");
    }
}

#[test]
fn base14_courier_ascii85() {
    assert_low_tide("v1_base14.pdf", false);
}

#[test]
fn embedded_truetype_subset() {
    assert_low_tide("v2_ttf_subset.pdf", false);
}

#[test]
fn cid_identity_h_fonts() {
    assert_low_tide("v3_qt_cid.pdf", false);
}

#[test]
fn production_pack_with_cover_watermark_and_call_sheet() {
    assert_low_tide("v4_production.pdf", false);
}

#[test]
fn two_up_landscape() {
    assert_low_tide("v5_two_up.pdf", true);
}

#[test]
fn scanned_pdf_reports_missing_text_layer() {
    let err = parse_sides_bytes("scan", &fixture("v6_scanned.pdf")).err();
    let msg = err.map(|e| e.to_string()).unwrap_or_default();
    assert!(msg.contains("no text layer"), "got: {msg}");
}

//! Page layouts of working sides that were once read wrongly, rebuilt with made-up text
//! (see fixtures/sides/gen_layouts.py).

use std::path::PathBuf;

use rr_intelligence::{parse_sides_bytes, ScriptElement, SidesDocument};

fn read(name: &str) -> SidesDocument {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sides")
        .join(format!("layout_{name}.pdf"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    parse_sides_bytes(name, &bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn numbers(doc: &SidesDocument) -> Vec<&str> {
    doc.scenes
        .iter()
        .filter(|s| s.heading != "OPENING")
        .map(|s| s.scene_number.as_str())
        .collect()
}

/// "NAME: words" for speeches, the text for action.
fn lines(doc: &SidesDocument, scene: &str) -> Vec<String> {
    doc.scenes
        .iter()
        .filter(|s| s.scene_number == scene)
        .flat_map(|s| &s.elements)
        .map(|e| match e {
            ScriptElement::Action { text, .. } => text.clone(),
            ScriptElement::Dialogue { block, .. } => {
                format!("{}: {}", block.character, block.lines.join(" "))
            }
            ScriptElement::DualDialogue { left, right, .. } => {
                format!("DUAL {} / {}", left.character, right.character)
            }
        })
        .collect()
}

#[test]
fn a_scene_that_goes_on_further_back_stays_one_scene() {
    let doc = read("2_same_number_twice");
    assert_eq!(numbers(&doc), ["12", "14"]);
    assert_eq!(
        lines(&doc, "12"),
        [
            "Mara fills the kettle and sets it down on the cold stove.",
            "INT. SHED - NIGHT",
            "Jonas counts the oars twice and writes the number down.",
        ]
    );
}

#[test]
fn reads_every_way_a_heading_is_numbered() {
    assert_eq!(numbers(&read("3_heading_formats")), ["8.24", "A29", "30"]);
}

#[test]
fn a_call_sheet_with_set_names_is_not_script() {
    let doc = read("4_call_sheet_as_script");
    assert_eq!(numbers(&doc), ["12"]);
    assert_eq!(lines(&doc, "12").len(), 2);
}

#[test]
fn a_page_that_is_in_the_sides_twice_keeps_its_lines() {
    let doc = read("5_page_printed_twice");
    let barn = lines(&doc, "45");
    let first = [
        "Hay to the rafters. Mara climbs the ladder with the lamp.",
        "JONAS: Mind the third step, it is loose.",
        "MARA: No.",
        "She goes on up and the light goes with her into the dark.",
    ];
    assert_eq!(barn[..4], first);
    assert_eq!(barn[5..], first);
    // The same short answer on another page is not a page header.
    assert_eq!(lines(&doc, "46")[0], "JONAS: No.");
}

#[test]
fn a_long_header_does_not_cost_the_page() {
    let kitchen = lines(&read("6_long_header_page_dropped"), "12");
    assert!(kitchen.contains(&"JONAS: It was mine.".to_owned()));
    assert!(kitchen.contains(&"MARA: It was hers, and you knew it, and you kept it.".to_owned()));
}

#[test]
fn two_titles_on_one_row_are_not_two_speakers() {
    let doc = read("7_centred_capitals_as_dual");
    let text = lines(&doc, "12").join(" ");
    assert!(!text.contains("DUAL") && !text.contains(':'), "{text}");
    for part in [
        "THE NEXT DAY",
        "BACK AT SEA",
        "The boat.",
        "Rain on the deck.",
        "Wind.",
    ] {
        assert!(text.contains(part), "{part} is missing: {text}");
    }
}

#[test]
fn a_character_can_be_called_by_a_number() {
    assert_eq!(
        lines(&read("8_number_as_name"), "12")[1..],
        [
            "SEVEN: Who are you?",
            "11: Nobody told me your name.",
            "SEVEN: It is confidential, they said.",
        ]
    );
}

#[test]
fn a_list_of_scenes_is_not_script() {
    assert_eq!(numbers(&read("10_list_of_scenes")), ["12"]);
}

#[test]
fn words_do_not_run_into_each_other_when_a_font_gives_one_width_for_all() {
    for file in ["11_width_as_range", "11_width_inside_font"] {
        let doc = read(file);
        assert_eq!(doc.scenes[0].heading, "INT. KITCHEN - D12 - DAY", "{file}");
        assert_eq!(numbers(&doc), ["12"], "{file}");
    }
}

use rr_intelligence::{
    parse_callsheet_csv, parse_fdx, parse_sides_bytes, parse_sides_text, suggest_lav_tracks,
    RevisionColor, ScriptElement,
};

fn build_synthetic_two_up_pdf() -> Vec<u8> {
    let stream = "\
BT
1 0 0 1 72 720 Tm (BLUE REVISION PAGES - DO NOT COPY) Tj
1 0 0 1 72 690 Tm (42A INT. WAREHOUSE - NIGHT 42A) Tj
1 0 0 1 72 665 Tm (ALEX) Tj
1 0 0 1 72 645 Tm (Keep the generator quiet until we clear the dock. *) Tj
1 0 0 1 432 720 Tm (DO NOT COPY - MIXER COPY) Tj
1 0 0 1 432 690 Tm (SARAH) Tj
1 0 0 1 432 665 Tm (Copy that, moving to the north catwalk now.) Tj
1 0 0 1 432 640 Tm (42B EXT. LOADING DOCK - NIGHT 42B) Tj
1 0 0 1 432 615 Tm (MARCUS) Tj
1 0 0 1 432 595 Tm (Rolling into position on the alley side.) Tj
ET
";
    format!(
        "%PDF-1.4\n1 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n%%EOF\n",
        stream.len(),
        stream
    )
    .into_bytes()
}

#[test]
fn two_up_pdf_watermark_stripping_and_revisions() {
    let pdf = build_synthetic_two_up_pdf();
    let doc = parse_sides_bytes("Day12_Sides.pdf", &pdf).unwrap();

    assert!(doc.two_up_detected, "2-up half-page PDF must be detected");
    assert!(doc.raw_pdf_available);
    assert!(doc.watermarks_stripped >= 2);
    assert_eq!(doc.revision_color, RevisionColor::Blue);
    assert_eq!(doc.scenes.len(), 2);
    assert_eq!(doc.scenes[0].scene_number, "42A");
    assert_eq!(doc.scenes[1].scene_number, "42B");

    // Verify revision asterisk was captured on Alex's line.
    let sc42a = doc.find_scene("42A").unwrap();
    let alex_el = sc42a
        .elements
        .iter()
        .find(|e| e.characters().contains(&"ALEX"))
        .expect("ALEX dialogue must exist");
    match alex_el {
        ScriptElement::Dialogue { block, .. } => assert!(block.revised),
        _ => panic!("expected dialogue"),
    }
}

#[test]
fn fdx_dual_dialogue_and_callsheet() {
    let fdx = r#"<?xml version="1.0" encoding="UTF-8"?>
<FinalDraft DocumentType="Script" Version="4">
  <Revisions><Revision Name="Pink" Color="Pink"/></Revisions>
  <Content>
    <Paragraph Type="Scene Heading" Number="19C"><Text>INT. CONTROL ROOM - DAY</Text></Paragraph>
    <Paragraph Type="Action"><Text>Alarms pulse across the console.</Text></Paragraph>
    <Paragraph Type="DualDialogue">
      <Paragraph Type="Character"><Text>ALEX</Text></Paragraph>
      <Paragraph Type="Dialogue" RevisionID="1"><Text>Cut the main breaker now!</Text></Paragraph>
      <Paragraph Type="Character"><Text>SARAH</Text></Paragraph>
      <Paragraph Type="Dialogue"><Text>Wait, the backup tape is still rolling!</Text></Paragraph>
    </Paragraph>
  </Content>
</FinalDraft>"#;

    let doc = parse_fdx("Pilot.fdx", fdx).unwrap();
    assert_eq!(doc.revision_color, RevisionColor::Pink);
    let sc = doc.find_scene("19C").unwrap();
    assert_eq!(sc.elements.len(), 2);
    assert!(matches!(
        sc.elements[1],
        ScriptElement::DualDialogue { revised: true, .. }
    ));

    // Plain-text dual dialogue syntax check as well.
    let txt_doc = parse_sides_text(
        "PlainDual",
        "19C INT. CONTROL ROOM - DAY\nALEX // SARAH\nCut power now // Backup is rolling\n",
    );
    assert!(matches!(
        txt_doc.find_scene("19C").unwrap().elements[0],
        ScriptElement::DualDialogue { .. }
    ));

    // Call Sheet CSV import + Lav track suggestions.
    let csv = "\
Shoot Date: 2026-12-18
Scene,Location,Pages
42A,Warehouse,2 4/8
42B,Loading Dock,1 2/8
19C,Control Room,3/8
Cast #,Character,Actor,Call Time
1,ALEX CHEN,Jordan Rivera,06:00
2,SARAH VANCE,Maya Patel,06:30
";
    let cs = parse_callsheet_csv(csv);
    assert_eq!(cs.shoot_date.as_deref(), Some("2026-12-18"));
    assert_eq!(cs.shoot_order, vec!["42A", "42B", "19C"]);
    assert_eq!(cs.cast.len(), 2);
    let suggestions = suggest_lav_tracks(&cs, 5);
    assert_eq!(suggestions[0].channel_number, 5);
    assert_eq!(suggestions[0].suggested_track_name, "LAV ALEX");
    assert_eq!(suggestions[1].suggested_track_name, "LAV SARAH");
}

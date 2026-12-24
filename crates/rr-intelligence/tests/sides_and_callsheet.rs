use std::fs;
use std::path::PathBuf;

use rr_intelligence::{
    auto_match_character_tracks, link_transcript_to_sides, load_pinned_cues_nda,
    parse_callsheet_csv, parse_fdx, parse_sides_bytes, parse_sides_text, save_pinned_cues_nda,
    suggest_lav_tracks, AutoFollowEngine, PinnedScriptCue, RevisionColor, ScriptElement,
    TakeTranscript, TrackBinding, TranscriptSegment,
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
fn two_up_pdf_watermark_stripping_revisions_and_auto_follow() {
    let pdf = build_synthetic_two_up_pdf();
    let mut doc = parse_sides_bytes("Day12_Sides.pdf", &pdf).unwrap();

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

    // Bind characters to tracks.
    let tracks = vec![
        TrackBinding {
            track_index: 4,
            channel_number: 5,
            track_name: "LAV ALEX".into(),
            color_hex: "#00C853".into(),
        },
        TrackBinding {
            track_index: 5,
            channel_number: 6,
            track_name: "LAV SARAH".into(),
            color_hex: "#00E5FF".into(),
        },
        TrackBinding {
            track_index: 6,
            channel_number: 7,
            track_name: "LAV MARCUS".into(),
            color_hex: "#FFB000".into(),
        },
    ];
    let bindings = auto_match_character_tracks(&doc, &tracks);
    assert_eq!(bindings.get("ALEX").unwrap().channel_number, 5);
    assert_eq!(bindings.get("SARAH").unwrap().channel_number, 6);

    // Live Auto-Follow: jump to Scene 42A -> Alex speaks -> NEXT pulses CH 06 SARAH.
    let mut engine = AutoFollowEngine::new(true);
    engine.jump_to_scene("42A", &doc, &bindings);
    let st = engine.feed_live_phrase("keep the generator quiet until we clear", &doc, &bindings);
    assert_eq!(st.active_tracks, vec![4]);
    let next = st.next_speaker.as_ref().expect("next speaker hint");
    assert_eq!(next.track_indices, vec![5]);
    assert!(next.label.contains("CH 06 SARAH"));

    // Manual scroll pauses auto-follow; DPC > 1ms pauses auto-follow.
    engine.pause_from_manual_scroll();
    let paused = engine.feed_live_phrase("moving to the north catwalk", &doc, &bindings);
    assert_eq!(
        paused.active_tracks,
        vec![4],
        "must not advance while manually paused"
    );

    engine.resume_auto_follow();
    engine.update_dpc_latency_us(1_400);
    let dpc_paused = engine.feed_live_phrase("moving to the north catwalk", &doc, &bindings);
    assert!(dpc_paused.dpc_paused);
    assert_eq!(
        dpc_paused.active_tracks,
        vec![4],
        "must not advance while DPC > 1ms"
    );

    engine.update_dpc_latency_us(180);
    let resumed = engine.feed_live_phrase("moving to the north catwalk", &doc, &bindings);
    assert_eq!(resumed.active_tracks, vec![5]);

    // Post-record Line-to-Take linking.
    let tr = TakeTranscript::from_segments(
        "take-42a-03",
        "S001",
        "42A",
        3,
        PathBuf::from("42A_T03.WAV"),
        "base.en",
        "en",
        vec![
            TranscriptSegment {
                start_sec: 2.5,
                end_sec: 5.0,
                timecode: "01:24:11:00".into(),
                text: "Keep the generator quiet until we clear the dock.".into(),
                confidence: 0.95,
                words: vec![],
            },
            TranscriptSegment {
                start_sec: 6.0,
                end_sec: 8.5,
                timecode: "01:24:14:12".into(),
                text: "Copy that moving to the north catwalk now.".into(),
                confidence: 0.94,
                words: vec![],
            },
        ],
    );
    let linked = link_transcript_to_sides(&mut doc, &tr);
    assert_eq!(linked, 2);
    let sc42a_after = doc.find_scene("42A").unwrap();
    if let ScriptElement::Dialogue { block, .. } = &sc42a_after.elements[0] {
        assert_eq!(block.take_links.len(), 1);
        assert_eq!(block.take_links[0].take_label, "T03");
        assert_eq!(block.take_links[0].timecode, "01:24:11:00");
    } else {
        panic!("expected dialogue element 0");
    }
}

#[test]
fn fdx_dual_dialogue_callsheet_and_q52_pinned_cues() {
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

    // Verify Q51 Dual Dialogue highlights BOTH tracks simultaneously in Auto-Follow.
    let tracks = vec![
        TrackBinding {
            track_index: 4,
            channel_number: 5,
            track_name: "LAV ALEX".into(),
            color_hex: "#00C853".into(),
        },
        TrackBinding {
            track_index: 5,
            channel_number: 6,
            track_name: "LAV SARAH".into(),
            color_hex: "#00E5FF".into(),
        },
    ];
    let bindings = auto_match_character_tracks(&doc, &tracks);
    let mut engine = AutoFollowEngine::new(true);
    engine.jump_to_scene("19C", &doc, &bindings);
    let next = engine.state.next_speaker.as_ref().unwrap();
    assert!(next.is_dual_dialogue);
    assert_eq!(next.track_indices, vec![4, 5]);

    let st = engine.feed_live_phrase("cut the main breaker now", &doc, &bindings);
    assert_eq!(
        st.active_tracks,
        vec![4, 5],
        "Dual dialogue must pulse BOTH tracks"
    );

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

    // Q52 Pinned Script Sound Cues persisted strictly inside project folder (Q54 NDA).
    let proj = std::env::temp_dir().join(format!("rr_cues_{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&proj).unwrap();
    let cues = vec![PinnedScriptCue {
        id: "cue-01".into(),
        scene_number: "19C".into(),
        element_id: sc.elements[1].id().to_owned(),
        text: "Cue Boom 2 — door slam headroom".into(),
        color: "#FFB000".into(),
        author: "Mixer".into(),
    }];
    let path = save_pinned_cues_nda(&proj, &cues).unwrap();
    assert!(path.starts_with(proj.join(".resonate")));
    let loaded = load_pinned_cues_nda(&proj).unwrap();
    assert_eq!(loaded, cues);
    let _ = fs::remove_dir_all(&proj);
}

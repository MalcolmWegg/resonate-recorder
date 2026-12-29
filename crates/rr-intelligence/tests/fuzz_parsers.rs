//! Continuous Hardening: adversarial & deterministic fuzz suite for all document/transcript
//! parsers in `rr-intelligence` (PDF Sides, Final Draft FDX, Fountain, Call Sheet CSV, Whisper JSON).

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use rr_intelligence::{
    extract_pdf_text, parse_callsheet_csv, parse_fdx, parse_fountain, parse_sides_bytes,
    parse_sides_text, parse_whisper_full_json, ScriptFollower, ScriptLine,
};

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn fill_bytes(&mut self, buf: &mut [u8]) {
        for b in buf.iter_mut() {
            *b = (self.next_u64() & 0xFF) as u8;
        }
    }
}

#[test]
fn pdf_multi_stream_flate_bomb_is_bounded_and_never_panics() {
    // Build a synthetic PDF containing 40 compressed streams each expanding to ~2 MiB of spaces/BT.
    // Total uncompressed would be ~80 MiB, exceeding MAX_TOTAL_PDF_STREAM_BYTES (32 MiB).
    let mut chunk = b"BT (INT. STUDIO - DAY) Tj ".to_vec();
    chunk.resize(2 * 1024 * 1024, b' ');
    chunk.extend_from_slice(b"ET");

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&chunk).expect("deflate write");
    let compressed = enc.finish().expect("deflate finish");

    let mut pdf = b"%PDF-1.4\n".to_vec();
    for i in 0..40 {
        pdf.extend_from_slice(format!("{i} 0 obj << /Filter /FlateDecode >>\nstream\n").as_bytes());
        pdf.extend_from_slice(&compressed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    }

    // Must complete promptly without OOM or panic, and cap total pages/streams cleanly
    let res = extract_pdf_text(&pdf);
    assert!(
        res.is_ok(),
        "bounded extraction should succeed on valid prefix"
    );
    let extracted = res.expect("extracted");
    assert!(
        extracted.pages.len() <= 20,
        "total stream budget must bound extraction"
    );
}

#[test]
fn adversarial_pdf_fdx_fountain_callsheet_and_whisper_json_never_panic() {
    // Pathological PDFs: unclosed parens, stray escapes, truncated streams, NaN/Inf coords
    let bad_pdfs: &[&[u8]] = &[
        b"",
        b"%PDF-1.7\nstream\nBT (((((((((((((((((((((((( Tj ET\nendstream",
        b"%PDF-1.4\nstream\nBT (\\\\\\) Tj ET\nendstream",
        b"%PDF-1.4\n<< /Filter /FlateDecode >> stream\n\x78\x9c\xff\xff\xff\nendstream",
        b"%PDF-1.4\nstream\nBT 1 0 0 1 NaN inf Tm (HELLO) Tj ET\nendstream",
    ];
    for pdf in bad_pdfs {
        let _ = extract_pdf_text(pdf);
        let _ = parse_sides_bytes("bad.pdf", pdf);
    }

    // Pathological FDX XML
    let bad_fdx = [
        "",
        "<FinalDraft><Content><Paragraph Type=\"Dialogue\"><Text>",
        "<FinalDraft><Content><DualDialogue><Paragraph><Text>A</Text></Paragraph></DualDialogue></Content></FinalDraft>",
        "<<<>>><<<>>>",
    ];
    for xml in bad_fdx {
        let _ = parse_fdx("bad.fdx", xml);
    }

    // Pathological Whisper JSON (negative/reversed timestamps, huge offsets, empty tokens)
    let bad_whisper = [
        "",
        "{}",
        r#"{"transcription":[{"offsets":{"from":-5000,"to":-9000},"text":"hi","tokens":[{"text":" hi","offsets":{"from":-5000,"to":-9000},"p":-99.0}]}]}"#,
        r#"{"transcription":[{"offsets":{"from":999999999999,"to":0},"text":"   ","tokens":[]}]}"#,
        r#"{"transcription":[{"offsets":{"from":0,"to":100},"text":"Test.","tokens":[{"text":"[_BEG_]","offsets":{"from":0,"to":0},"p":1.0},{"text":" Test.","offsets":{"from":10,"to":90},"p":0.95}]}]}"#,
    ];
    for js in bad_whisper {
        let segs = parse_whisper_full_json(js, "01:00:00:00");
        for seg in segs {
            assert!(seg.end_sec >= seg.start_sec);
            assert!(seg.confidence.is_finite());
        }
    }

    // Deterministic PRNG fuzz across all parsers (400 iterations)
    let mut rng = SplitMix64(0x51DE_5F02_2026_1229);
    for iter in 0..400 {
        let len = (rng.next_u64() as usize) % 512;
        let mut buf = vec![0u8; len];
        rng.fill_bytes(&mut buf);

        if iter % 2 == 0 && len >= 5 {
            buf[..5].copy_from_slice(b"%PDF-");
            let _ = extract_pdf_text(&buf);
            let _ = parse_sides_bytes("fuzz.pdf", &buf);
        }
        let text = String::from_utf8_lossy(&buf);
        let _ = parse_sides_text("fuzz.txt", &text);
        let _ = parse_fountain("fuzz.fountain", &text);
        let _ = parse_fdx("fuzz.fdx", &text);
        let _ = parse_callsheet_csv(&text);
        let _ = parse_whisper_full_json(&text, "00:00:00:00");
    }

    // ScriptFollower with empty & noisy transcript inputs never panics
    let mut follower = ScriptFollower::new(
        "1A",
        vec![
            ScriptLine {
                scene: "1A".into(),
                element_id: "el-0".into(),
                character: "ALICE".into(),
                text: "We roll on sound speed.".into(),
            },
            ScriptLine {
                scene: "1A".into(),
                element_id: "el-1".into(),
                character: "BOB".into(),
                text: "Camera speed marker.".into(),
            },
        ],
    );
    let _ = follower.feed_partial("");
    let _ = follower.feed_partial("!!! ??? 12345");
    let pos = follower.feed_partial("we roll on sound speed");
    assert!(pos.is_some());
}

#[test]
fn a_call_sheet_with_accents_where_a_heading_could_be_is_read() {
    for line in [
        "CAFÉ é",
        "éééééééééééé",
        "DIRECTO\u{fffd}\u{fffd}",
        "日本語日本語日本語",
    ] {
        let _ = parse_callsheet_csv(line);
    }
}

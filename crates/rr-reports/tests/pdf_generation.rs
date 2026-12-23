use rr_reports::{
    render_sound_report_pdf, LogoImage, PageFormat, PdfReportConfig, ProductionInfo,
    ReportTakeEntry, ReportTrackInfo, RollReportData,
};
use rr_timecode::FrameRate;

fn sample_roll(take_count: usize) -> RollReportData {
    let production = ProductionInfo {
        production_name: "Midnight Signal (Unit A)".into(),
        roll: "S001".into(),
        date: "2026-12-13".into(),
        director: "A. Rivera".into(),
        location: "Stage 4 - Toronto".into(),
        sound_mixer: "M. Sterling, CAS".into(),
        boom_op: "J. Chen".into(),
        fps: FrameRate::Fps23_976,
        sample_rate: 48_000,
        bit_depth: 24,
        notes: "Dante 48k/24b Poly".into(),
    };
    let tracks = vec![
        ReportTrackInfo {
            channel_index: 1,
            name: "Mix L".into(),
            is_mix: true,
        },
        ReportTrackInfo {
            channel_index: 2,
            name: "Mix R".into(),
            is_mix: true,
        },
        ReportTrackInfo {
            channel_index: 3,
            name: "Boom 1".into(),
            is_mix: false,
        },
        ReportTrackInfo {
            channel_index: 4,
            name: "Lav Maya".into(),
            is_mix: false,
        },
    ];
    let mut takes = Vec::with_capacity(take_count);
    for i in 0..take_count {
        let is_false = i == 1;
        let is_wild = i == 2;
        takes.push(ReportTakeEntry {
            project: production.production_name.clone(),
            roll: "S001".into(),
            scene: format!("{}A", 12 + i / 4),
            take: format!("T{:02}", (i % 4) + 1),
            tc_start: format!("01:{:02}:00:00", i % 60),
            tc_end: format!("01:{:02}:30:00", i % 60),
            user_bits: "12 22 26 00".into(),
            duration_secs: 30.0,
            duration_tc: "00:00:30:00".into(),
            time_reference_samples: (3600 + i as u64 * 60) * 48_000,
            duration_frames: 30 * 48_000,
            circled: i % 3 == 0 && !is_false,
            wild_track: is_wild,
            false_take: is_false,
            ltc_free_run: i == 3,
            driver_auto_reset: false,
            notes: if is_false {
                "Actor tripped on slate".into()
            } else {
                "Clean dialogue, slight HVAC".into()
            },
            file_uid: format!("uid-{i:04}"),
            sample_rate: 48_000,
            bit_depth: 24,
            channels: 4,
            filename: format!("12A_T{:02}.WAV", i + 1),
            source_path: format!("12A_T{:02}.WAV", i + 1),
            sha256_hex: "deadbeef".repeat(8),
            verified_mirror: true,
            tracks: tracks.clone(),
            cues: Vec::new(),
        });
    }
    RollReportData {
        production,
        tracks,
        takes,
    }
}

/// Build a valid 2x2 8-bit RGB PNG using an uncompressed zlib-stored IDAT block.
fn make_valid_2x2_rgb_png() -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        let mut crc_buf = Vec::with_capacity(4 + payload.len());
        crc_buf.extend_from_slice(kind);
        crc_buf.extend_from_slice(payload);
        out.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
    }

    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    // IHDR: 2x2, 8-bit, RGB (color type 2)
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);

    // 2 scanlines: filter=0 + 2 RGB pixels (6 bytes) each = 14 raw bytes
    let raw: Vec<u8> = vec![
        0, 20, 180, 120, 20, 180, 120, // row 0
        0, 40, 200, 140, 40, 200, 140, // row 1
    ];
    // Zlib header (0x78, 0x01) + single stored DEFLATE block + Adler-32
    let mut zlib = vec![0x78, 0x01, 0x01];
    let len = raw.len() as u16;
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in &raw {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    png
}

/// Strictly validate PDF 1.4 structural framing and every byte offset in the `xref` table.
fn assert_valid_pdf_structure(bytes: &[u8]) {
    assert!(bytes.starts_with(b"%PDF-1.4\n"), "missing %PDF-1.4 header");
    let text = String::from_utf8_lossy(bytes);
    assert!(text.ends_with("%%EOF\n"), "missing %%EOF trailer");

    let startxref_pos = text.rfind("startxref\n").expect("startxref present");
    let xref_offset_str = text[startxref_pos + "startxref\n".len()..]
        .lines()
        .next()
        .expect("xref offset line");
    let xref_offset: usize = xref_offset_str.trim().parse().expect("valid xref offset");
    assert_eq!(&bytes[xref_offset..xref_offset + 5], b"xref\n");

    let xref_tail = std::str::from_utf8(&bytes[xref_offset..]).expect("ASCII xref section");
    let startxref_rel = xref_tail.rfind("startxref\n").expect("startxref in tail");
    let xref_section = &xref_tail[..startxref_rel];
    let mut lines = xref_section.lines();
    assert_eq!(lines.next(), Some("xref"));
    let range_line = lines.next().expect("xref range");
    let total_objs: usize = range_line
        .split_whitespace()
        .nth(1)
        .expect("total objects")
        .parse()
        .expect("numeric count");
    assert!(total_objs >= 8);

    // Entry 0 is free; entries 1..total_objs must point directly to "<obj> 0 obj\n"
    let first_free = lines.next().expect("free obj 0");
    assert!(first_free.starts_with("0000000000 65535 f"));
    for obj_num in 1..total_objs {
        let entry = lines.next().expect("xref entry");
        let off: usize = entry[..10].parse().expect("10-digit offset");
        let expected_prefix = format!("{obj_num} 0 obj\n");
        assert_eq!(
            &bytes[off..off + expected_prefix.len()],
            expected_prefix.as_bytes(),
            "xref offset mismatch for object {obj_num}"
        );
    }
}

#[test]
fn pdf_landscape_default_with_false_take_strikethrough_and_png_logo() {
    let roll = sample_roll(6);
    let cfg = PdfReportConfig {
        page_format: PageFormat::LetterLandscape,
        logo: Some(LogoImage::Png(make_valid_2x2_rgb_png())),
    };
    let pdf = render_sound_report_pdf(&roll, &cfg).expect("render PDF");
    assert_valid_pdf_structure(&pdf);

    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 792.00 612.00]"));
    assert!(text.contains("/Subtype /Image"));
    assert!(text.contains("/Predictor 15"));
    assert!(text.contains("/Im1 Do"));
    assert!(text.contains("Midnight Signal \\(Unit A\\)"));
    assert!(text.contains("ROLL: S001"));
    // Q21: False Take must be retained, flagged FALSE, grayed, and struck through
    assert!(text.contains("(FALSE)"));
    assert!(text.contains("(Actor tripped on slate)"));
    assert!(text.contains("0.520 0.520 0.560 RG"));
    assert!(text.contains("0.75 w"));
    assert!(text.contains("Page 1 of 1"));
}

#[test]
fn pdf_multipage_pagination_and_svg_logo_a4_portrait() {
    let roll = sample_roll(48);
    let svg = r#"<svg viewBox="0 0 120 40"><rect x="0" y="0" width="120" height="40"/><text>RESONATE</text></svg>"#;
    let cfg = PdfReportConfig {
        page_format: PageFormat::A4Portrait,
        logo: Some(LogoImage::Svg(svg.into())),
    };
    let pdf = render_sound_report_pdf(&roll, &cfg).expect("render multipage PDF");
    assert_valid_pdf_structure(&pdf);

    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 595.28 841.89]"));
    assert!(text.contains("(RESONATE)"));
    assert!(text.contains("Page 1 of 2"));
    assert!(text.contains("Page 2 of 2"));
}

#[test]
fn accents_reach_the_page() {
    let mut roll = sample_roll(1);
    roll.production.production_name = "Forêt (Québec)".into();
    let cfg = PdfReportConfig {
        page_format: PageFormat::LetterLandscape,
        logo: None,
    };
    let pdf = render_sound_report_pdf(&roll, &cfg).expect("render");
    assert_valid_pdf_structure(&pdf);
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains("For\\352t \\(Qu\\351bec\\)"),
        "accents are lost"
    );
    assert!(text.contains("/Encoding /WinAnsiEncoding"));
}

#[test]
fn pdf_rejects_corrupt_png_logo_cleanly() {
    let roll = sample_roll(1);
    let cfg = PdfReportConfig {
        page_format: PageFormat::LetterLandscape,
        logo: Some(LogoImage::Png(b"not-a-png".to_vec())),
    };
    let err = render_sound_report_pdf(&roll, &cfg).expect_err("must reject invalid PNG");
    assert!(err.to_string().contains("invalid report logo"));
}

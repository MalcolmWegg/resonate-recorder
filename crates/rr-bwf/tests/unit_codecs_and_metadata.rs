//! Unit & contract tests for codecs, RIFF/RF64 headers, BEXT v2, iXML 2.10, cue, and sanitizer.

use std::fs;
use std::path::PathBuf;

use rr_bwf::bext::{
    format_sound_devices_description, parse_sound_devices_description, BextChunk, BEXT_FIXED_SIZE,
    BWF_VERSION_2, DEFAULT_ORIGINATOR,
};
use rr_bwf::cue::{CueChunk, CuePoint, PRE_ROLL_MARKER_LABEL};
use rr_bwf::error::BwfError;
use rr_bwf::ixml::{
    default_tracks, mono_file_uid, IxmlMetadata, SpeedInfo, TrackFunction, TrackInfo, DEFAULT_ROLL,
    DEFAULT_TAKE, DEFAULT_TIMECODE_RATE,
};
use rr_bwf::rf64::{Ds64Chunk, Ds64TableEntry};
use rr_bwf::riff::{channel_mask_for_count, WavFormat, MAX_CHANNELS};
use rr_bwf::samples::{decode_to_f32_into, encode_f32_into, f32_to_i16, f32_to_i24, SampleFormat};
use rr_bwf::sanitize::{
    build_take_path, format_extended_windows_path_str, format_roll, format_take,
    is_windows_reserved, resolve_collision, sanitize_component, TakePathParams,
};
use uuid::Uuid;

fn temp_test_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-bwf-{prefix}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn sample_codecs_round_trip_and_edge_cases() {
    assert_eq!(f32_to_i16(0.0), 0);
    assert_eq!(f32_to_i16(1.0), i16::MAX);
    assert_eq!(f32_to_i16(-1.0), i16::MIN);
    assert_eq!(f32_to_i16(2.5), i16::MAX);
    assert_eq!(f32_to_i16(-2.5), i16::MIN);
    assert_eq!(f32_to_i16(f32::NAN), 0);

    assert_eq!(f32_to_i24(0.0), 0);
    assert_eq!(f32_to_i24(1.0), 8_388_607);
    assert_eq!(f32_to_i24(-1.0), -8_388_608);
    assert_eq!(f32_to_i24(f32::NAN), 0);

    let input = [-1.0f32, -0.5, -0.125, 0.0, 0.25, 0.75, 0.999];
    for (fmt, tol) in [
        (SampleFormat::Pcm16, 1e-4f32),
        (SampleFormat::Pcm24, 1e-6f32),
        (SampleFormat::Float32, 0.0f32),
    ] {
        let mut encoded = Vec::new();
        encode_f32_into(&input, fmt, &mut encoded);
        assert_eq!(encoded.len(), input.len() * fmt.bytes_per_sample());

        let mut decoded = Vec::new();
        decode_to_f32_into(&encoded, fmt, &mut decoded).expect("decode samples");
        assert_eq!(decoded.len(), input.len());
        for (a, b) in input.iter().zip(decoded.iter()) {
            assert!(
                (a - b).abs() <= tol,
                "fmt={fmt:?}: expected {a}, got {b} (tol {tol})"
            );
        }
    }

    let mut out = Vec::new();
    let err = decode_to_f32_into(&[0u8; 5], SampleFormat::Pcm24, &mut out).unwrap_err();
    assert!(matches!(err, BwfError::InvalidFrameAlignment { .. }));
}

#[test]
fn wav_format_channel_masks_and_validation() {
    assert_eq!(channel_mask_for_count(1), 0x0000_0004);
    assert_eq!(channel_mask_for_count(2), 0x0000_0003);
    assert_eq!(channel_mask_for_count(4), 0x0000_0033);
    assert_eq!(channel_mask_for_count(6), 0x0000_003F);
    assert_eq!(channel_mask_for_count(8), 0x0000_063F);
    assert_eq!(channel_mask_for_count(16), 0x0000_FFFF);
    assert_eq!(channel_mask_for_count(32), 0xFFFF_FFFF);
    assert_eq!(channel_mask_for_count(64), 0xFFFF_FFFF);
    assert_eq!(channel_mask_for_count(3), 0x0000_0007);

    assert!(WavFormat::new(0, 48_000, SampleFormat::Pcm24).is_err());
    assert!(WavFormat::new(MAX_CHANNELS + 1, 48_000, SampleFormat::Pcm24).is_err());
    assert!(WavFormat::new(2, 0, SampleFormat::Pcm24).is_err());

    for fmt_kind in [
        SampleFormat::Pcm16,
        SampleFormat::Pcm24,
        SampleFormat::Float32,
    ] {
        for ch in [1u16, 2, 6, 8, 64] {
            let wf = WavFormat::new(ch, 48_000, fmt_kind).expect("valid wav format");
            let bytes = wf.to_fmt_bytes().expect("serialize fmt");
            assert_eq!(bytes.len(), 40);
            let parsed = WavFormat::from_fmt_bytes(&bytes).expect("parse fmt");
            assert_eq!(parsed, wf);
        }
    }
}

#[test]
fn ds64_chunk_round_trip_and_table() {
    let mut ds64 = Ds64Chunk::new(5_000_000_000, 4_999_990_000, 34_722_152);
    ds64.table.push(Ds64TableEntry {
        chunk_id: *b"iXML",
        chunk_size: 4_300_000_000,
    });
    let encoded = ds64.to_bytes().expect("encode ds64");
    assert_eq!(encoded.len(), 28 + 12);
    let parsed = Ds64Chunk::from_bytes(&encoded).expect("decode ds64");
    assert_eq!(parsed, ds64);
    assert!(Ds64Chunk::from_bytes(&encoded[..10]).is_err());
}

#[test]
fn bext_v2_layout_64bit_time_reference_and_sound_devices_tags() {
    let tr_high = BextChunk::time_reference_from_hms(18, 30, 15, 0.5, 192_000);
    assert!(
        tr_high > u32::MAX as u64,
        "test must exercise TimeReferenceHigh > 0"
    );

    let mut ixml = IxmlMetadata {
        project: "NIGHT_SHOOT".to_owned(),
        scene: "12A".to_owned(),
        take: "03".to_owned(),
        tape: "S001".to_owned(),
        circled: true,
        wild_track: false,
        false_take: false,
        note: "Clean dialogue".to_owned(),
        tracks: default_tracks(4),
        ..IxmlMetadata::default()
    };

    let mut bext = BextChunk {
        originator_reference: "RESONATE-CART01".to_owned(),
        origination_date: "2026-12-13".to_owned(),
        origination_time: "18:30:15".to_owned(),
        time_reference: tr_high,
        loudness_value: -2300,
        loudness_range: 650,
        max_true_peak_level: -120,
        ..BextChunk::default()
    };
    bext.set_sound_devices_description(&ixml, Some("12A_T03.WAV"));
    let hist = BextChunk::format_coding_history_line(
        SampleFormat::Pcm24,
        192_000,
        4,
        "RESONATE-CART01",
        "2026-12-13",
        "18:30:15",
        1,
        "-0500",
        None,
    );
    bext.append_coding_history(&hist);

    let raw = bext.to_bytes();
    assert!(raw.len() > BEXT_FIXED_SIZE);
    assert_eq!(u16::from_le_bytes([raw[346], raw[347]]), BWF_VERSION_2);
    assert_eq!(
        u32::from_le_bytes([raw[338], raw[339], raw[340], raw[341]]) as u64,
        tr_high & 0xFFFF_FFFF
    );
    assert_eq!(
        u32::from_le_bytes([raw[342], raw[343], raw[344], raw[345]]) as u64,
        tr_high >> 32
    );

    let parsed = BextChunk::from_bytes(&raw).expect("parse bext");
    assert_eq!(parsed.originator, DEFAULT_ORIGINATOR);
    assert_eq!(parsed.time_reference, tr_high);
    assert_eq!(parsed.version, BWF_VERSION_2);
    assert_eq!(parsed.loudness_value, -2300);
    assert_eq!(parsed.coding_history, hist);

    let kv = parse_sound_devices_description(&parsed.description);
    assert!(kv.contains(&("sPROJECT".to_owned(), "NIGHT_SHOOT".to_owned())));
    assert!(kv.contains(&("sSCENE".to_owned(), "12A".to_owned())));
    assert!(kv.contains(&("sTAKE".to_owned(), "03".to_owned())));
    assert!(kv.contains(&("sTAPE".to_owned(), "S001".to_owned())));
    assert!(kv.contains(&("sCIRCLED".to_owned(), "TRUE".to_owned())));
    assert!(kv.contains(&("sTRK1".to_owned(), "Mix L".to_owned())));
    assert!(kv.contains(&("sTRK3".to_owned(), "Boom".to_owned())));

    // Ensure 256-byte strict cap even with 64 long track names.
    ixml.tracks = (1..=64)
        .map(|i| TrackInfo {
            channel_index: i,
            interleave_index: i,
            name: format!("Very Long Actor Name Number {i}"),
            function: TrackFunction::Iso,
        })
        .collect();
    let bounded = format_sound_devices_description(&ixml, Some("LONG_FILE.WAV"));
    assert!(bounded.len() <= 256);
}

#[test]
fn ixml_round_trip_escaping_and_defaults() {
    let def = IxmlMetadata::default();
    assert_eq!(def.tape, DEFAULT_ROLL);
    assert_eq!(def.take, DEFAULT_TAKE);
    assert_eq!(def.speed.timecode_rate, DEFAULT_TIMECODE_RATE);

    let uid = "550e8400-e29b-41d4-a716-446655440000";
    assert_eq!(
        mono_file_uid(uid, 3),
        "550e8400-e29b-41d4-a716-446655440003"
    );

    let meta = IxmlMetadata {
        project: "Tom & Jerry <Film>".to_owned(),
        scene: "42B".to_owned(),
        take: "07".to_owned(),
        tape: "S004".to_owned(),
        circled: true,
        wild_track: true,
        false_take: false,
        note: "Boom cue: \"door slam\" & wind".to_owned(),
        file_uid: uid.to_owned(),
        ubits: "12 13 26 00".to_owned(),
        speed: SpeedInfo {
            timecode_rate: "24000/1001".to_owned(),
            timecode_flag: Some("NDF".to_owned()),
            sample_rate: 48_000,
        },
        tracks: vec![
            TrackInfo {
                channel_index: 1,
                interleave_index: 1,
                name: "Mix L".to_owned(),
                function: TrackFunction::Mix,
            },
            TrackInfo {
                channel_index: 5,
                interleave_index: 2,
                name: "Boom <Main>".to_owned(),
                function: TrackFunction::Iso,
            },
        ],
    };

    let xml = meta.to_xml().expect("serialize ixml");
    assert!(!xml.starts_with('\u{FEFF}'), "must not emit UTF-8 BOM");
    let padded = format!("{xml}\0\0\0");
    let parsed = IxmlMetadata::from_xml(&padded).expect("parse ixml");
    assert_eq!(parsed, meta);
}

#[test]
fn cue_chunk_and_adtl_labels_round_trip() {
    let cues = CueChunk::pre_roll_marker(240_000);
    let cue_bytes = cues.to_cue_bytes().expect("encode cue");
    let adtl_bytes = cues
        .to_adtl_list_bytes()
        .expect("encode adtl")
        .expect("adtl present");

    let mut parsed = CueChunk::from_cue_bytes(&cue_bytes).expect("parse cue");
    parsed
        .apply_adtl_list_bytes(&adtl_bytes)
        .expect("apply adtl");
    assert_eq!(
        parsed.points,
        vec![CuePoint {
            id: 1,
            sample_offset: 240_000,
            label: Some(PRE_ROLL_MARKER_LABEL.to_owned()),
        }]
    );
}

#[test]
fn sanitizer_reserved_names_extended_paths_and_collisions() {
    assert_eq!(format_roll(1), "S001");
    assert_eq!(format_take(3), "T03");
    assert_eq!(format_take(100), "T100");

    assert_eq!(sanitize_component("12A/B:C?*\"<>|"), "12A_B_C______");
    assert_eq!(sanitize_component("CON"), "_CON");
    assert_eq!(sanitize_component("nul.txt"), "_nul.txt");
    assert_eq!(sanitize_component("  ...  "), "_");
    assert!(is_windows_reserved("COM9"));
    assert!(is_windows_reserved("lpt1"));
    assert!(!is_windows_reserved("S001"));

    let long_win = format!(r"C:\Projects\{}\12A_T01.WAV", "A".repeat(250));
    assert!(format_extended_windows_path_str(&long_win).starts_with(r"\\?\C:\"));
    let long_unc = format!(r"\\NAS\Share\{}\12A_T01.WAV", "B".repeat(250));
    assert!(format_extended_windows_path_str(&long_unc).starts_with(r"\\?\UNC\NAS\Share\"));

    let dir = temp_test_dir("sanitize");
    let p = build_take_path(
        &dir,
        &TakePathParams {
            project: "My:Film",
            roll: "S001",
            scene: "12A",
            take: "03",
            wild_track: true,
            false_take: false,
            mono_track: Some(4),
        },
    );
    assert!(p.ends_with("My_Film/S001/12A_WILD_T03_T04.WAV"));

    let base = dir.join("12A_T01.WAV");
    fs::write(&base, b"1").expect("create base");
    let c1 = resolve_collision(&base);
    assert!(c1.ends_with("12A_T01_01.WAV"));
    fs::write(&c1, b"2").expect("create collision 1");
    let c2 = resolve_collision(&base);
    assert!(c2.ends_with("12A_T01_02.WAV"));

    let _ = fs::remove_dir_all(&dir);
}

/// Regression: loud positive samples came out one step too low.
#[test]
fn every_step_of_the_converter_comes_back_as_it_went_in() {
    for i in (-8_388_608..=8_388_607)
        .step_by(257)
        .chain([8_388_606, 8_388_607])
    {
        assert_eq!(f32_to_i24(i as f32 / 8_388_608.0), i);
    }
    for i in i16::MIN..=i16::MAX {
        assert_eq!(f32_to_i16(f32::from(i) / 32_768.0), i);
    }
}

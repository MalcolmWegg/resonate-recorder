//! Integration tests for Poly/Mono streaming, RF64 upgrade, in-place re-tagging,
//! False Take workflow, and power-loss crash recovery.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use rr_bwf::{
    default_tracks, hash_data_chunk, mark_false_take, needs_recovery, read_metadata, recover_file,
    retag_file, scan_and_recover_dir, BextChunk, BwfReader, BwfWriter, CueChunk, IxmlMetadata,
    MonoBwfWriter, RecoveryOptions, RetagMode, RetagUpdate, SampleFormat, TrackFunction, TrackInfo,
    WavFormat, WriterConfig,
};
use uuid::Uuid;

fn temp_test_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-bwf-{prefix}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn sine_interleaved(frames: usize, channels: usize, sample_rate: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * channels);
    for f in 0..frames {
        let t = f as f32 / sample_rate;
        for ch in 0..channels {
            let freq = 440.0 + (ch as f32) * 110.0;
            let amp = 0.25;
            out.push((2.0 * std::f32::consts::PI * freq * t).sin() * amp);
        }
    }
    out
}

#[test]
fn poly_round_trip_all_bit_depths_and_odd_data_chunk_pad() {
    let dir = temp_test_dir("poly");

    for (name, channels, frames, sample_format, tol) in [
        (
            "16bit_stereo.wav",
            2u16,
            480usize,
            SampleFormat::Pcm16,
            1e-4f32,
        ),
        (
            "24bit_odd_mono.wav",
            1u16,
            101usize,
            SampleFormat::Pcm24,
            1e-6f32,
        ),
        (
            "24bit_8ch.wav",
            8u16,
            512usize,
            SampleFormat::Pcm24,
            1e-6f32,
        ),
        ("32f_4ch.wav", 4u16, 300usize, SampleFormat::Float32, 0.0f32),
    ] {
        let path = dir.join(name);
        let fmt = WavFormat::new(channels, 48_000, sample_format).expect("wav fmt");
        let ixml = IxmlMetadata {
            project: "TEST_FILM".to_owned(),
            scene: "1A".to_owned(),
            take: "01".to_owned(),
            tracks: default_tracks(channels),
            ..IxmlMetadata::default()
        };
        let mut cfg = WriterConfig::new(fmt, BextChunk::default(), ixml.clone());
        cfg.cues = Some(CueChunk::pre_roll_marker(48));

        let samples = sine_interleaved(frames, channels as usize, 48_000.0);
        let mut writer = BwfWriter::create(&path, cfg).expect("create writer");
        writer.write_interleaved_f32(&samples).expect("write audio");
        writer.flush_header().expect("manual flush");
        writer.finalize().expect("finalize");

        let mut reader = BwfReader::open(&path).expect("open reader");
        let meta = reader.metadata();
        assert_eq!(meta.format, fmt);
        assert_eq!(meta.frame_count, frames as u64);
        assert_eq!(meta.data_size, (frames * fmt.block_align() as usize) as u64);
        assert_eq!(
            meta.riff_header_size as u64,
            meta.file_size - 8,
            "RIFF size must match exact file_size - 8 even on odd data chunk ({name})"
        );
        assert!(!needs_recovery(&path).expect("needs_recovery check"));

        let mut decoded = Vec::new();
        let read_frames = reader
            .read_frames_f32(frames + 10, &mut decoded)
            .expect("read");
        assert_eq!(read_frames, frames);
        for (a, b) in samples.iter().zip(decoded.iter()) {
            assert!((a - b).abs() <= tol, "{name}: {a} vs {b}");
        }

        // Verify seek_frame lands on exact sample offset.
        reader.seek_frame(50).expect("seek");
        let mut tail = Vec::new();
        let tail_frames = reader.read_frames_f32(10, &mut tail).expect("read tail");
        assert_eq!(tail_frames, 10);
        let expected_slice = &samples[50 * channels as usize..60 * channels as usize];
        for (a, b) in expected_slice.iter().zip(tail.iter()) {
            assert!((a - b).abs() <= tol);
        }
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rf64_forced_and_automatic_threshold_upgrade() {
    let dir = temp_test_dir("rf64");
    let fmt = WavFormat::new(4, 48_000, SampleFormat::Pcm24).expect("fmt");
    let samples = sine_interleaved(2_000, 4, 48_000.0); // 24,000 bytes

    // 1. Auto-upgrade from RIFF -> RF64 when threshold exceeded.
    let auto_path = dir.join("auto_rf64.wav");
    let mut auto_cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
    auto_cfg.ixml.tracks = default_tracks(4);
    auto_cfg.rf64_threshold_bytes = 8_192;
    let mut writer = BwfWriter::create(&auto_path, auto_cfg).expect("create auto writer");
    assert!(!writer.is_rf64());
    writer.write_interleaved_f32(&samples).expect("write");
    assert!(writer.is_rf64(), "must auto-upgrade to RF64 past threshold");
    writer.finalize().expect("finalize");

    let meta = read_metadata(&auto_path).expect("read auto rf64");
    assert!(meta.is_rf64);
    let ds64 = meta.ds64.expect("ds64 present");
    assert_eq!(ds64.sample_count, 2_000);
    assert_eq!(ds64.data_size, 24_000);
    assert_eq!(ds64.riff_size, meta.file_size - 8);
    assert!(!needs_recovery(&auto_path).expect("check clean"));

    // 2. Forced RF64 from inception.
    let forced_path = dir.join("forced_rf64.wav");
    let mut forced_cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
    forced_cfg.ixml.tracks = default_tracks(4);
    forced_cfg.force_rf64 = true;
    let mut writer2 = BwfWriter::create(&forced_path, forced_cfg).expect("create forced writer");
    assert!(writer2.is_rf64());
    writer2.write_interleaved_f32(&samples).expect("write");
    writer2.finalize().expect("finalize");

    let h1 = hash_data_chunk(&auto_path).expect("hash 1");
    let h2 = hash_data_chunk(&forced_path).expect("hash 2");
    assert_eq!(h1, h2, "identical audio payload in auto vs forced RF64");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mono_iso_writer_sparse_tracks_and_unique_uids() {
    let dir = temp_test_dir("mono");
    let fmt = WavFormat::new(3, 48_000, SampleFormat::Pcm24).expect("fmt");
    let ixml = IxmlMetadata {
        project: "DOC_SHOOT".to_owned(),
        scene: "5B".to_owned(),
        take: "02".to_owned(),
        tape: "S002".to_owned(),
        file_uid: "550e8400-e29b-41d4-a716-446655440000".to_owned(),
        tracks: vec![
            TrackInfo {
                channel_index: 1,
                interleave_index: 1,
                name: "Mix".to_owned(),
                function: TrackFunction::Mix,
            },
            TrackInfo {
                channel_index: 3,
                interleave_index: 2,
                name: "Boom".to_owned(),
                function: TrackFunction::Iso,
            },
            TrackInfo {
                channel_index: 7,
                interleave_index: 3,
                name: "Lav Sarah".to_owned(),
                function: TrackFunction::Iso,
            },
        ],
        ..IxmlMetadata::default()
    };

    let cfg = WriterConfig::new(fmt, BextChunk::default(), ixml);
    let mut mono = MonoBwfWriter::create(&dir, cfg).expect("create mono writer");
    let samples = sine_interleaved(301, 3, 48_000.0); // odd frames per mono 24-bit file!
    mono.write_interleaved_f32(&samples).expect("write mono");
    mono.flush_all_headers().expect("flush all");
    let paths = mono.finalize().expect("finalize mono");
    assert_eq!(paths.len(), 3);
    assert!(paths[0].ends_with("DOC_SHOOT/S002/5B_T02_T01.WAV"));
    assert!(paths[1].ends_with("DOC_SHOOT/S002/5B_T02_T03.WAV"));
    assert!(paths[2].ends_with("DOC_SHOOT/S002/5B_T02_T07.WAV"));

    let expected_uids = [
        "550e8400-e29b-41d4-a716-446655440001",
        "550e8400-e29b-41d4-a716-446655440003",
        "550e8400-e29b-41d4-a716-446655440007",
    ];
    let expected_names = ["Mix", "Boom", "Lav Sarah"];

    for (idx, p) in paths.iter().enumerate() {
        let meta = read_metadata(p).expect("read mono meta");
        assert_eq!(meta.format.channels, 1);
        assert_eq!(meta.frame_count, 301);
        assert_eq!(meta.riff_header_size as u64, meta.file_size - 8);
        let parsed_ixml = meta.ixml.expect("mono ixml");
        assert_eq!(parsed_ixml.file_uid, expected_uids[idx]);
        assert_eq!(parsed_ixml.tracks.len(), 1);
        assert_eq!(parsed_ixml.tracks[0].channel_index, 1);
        assert_eq!(parsed_ixml.tracks[0].interleave_index, 1);
        assert_eq!(parsed_ixml.tracks[0].name, expected_names[idx]);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn in_place_and_atomic_retag_preserve_data_sha256_and_false_take_moves_file() {
    let dir = temp_test_dir("retag");
    let roll_dir = dir.join("FEATURE").join("S001");
    let path = roll_dir.join("12A_T03.WAV");
    let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
    let cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());

    let samples = sine_interleaved(1_024, 2, 48_000.0);
    let mut writer = BwfWriter::create(&path, cfg).expect("create");
    writer.write_interleaved_f32(&samples).expect("write");
    writer.finalize().expect("finalize");

    let before_hash = hash_data_chunk(&path).expect("hash before");
    let before_meta = read_metadata(&path).expect("meta before");

    // 1. In-place re-tag (fits well inside 4096 JUNK budget).
    let mut updated_ixml = before_meta.ixml.clone().expect("ixml");
    updated_ixml.scene = "12B".to_owned();
    updated_ixml.circled = true;
    updated_ixml.note = "Print this take!".to_owned();
    let mode = retag_file(
        &path,
        RetagUpdate {
            bext: before_meta.bext.clone().expect("bext"),
            ixml: updated_ixml,
            cues: None,
            sync_sound_devices_description: true,
        },
    )
    .expect("in-place retag");
    assert_eq!(mode, RetagMode::InPlace);

    let after_hash = hash_data_chunk(&path).expect("hash after in-place");
    let after_meta = read_metadata(&path).expect("meta after in-place");
    assert_eq!(before_hash, after_hash, "data bytes MUST be bit-identical");
    assert_eq!(
        before_meta.data_payload_offset, after_meta.data_payload_offset,
        "in-place retag must not shift data offset"
    );
    assert!(after_meta.ixml.as_ref().expect("ixml").circled);
    assert_eq!(after_meta.ixml.as_ref().expect("ixml").scene, "12B");

    // 2. Atomic rewrite fallback when metadata exceeds JUNK space (> 5000 bytes note).
    let mut huge_ixml = after_meta.ixml.clone().expect("ixml");
    huge_ixml.note = "X".repeat(6_000);
    let mode2 = retag_file(
        &path,
        RetagUpdate {
            bext: after_meta.bext.clone().expect("bext"),
            ixml: huge_ixml,
            cues: None,
            sync_sound_devices_description: true,
        },
    )
    .expect("atomic rewrite retag");
    assert_eq!(mode2, RetagMode::AtomicRewrite);
    assert_eq!(
        before_hash,
        hash_data_chunk(&path).expect("hash after rewrite"),
        "atomic rewrite must also preserve data SHA-256 bit-for-bit"
    );

    // 3. False Take workflow: tags FALSE_TAKE=TRUE, appends CodingHistory, moves to FalseTakes/.
    let moved = mark_false_take(&path, "RESONATE-0001", "2026-12-13", "15:30:00", 7, "-0500")
        .expect("mark false take");
    assert!(!path.exists(), "original take should be moved");
    assert!(moved.ends_with("FEATURE/S001/FalseTakes/12A_T03_FALSE.WAV"));
    assert_eq!(before_hash, hash_data_chunk(&moved).expect("hash false"));

    let false_meta = read_metadata(&moved).expect("read false meta");
    assert!(false_meta.ixml.as_ref().expect("ixml").false_take);
    let bext = false_meta.bext.as_ref().expect("bext");
    assert!(bext.description.contains("sFALSE=TRUE"));
    assert!(bext.coding_history.contains("FALSE_TAKE"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn crash_recovery_truncates_partial_frame_patches_sizes_and_scans_dir() {
    let dir = temp_test_dir("crash");
    let tmp_wav = dir.join("14A_T01.WAV.resonate-tmp");
    let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt"); // block_align = 6

    // Create a file and finalize with 100 frames, then simulate sudden power loss by
    // appending 10 complete frames (60 bytes) + 5 stray partial-frame bytes without header update.
    let mut cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
    cfg.force_rf64 = true;
    let samples = sine_interleaved(100, 2, 48_000.0);
    let mut writer = BwfWriter::create(&tmp_wav, cfg).expect("create");
    writer.write_interleaved_f32(&samples).expect("write");
    writer.finalize().expect("finalize");

    let mut f = OpenOptions::new()
        .append(true)
        .open(&tmp_wav)
        .expect("open");
    f.write_all(&[0x11u8; 65])
        .expect("append 10 frames + 5 stray");
    f.sync_all().expect("sync");
    drop(f);

    assert!(needs_recovery(&tmp_wav).expect("needs recovery"));

    let opts = RecoveryOptions {
        recorder_id: "RESONATE-CART".to_owned(),
        date: "2026-12-13".to_owned(),
        time: "16:00:00".to_owned(),
        timezone: "-0500".to_owned(),
        counter: 9,
        rename_to_recovered: false,
    };
    let reports = scan_and_recover_dir(&dir, &opts).expect("scan and recover");
    assert_eq!(reports.len(), 1);
    let rep = &reports[0];
    assert_eq!(rep.recovered_frames, 110);
    assert_eq!(rep.recovered_data_bytes, 660);
    assert_eq!(rep.truncated_bytes, 5);
    assert!(rep.is_rf64);
    assert!(rep.recovered_path.ends_with("14A_T01.WAV"));
    assert!(!needs_recovery(&rep.recovered_path).expect("now clean"));

    let meta = read_metadata(&rep.recovered_path).expect("read recovered");
    assert_eq!(meta.frame_count, 110);
    assert_eq!(meta.ds64.expect("ds64").sample_count, 110);
    assert!(meta
        .bext
        .expect("bext")
        .coding_history
        .contains("CRASH_RECOVERY"));

    // Also test recovery fallback on a file created with zero JUNK reservation (force_rf64).
    let zero_junk_path = dir.join("zero_junk_crash.wav");
    let mut zcfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
    zcfg.force_rf64 = true;
    zcfg.junk_size_bytes = 0;
    let mut zw = BwfWriter::create(&zero_junk_path, zcfg).expect("create zero junk");
    zw.write_interleaved_f32(&samples).expect("write");
    zw.finalize().expect("finalize");
    let mut zf = OpenOptions::new()
        .append(true)
        .open(&zero_junk_path)
        .expect("open zero junk");
    zf.write_all(&[0x22u8; 15])
        .expect("append 2 frames + 3 stray");
    drop(zf);

    let zrep = recover_file(&zero_junk_path, &opts).expect("recover zero junk via atomic fallback");
    assert_eq!(zrep.recovered_frames, 102);
    assert_eq!(zrep.truncated_bytes, 3);
    assert!(!needs_recovery(&zero_junk_path).expect("zero junk now clean"));

    let _ = fs::remove_dir_all(&dir);
}

use rr_bwf::BwfWriter;
use std::fs;
use super::*;
use crate::cart::engine_bridge::DesktopEngine;
use rr_bwf::BextChunk;
use rr_bwf::IxmlMetadata;
use rr_bwf::SampleFormat;
use rr_bwf::WavFormat;
use rr_bwf::WriterConfig;

#[test]
fn segments_follow_patching_and_restart_with_exact_tc_after_a_gap() {
    let dir = std::env::temp_dir().join(format!("rr-ar-writer-gap-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let mut engine = DesktopEngine::new();
    engine.state.fps = "25".into();
    // Track 1 <- input 2, track 2 <- input 1 (crossed patch).
    engine.state.tracks[0].input_source = Some(1);
    engine.state.tracks[1].input_source = Some(0);
    let mut ar = AlwaysRecordEngine::new();
    ar.min_free_gb = 0.0;
    let cfg = AlwaysRecordConfigDto {
        enabled: true,
        target_dir: dir.to_string_lossy().into_owned(),
        max_gb: 10.0,
        track_mode: AlwaysRecordTrackMode::Custom,
        custom_track_indices: vec![0, 1],
    };
    let tx = ar
        .configure_and_start(cfg, &engine.state, 2, 48_000, (1_000, 5_000_000))
        .expect("start")
        .expect("sink");
    let block = |abs_frame: u64| ArChunk {
        abs_frame,
        samples: Arc::new([0.25_f32, -0.5].repeat(4_800)),
    };
    assert!(tx.send(block(1_000)));
    assert!(tx.send(block(5_800))); // contiguous
    assert!(tx.send(block(20_000))); // gap -> new segment
    drop(tx);

    let ar_dir = dir.join("_AlwaysRecord");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let metas = loop {
        let metas: Vec<_> = list_ar_segments_sorted(&ar_dir)
            .iter()
            .filter_map(|(p, _)| rr_bwf::read_metadata(p).ok())
            .collect();
        let done = metas.len() == 2 && metas[0].frame_count + metas[1].frame_count == 14_400;
        if done || std::time::Instant::now() > deadline {
            break metas;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(metas.len(), 2, "gap must start a new segment");
    assert_eq!(metas[0].frame_count, 9_600);
    assert_eq!(metas[1].frame_count, 4_800);
    let tr = |m: &rr_bwf::BwfMetadata| m.bext.as_ref().map(|b| b.time_reference);
    assert_eq!(tr(&metas[0]), Some(5_000_000));
    assert_eq!(tr(&metas[1]), Some(5_000_000 + 19_000));
    // Post must not read a 25 fps position at 23.976, or a file from 1970.
    for m in &metas {
        let speed = m.ixml.as_ref().map(|x| x.speed.timecode_rate.clone());
        assert_eq!(speed.as_deref(), Some("25/1"));
        let date = m.bext.as_ref().map(|b| b.origination_date.clone());
        assert!(date.is_some_and(|d| d.as_str() > "2020"));
    }

    let mut reader = rr_bwf::BwfReader::open(&list_ar_segments_sorted(&ar_dir)[0].0).expect("open");
    let mut first = Vec::new();
    reader.read_frames_f32(1, &mut first).expect("read");
    assert!((first[0] + 0.5).abs() < 1e-3, "track 1 carries input 2");
    assert!((first[1] - 0.25).abs() < 1e-3, "track 2 carries input 1");
    ar.stop();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prunes_oldest_segments() {
    let dir = std::env::temp_dir().join(format!("rr-ar-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ar_dir = dir.join("_AlwaysRecord");
    fs::create_dir_all(&ar_dir).expect("mkdir");

    // Create two small valid AR segments
    for name in ["AR_1000.WAV", "AR_2000.WAV"] {
        let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
        let mut w = BwfWriter::create(
            ar_dir.join(name),
            WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default()),
        )
        .expect("create");
        w.write_interleaved_f32(&[0.2_f32; 9600]).expect("write");
        w.finalize().expect("finalize");
    }

    let segs = list_ar_segments_sorted(&ar_dir);
    assert_eq!(segs.len(), 2);
    // Set cap smaller than 2 segments -> oldest (AR_1000.WAV) pruned
    let removed = prune_oldest_segments(&ar_dir, segs[1].1 + 64);
    assert_eq!(removed, 1);
    assert_eq!(list_ar_segments_sorted(&ar_dir).len(), 1);

    let _ = fs::remove_dir_all(&dir);
}

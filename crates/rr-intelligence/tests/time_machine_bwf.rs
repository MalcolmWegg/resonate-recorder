use std::f32::consts::PI;
use std::fs;
use std::process::Command;

use rr_bwf::read_metadata;
use rr_intelligence::{RehearsalSaveRequest, TimeMachineBuffer, TimeMachineConfig};

#[test]
fn rolling_ssd_scratch_evicts_old_segments_and_exports_verified_bwf() {
    let proj = std::env::temp_dir().join(format!("rr_tm_{}", uuid::Uuid::new_v4().simple()));
    let out_dir = proj.join("S001");
    fs::create_dir_all(&out_dir).unwrap();

    // Small 3s capacity / 1s segments to exercise real circular SSD wrap-around fast.
    let mut cfg = TimeMachineConfig::new(proj.clone(), 48_000, 4);
    cfg.capacity_secs = 3;
    cfg.segment_secs = 1;

    let mut tm = TimeMachineBuffer::open(cfg.clone()).unwrap();
    let start_tr = 48_000u64 * 3600; // 01:00:00:00

    // Push 5 full seconds (exceeding 3s capacity -> oldest segments evicted from SSD).
    let mut block = vec![0.0f32; 48_000 * 4];
    for sec in 0..5u64 {
        for f in 0..48_000usize {
            let t = f as f32 / 48_000.0;
            let freq = 440.0 + (sec as f32) * 110.0;
            let s = 0.25 * (2.0 * PI * freq * t).sin();
            block[f * 4] = s;
            block[f * 4 + 1] = s;
            block[f * 4 + 2] = s * 0.8;
            block[f * 4 + 3] = s * 0.6;
        }
        tm.push_frames(&block, start_tr + sec * 48_000).unwrap();
    }

    assert!(
        tm.buffered_secs() <= 4.01,
        "circular SSD buffer must bound disk usage"
    );
    assert!(tm.segment_count() <= 4);

    // 1-tap SAVE LAST 2 SEC -> valid 24-bit Poly BWF/iXML WAV tagged WILD / REHEARSAL.
    let saved = tm
        .save_last(
            &out_dir,
            &RehearsalSaveRequest {
                project_name: "MIDNIGHT_RUN".into(),
                roll: "S001".into(),
                scene: "42A".into(),
                take: 9,
                duration_secs: 2,
                frame_rate_label: "24000/1001".into(),
                track_names: vec![
                    "Mix L".into(),
                    "Mix R".into(),
                    "Boom 1".into(),
                    "Lav Alex".into(),
                ],
                notes: "Unscripted rehearsal gold".into(),
            },
        )
        .unwrap();

    assert!(saved.wav_path.is_file());
    assert_eq!(saved.frames_written, 96_000);
    assert_eq!(saved.duration_ms, 2_000);
    // Trailing 2 seconds of 5s stream start at sec 3 (`start_tr + 3 * 48_000`).
    assert_eq!(saved.start_time_reference, start_tr + 3 * 48_000);

    // Verify internal BWF/iXML metadata.
    let meta = read_metadata(&saved.wav_path).unwrap();
    assert_eq!(meta.format.channels, 4);
    assert_eq!(meta.format.sample_rate, 48_000);
    assert_eq!(
        meta.bext.as_ref().unwrap().time_reference,
        start_tr + 3 * 48_000
    );
    let ixml = meta.ixml.as_ref().unwrap();
    assert!(ixml.wild_track);
    assert_eq!(ixml.scene, "42A");
    assert_eq!(ixml.take, "09");
    assert!(ixml.note.contains("TIME-MACHINE REHEARSAL"));

    // Mandatory external validator check: mediainfo + ffprobe (AGENTS.md §2.2).
    let mi = Command::new("mediainfo")
        .arg("--Output=XML")
        .arg(&saved.wav_path)
        .output()
        .expect("mediainfo must be installed in CT 111");
    assert!(mi.status.success());
    let mi_xml = String::from_utf8_lossy(&mi.stdout);
    assert!(mi_xml.contains("<Format>Wave</Format>"));
    assert!(mi_xml.contains("<Channels>4</Channels>"));
    assert!(mi_xml.contains("<SamplingRate>48000</SamplingRate>"));

    let ff = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(&saved.wav_path)
        .output()
        .expect("ffprobe must be installed in CT 111");
    assert!(ff.status.success());
    let ff_json = String::from_utf8_lossy(&ff.stdout);
    assert!(ff_json.contains("\"channels\": 4"));
    assert!(ff_json.contains("\"sample_rate\": \"48000\""));

    // Purge cleans all scratch segments cleanly (Q54 NDA).
    tm.purge().unwrap();
    assert_eq!(tm.segment_count(), 0);
    let _ = fs::remove_dir_all(&proj);
}

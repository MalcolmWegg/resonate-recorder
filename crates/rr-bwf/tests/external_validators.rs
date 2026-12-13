//! External third-party validator proof (`mediainfo --Output=XML`, `mediainfo --Details=1`,
//! and `ffprobe`) per AGENTS.md §2.2 and docs/BWF_IXML_SPEC.md §6.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use rr_bwf::{
    default_tracks, hash_data_chunk, read_metadata, recover_file, retag_file, BextChunk, BwfWriter,
    CueChunk, IxmlMetadata, MonoBwfWriter, RecoveryOptions, RetagMode, RetagUpdate, SampleFormat,
    SpeedInfo, WavFormat, WriterConfig,
};
use uuid::Uuid;

fn temp_test_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rr-bwf-ext-{prefix}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run_mediainfo(path: &Path, args: &[&str]) -> String {
    let out = Command::new("mediainfo")
        .args(args)
        .arg(path)
        .output()
        .expect("mediainfo must be installed in CT 111");
    assert!(
        out.status.success(),
        "mediainfo {args:?} failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("mediainfo UTF-8")
}

fn run_ffprobe(path: &Path) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .expect("ffprobe must be installed in CT 111");
    assert!(
        out.status.success(),
        "ffprobe failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("ffprobe UTF-8")
}

fn make_sine(frames: usize, channels: usize, sample_rate: f32) -> Vec<f32> {
    let mut samples = Vec::with_capacity(frames * channels);
    for f in 0..frames {
        let t = f as f32 / sample_rate;
        for c in 0..channels {
            let freq = 1000.0 + (c as f32) * 50.0;
            samples.push((2.0 * std::f32::consts::PI * freq * t).sin() * 0.1);
        }
    }
    samples
}

fn sample_bext(sample_rate: u32, channels: u16, fmt: SampleFormat) -> BextChunk {
    let mut bext = BextChunk {
        originator_reference: "RESONATE-0001".to_owned(),
        origination_date: "2026-12-13".to_owned(),
        origination_time: "14:32:07".to_owned(),
        time_reference: BextChunk::time_reference_from_hms(14, 32, 7, 0.0, sample_rate),
        ..BextChunk::default()
    };
    let hist = BextChunk::format_coding_history_line(
        fmt,
        sample_rate,
        channels,
        "RESONATE-0001",
        "2026-12-13",
        "14:32:07",
        1,
        "+0000",
        None,
    );
    bext.append_coding_history(&hist);
    bext
}

#[test]
fn external_validators_poly_16_24_32f_bext_ixml_and_retag() {
    let dir = temp_test_dir("poly");

    let cases = [
        (
            "16bit_stereo.wav",
            2u16,
            48_000u32,
            SampleFormat::Pcm16,
            "pcm_s16le",
            16,
        ),
        (
            "24bit_8ch_film.wav",
            8u16,
            48_000u32,
            SampleFormat::Pcm24,
            "pcm_s24le",
            24,
        ),
        (
            "32f_4ch_96k.wav",
            4u16,
            96_000u32,
            SampleFormat::Float32,
            "pcm_f32le",
            32,
        ),
    ];

    for (fname, channels, sr, sfmt, expected_codec, expected_bits) in cases {
        let path = dir.join(fname);
        let wf = WavFormat::new(channels, sr, sfmt).expect("wav fmt");
        let ixml = IxmlMetadata {
            project: "RESONATE_FEATURE".to_owned(),
            scene: "12A".to_owned(),
            take: "03".to_owned(),
            tape: "S001".to_owned(),
            circled: true,
            note: "On-set external validator test".to_owned(),
            speed: SpeedInfo {
                timecode_rate: "24000/1001".to_owned(),
                timecode_flag: Some("NDF".to_owned()),
                sample_rate: sr,
            },
            tracks: default_tracks(channels),
            ..IxmlMetadata::default()
        };
        let bext = sample_bext(sr, channels, sfmt);
        let mut cfg = WriterConfig::new(wf, bext, ixml);
        cfg.cues = Some(CueChunk::pre_roll_marker(sr / 10));

        let frames = (sr / 4) as usize;
        let audio = make_sine(frames, channels as usize, sr as f32);
        let mut w = BwfWriter::create(&path, cfg).expect("create");
        w.write_interleaved_f32(&audio).expect("write");
        w.finalize().expect("finalize");

        let ff = run_ffprobe(&path);
        assert!(
            ff.contains(&format!("codec_name={expected_codec}")),
            "ffprobe:\n{ff}"
        );
        assert!(ff.contains(&format!("sample_rate={sr}")), "ffprobe:\n{ff}");
        assert!(
            ff.contains(&format!("channels={channels}")),
            "ffprobe:\n{ff}"
        );
        assert!(
            ff.contains(&format!("duration_ts={frames}")),
            "ffprobe:\n{ff}"
        );

        let mi = run_mediainfo(&path, &["--Output=XML"]);
        assert!(
            mi.contains(&format!("<Channels>{channels}</Channels>")),
            "mediainfo:\n{mi}"
        );
        assert!(
            mi.contains(&format!("<SamplingRate>{sr}</SamplingRate>")),
            "mediainfo:\n{mi}"
        );
        assert!(
            mi.contains(&format!("<BitDepth>{expected_bits}</BitDepth>")),
            "mediainfo:\n{mi}"
        );
        assert!(
            mi.contains("<bext_Version>2</bext_Version>"),
            "mediainfo:\n{mi}"
        );
        assert!(
            mi.contains("<Encoded_Date>2026-12-13 14:32:07</Encoded_Date>"),
            "mediainfo:\n{mi}"
        );
        assert!(
            mi.contains("<Delay>52327.000000000</Delay>"),
            "mediainfo TimeReference:\n{mi}"
        );
        assert!(mi.contains("RESONATE RECORDER"), "mediainfo:\n{mi}");
        assert!(
            mi.contains("sSCENE=12A"),
            "mediainfo dual-metadata SCENE:\n{mi}"
        );
        assert!(
            mi.contains("sTAPE=S001"),
            "mediainfo dual-metadata TAPE:\n{mi}"
        );
        assert!(
            mi.contains("sTRK1=Mix L"),
            "mediainfo dual-metadata TRK1:\n{mi}"
        );
    }

    // In-place re-tag verified with SHA-256 + mediainfo + ffprobe.
    let target = dir.join("24bit_8ch_film.wav");
    let hash_before = hash_data_chunk(&target).expect("hash before");
    let meta = read_metadata(&target).expect("meta");
    let mut new_ixml = meta.ixml.expect("ixml");
    new_ixml.scene = "99Z".to_owned();
    new_ixml.take = "12".to_owned();
    new_ixml.tape = "S009".to_owned();
    let mode = retag_file(
        &target,
        RetagUpdate {
            bext: meta.bext.expect("bext"),
            ixml: new_ixml,
            cues: None,
            sync_sound_devices_description: true,
        },
    )
    .expect("retag");
    assert_eq!(mode, RetagMode::InPlace);
    assert_eq!(hash_before, hash_data_chunk(&target).expect("hash after"));

    let mi_after = run_mediainfo(&target, &["--Output=XML"]);
    assert!(
        mi_after.contains("sSCENE=99Z"),
        "mediainfo after retag:\n{mi_after}"
    );
    assert!(
        mi_after.contains("sTAPE=S009"),
        "mediainfo after retag:\n{mi_after}"
    );
    let details_after = run_mediainfo(&target, &["--Details=1"]);
    assert!(
        details_after.contains("<SCENE>99Z</SCENE>"),
        "iXML after retag:\n{details_after}"
    );
    assert!(
        details_after.contains("<TAPE>S009</TAPE>"),
        "iXML after retag:\n{details_after}"
    );
    let ff_after = run_ffprobe(&target);
    assert!(
        ff_after.contains("duration_ts=12000"),
        "ffprobe after retag:\n{ff_after}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn external_validators_rf64_mono_iso_and_recovered_file() {
    let dir = temp_test_dir("rf64_mono_rec");

    // 1. RF64 6-channel 24-bit file.
    let rf64_path = dir.join("long_take_rf64.wav");
    let wf6 = WavFormat::new(6, 48_000, SampleFormat::Pcm24).expect("fmt");
    let mut rcfg = WriterConfig::new(
        wf6,
        sample_bext(48_000, 6, SampleFormat::Pcm24),
        IxmlMetadata {
            project: "RF64_TEST".to_owned(),
            scene: "22C".to_owned(),
            take: "04".to_owned(),
            tape: "S003".to_owned(),
            tracks: default_tracks(6),
            ..IxmlMetadata::default()
        },
    );
    rcfg.force_rf64 = true;
    let audio6 = make_sine(4_800, 6, 48_000.0);
    let mut w = BwfWriter::create(&rf64_path, rcfg).expect("create rf64");
    w.write_interleaved_f32(&audio6).expect("write rf64");
    w.finalize().expect("finalize rf64");

    let ff_rf64 = run_ffprobe(&rf64_path);
    assert!(ff_rf64.contains("codec_name=pcm_s24le"), "{ff_rf64}");
    assert!(ff_rf64.contains("channels=6"), "{ff_rf64}");
    assert!(ff_rf64.contains("duration_ts=4800"), "{ff_rf64}");
    let mi_rf64 = run_mediainfo(&rf64_path, &["--Output=XML"]);
    assert!(mi_rf64.contains("<Channels>6</Channels>"), "{mi_rf64}");
    assert!(mi_rf64.contains("sSCENE=22C"), "{mi_rf64}");

    // 2. Monophonic ISO 3-channel (odd frame count 4801 -> odd 24-bit data payload!).
    let wf3 = WavFormat::new(3, 48_000, SampleFormat::Pcm24).expect("fmt3");
    let mcfg = WriterConfig::new(
        wf3,
        sample_bext(48_000, 3, SampleFormat::Pcm24),
        IxmlMetadata {
            project: "MONO_TEST".to_owned(),
            scene: "7A".to_owned(),
            take: "01".to_owned(),
            tape: "S001".to_owned(),
            tracks: default_tracks(3),
            ..IxmlMetadata::default()
        },
    );
    let mut mw = MonoBwfWriter::create(&dir, mcfg).expect("mono create");
    let audio3 = make_sine(4_801, 3, 48_000.0);
    mw.write_interleaved_f32(&audio3).expect("mono write");
    let mono_paths = mw.finalize().expect("mono finalize");
    assert_eq!(mono_paths.len(), 3);
    for p in &mono_paths {
        let ff = run_ffprobe(p);
        assert!(ff.contains("channels=1"), "{ff}");
        assert!(ff.contains("codec_name=pcm_s24le"), "{ff}");
        assert!(ff.contains("duration_ts=4801"), "{ff}");
        let mi = run_mediainfo(p, &["--Output=XML"]);
        assert!(mi.contains("<Channels>1</Channels>"), "{mi}");
        assert!(mi.contains("sSCENE=7A"), "{mi}");
    }

    // 3. Corrupt/truncated RF64 file repaired by crash_recovery -> validated by ffprobe + mediainfo.
    let mut f = OpenOptions::new()
        .append(true)
        .open(&rf64_path)
        .expect("open");
    f.write_all(&[0x55u8; 25])
        .expect("append 1 frame (18 bytes) + 7 partial bytes");
    drop(f);
    let rep = recover_file(&rf64_path, &RecoveryOptions::default()).expect("recover");
    assert_eq!(rep.recovered_frames, 4_801);
    assert_eq!(rep.truncated_bytes, 7);

    let ff_rec = run_ffprobe(&rf64_path);
    assert!(
        ff_rec.contains("duration_ts=4801"),
        "ffprobe after recovery:\n{ff_rec}"
    );
    let mi_rec = run_mediainfo(&rf64_path, &["--Output=XML"]);
    assert!(
        mi_rec.contains("CRASH_RECOVERY"),
        "mediainfo after recovery:\n{mi_rec}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn external_validator_mediainfo_details_verifies_ixml_and_cue_chunks_directly() {
    let dir = temp_test_dir("ixml_direct");
    let path = dir.join("ixml_and_cue.wav");
    let wf = WavFormat::new(4, 48_000, SampleFormat::Pcm24).expect("fmt");
    let ixml = IxmlMetadata {
        project: "IXML_DIRECT_PROJ".to_owned(),
        scene: "88K".to_owned(),
        take: "09".to_owned(),
        tape: "S077".to_owned(),
        circled: true,
        tracks: default_tracks(4),
        ..IxmlMetadata::default()
    };
    let mut cfg = WriterConfig::new(wf, sample_bext(48_000, 4, SampleFormat::Pcm24), ixml);
    // Disable Sound Devices bext.Description so assertions verify the RIFF iXML chunk itself.
    cfg.populate_sound_devices_description = false;
    cfg.cues = Some(CueChunk::pre_roll_marker(1_200));

    let audio = make_sine(2_400, 4, 48_000.0);
    let mut w = BwfWriter::create(&path, cfg).expect("create");
    w.write_interleaved_f32(&audio).expect("write");
    w.finalize().expect("finalize");

    let details = run_mediainfo(&path, &["--Details=1"]);
    assert!(
        details.contains("Name:                                iXML"),
        "{details}"
    );
    assert!(
        details.contains("<PROJECT>IXML_DIRECT_PROJ</PROJECT>"),
        "{details}"
    );
    assert!(details.contains("<SCENE>88K</SCENE>"), "{details}");
    assert!(details.contains("<TAKE>09</TAKE>"), "{details}");
    assert!(details.contains("<TAPE>S077</TAPE>"), "{details}");
    assert!(details.contains("<CIRCLED>TRUE</CIRCLED>"), "{details}");
    assert!(details.contains("<NAME>Boom</NAME>"), "{details}");
    assert!(
        details.contains("cue"),
        "cue chunk must be parsed by mediainfo:\n{details}"
    );
    assert!(
        details.contains("REC START"),
        "cue label must be parsed by mediainfo:\n{details}"
    );

    let _ = fs::remove_dir_all(&dir);
}

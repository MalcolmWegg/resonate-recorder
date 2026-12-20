//! Hardening adversarial fuzz & truncation test suite for `rr-bwf` parsers
//! (BWF, RF64, BEXT, iXML). Ensures zero panics on truncated, corrupted, oversized,
//! or mutated binary inputs.

use std::io::Cursor;

use rr_bwf::{
    BextChunk, BwfReader, BwfWriter, IxmlMetadata, SampleFormat, WavFormat, WriterConfig,
};

fn build_valid_bwf_bytes(tag: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("rr-bwf-fuzz-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("seed.wav");
    let fmt = WavFormat::new(2, 48_000, SampleFormat::Pcm24).expect("fmt");
    let cfg = WriterConfig::new(fmt, BextChunk::default(), IxmlMetadata::default());
    let mut w = BwfWriter::create(&path, cfg).expect("create");
    w.write_interleaved_f32(&[0.1_f32; 512]).expect("write");
    w.finalize().expect("finalize");
    let bytes = std::fs::read(&path).expect("read");
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

#[test]
fn truncated_bwf_never_panics_at_any_prefix() {
    let valid = build_valid_bwf_bytes("trunc");
    let limit = valid.len().min(512);
    for len in 0..=limit {
        let slice = &valid[..len];

        let _ = BwfReader::from_reader(Cursor::new(slice));
    }
}

#[test]
fn mutated_and_oversized_chunk_headers_never_panic() {
    let valid = build_valid_bwf_bytes("mut");
    let mut state: u64 = 0x5EED_CAFE_1234_5678;
    let next_u64 = |s: &mut u64| -> u64 {
        *s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *s
    };

    for i in 0..400 {
        let mut buf = valid.clone();
        if i % 4 == 0 && buf.len() >= 12 {
            buf[0..4].copy_from_slice(b"RF64");
        }
        let flips = (next_u64(&mut state) % 12) + 1;
        for _ in 0..flips {
            let idx = (next_u64(&mut state) as usize) % buf.len();
            buf[idx] = (next_u64(&mut state) & 0xFF) as u8;
        }
        let _ = BwfReader::from_reader(Cursor::new(&buf));
    }

    let crafted: Vec<Vec<u8>> = vec![
        b"RIFF\xff\xff\xff\xffWAVEfmt \xff\xff\xff\xff".to_vec(),
        b"RF64\xff\xff\xff\xffWAVEds64\x04\x00\x00\x00\xff\xff\xff\xff".to_vec(),
        b"RIFF\x24\x00\x00\x00WAVEiXML\xff\xff\xff\x7f<BWFXML>".to_vec(),
        b"RIFF\x14\x00\x00\x00WAVEbext\x03\x00\x00\x00ABC".to_vec(),
        b"JUNK\x00\x00\x00\x00".to_vec(),
        Vec::new(),
    ];
    for buf in crafted {
        let _ = BwfReader::from_reader(Cursor::new(&buf));
    }
}

#[test]
fn malformed_ixml_payloads_never_panic() {
    let cases = [
        "",
        "<BWFXML>",
        "<BWFXML><SCENE>12A</SCENE><TAKE>invalid",
        "<<<>>><<<>>>",
        "<?xml version=\"1.0\"?><BWFXML><TRACK_LIST><TRACK><CHANNEL_INDEX>99999999999999</CHANNEL_INDEX></TRACK></TRACK_LIST></BWFXML>",
        "\0\0\x01\x02not-xml-at-all",
    ];
    for xml in cases {
        let _ = IxmlMetadata::from_xml(xml);
    }
}

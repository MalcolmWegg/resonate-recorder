//! Continuous Hardening: deterministic fuzzing & adversarial edge-case suite for every untrusted
//! network/serial parser in `rr-control` (OSC 1.0 + `#bundle`, RFC 6455 WebSocket + `WsClient`,
//! MIDI 1.0 / MMC, Shure TCP, Sennheiser EW-DX UDP, RS-232 serial).

use std::io::Cursor;

use rr_control::osc::{MAX_OSC_BUNDLE_DEPTH, MAX_OSC_BUNDLE_MESSAGES};
use rr_control::{
    decode_mmc_sysex, decode_osc_packet, encode_osc_message, parse_midi_bytes,
    parse_serial_command_line, read_ws_frame, EwDx, OscArg, OscMessage, Shure, WsClient,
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

fn wrap_osc_bundle(inner: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(20 + inner.len());
    out.extend_from_slice(b"#bundle\0");
    out.extend_from_slice(&[0u8; 8]); // timetag
    out.extend_from_slice(&(inner.len() as u32).to_be_bytes());
    out.extend_from_slice(&inner);
    out
}

#[test]
fn osc_bundle_nesting_bomb_and_message_flood_are_rejected_safely() {
    let leaf = encode_osc_message(&OscMessage::new("/resonate/rec", vec![OscArg::Int(1)]))
        .expect("encode leaf");

    // Within depth limit -> succeeds
    let mut ok_bundle = leaf.clone();
    for _ in 0..MAX_OSC_BUNDLE_DEPTH {
        ok_bundle = wrap_osc_bundle(ok_bundle);
    }
    let decoded = decode_osc_packet(&ok_bundle).expect("within max bundle depth");
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].address, "/resonate/rec");

    // Exceeding depth limit (500 levels deep -> previously stack-overflow risk) -> cleanly Err
    let mut deep_bomb = leaf.clone();
    for _ in 0..500 {
        deep_bomb = wrap_osc_bundle(deep_bomb);
    }
    assert!(
        decode_osc_packet(&deep_bomb).is_err(),
        "deeply nested #bundle must be rejected"
    );

    // Message-count flood (> MAX_OSC_BUNDLE_MESSAGES) -> cleanly Err
    let mut flood = Vec::new();
    flood.extend_from_slice(b"#bundle\0");
    flood.extend_from_slice(&[0u8; 8]);
    for _ in 0..(MAX_OSC_BUNDLE_MESSAGES + 10) {
        flood.extend_from_slice(&(leaf.len() as u32).to_be_bytes());
        flood.extend_from_slice(&leaf);
    }
    assert!(
        decode_osc_packet(&flood).is_err(),
        "message flood bundle must be rejected"
    );

    // Huge u32::MAX element length -> cleanly Err without overflow
    let mut overflow = Vec::new();
    overflow.extend_from_slice(b"#bundle\0");
    overflow.extend_from_slice(&[0u8; 8]);
    overflow.extend_from_slice(&u32::MAX.to_be_bytes());
    overflow.extend_from_slice(b"junk");
    assert!(decode_osc_packet(&overflow).is_err());
}

fn open_ws_client(host: &str) -> WsClient {
    let mut c = WsClient::new(host);
    let mut wire = Vec::new();
    c.greet(&mut wire).expect("ws greet");
    let req = String::from_utf8(wire).expect("utf8 req");
    let key = req
        .lines()
        .find_map(|l| l.strip_prefix("Sec-WebSocket-Key: "))
        .expect("ws key")
        .trim();
    let accept = rr_control::compute_ws_accept_key(key);
    let handshake =
        format!("HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
    assert!(c.take(handshake.as_bytes()).expect("handshake").is_empty());
    c
}

#[test]
fn ws_client_rejects_fragmented_and_oversized_control_frames_per_rfc6455() {
    let mut c = open_ws_client("127.0.0.1:8080");

    // Start a fragmented text frame (FIN=0, opcode=1, payload="hi")
    assert!(c
        .take(&[0x01, 2, b'h', b'i'])
        .expect("frag start")
        .is_empty());

    // Fragmented Ping (FIN=0, opcode=0x9) MUST be rejected per RFC 6455 §5.5
    let err = c.take(&[0x09, 1, b'x']);
    assert!(err.is_err(), "fragmented control frame must be rejected");

    // Oversized Ping (> 125 bytes payload, 126 extended len = 126) MUST be rejected
    let mut c2 = open_ws_client("127.0.0.1:8080");
    let mut big_ping = vec![0x89, 126, 0, 126];
    big_ping.extend(std::iter::repeat_n(b'a', 126));
    assert!(
        c2.take(&big_ping).is_err(),
        "control frame > 125 bytes must be rejected"
    );

    // read_ws_frame rejects 64-bit length overflow cleanly
    let huge = [0x82u8, 127, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
    assert!(read_ws_frame(&mut Cursor::new(&huge)).is_err());
}

#[test]
fn fuzz_all_rr_control_parsers_never_panic() {
    let mut rng = SplitMix64(0xC0DE_CAFE_2026_1229);
    let mut shure = Shure::default();
    let mut ewdx = EwDx::default();

    for iter in 0..1000 {
        let len = (rng.next_u64() as usize) % 256;
        let mut buf = vec![0u8; len];
        rng.fill_bytes(&mut buf);

        // OSC parser (both raw and forced #bundle prefix)
        let _ = decode_osc_packet(&buf);
        if iter % 4 == 0 && len >= 8 {
            buf[..8].copy_from_slice(b"#bundle\0");
            let _ = decode_osc_packet(&buf);
        }

        // WebSocket frame parser
        let _ = read_ws_frame(&mut Cursor::new(&buf));

        // MIDI 1.0 + MMC SysEx parser
        let _ = parse_midi_bytes(&buf);
        let _ = decode_mmc_sysex(&buf);

        // Wireless radio parsers (Shure TCP stream + Sennheiser EW-DX UDP JSON)
        let _ = shure.take(&buf);
        let _ = ewdx.take(&buf);

        // RS-232 serial command line parser
        let line = String::from_utf8_lossy(&buf);
        let _ = parse_serial_command_line(&line);
    }

    // Round-trip property check for random valid OSC messages
    for i in 0..200 {
        let val_i = (rng.next_u64() as i32).wrapping_add(i);
        let val_f = ((rng.next_u64() % 10_000) as f32) * 0.01 - 50.0;
        let msg = OscMessage::new(
            format!("/resonate/fuzz/{i}"),
            vec![
                OscArg::Int(val_i),
                OscArg::Float(val_f),
                OscArg::String(format!("scene_{i}")),
                OscArg::Bool(i % 2 == 0),
            ],
        );
        let wire = encode_osc_message(&msg).expect("encode");
        assert_eq!(wire.len() % 4, 0, "OSC wire bytes must be 4-byte aligned");
        let back = decode_osc_packet(&wire).expect("decode");
        assert_eq!(back, vec![msg]);
    }
}

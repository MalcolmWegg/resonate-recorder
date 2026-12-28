//! Pure-Rust RFC 6455 WebSocket handshake (SHA-1 + Base64) and binary/text frame codec.

use std::io::{Read, Write};

use crate::error::{ControlError, Result};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// Maximum allowed incoming WebSocket frame payload (`1 MiB`).
pub const MAX_WS_PAYLOAD_BYTES: usize = 1024 * 1024;

/// Decoded WebSocket control or data frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsFrame {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close,
}

/// Compute the RFC 6455 `Sec-WebSocket-Accept` header value from `Sec-WebSocket-Key`.
pub fn compute_ws_accept_key(client_key: &str) -> String {
    let mut input = String::with_capacity(client_key.len() + WS_GUID.len());
    input.push_str(client_key.trim());
    input.push_str(WS_GUID);
    let digest = sha1_digest(input.as_bytes());
    base64_encode(&digest)
}

/// Read a single WebSocket frame (handles masked client frames and unmasked server frames).
pub fn read_ws_frame<R: Read>(reader: &mut R) -> Result<WsFrame> {
    let part = read_ws_part(reader)?;
    whole_ws_frame(part.opcode, part.payload)
}

/// A frame as it comes. A long message can be cut into several.
pub(crate) struct WsPart {
    pub last: bool,
    /// 0 = it belongs to the one before.
    pub opcode: u8,
    pub payload: Vec<u8>,
}

pub(crate) fn read_ws_part<R: Read>(reader: &mut R) -> Result<WsPart> {
    let mut header = [0u8; 2];
    reader.read_exact(&mut header)?;
    let opcode = header[0] & 0x0F;
    let masked = (header[1] & 0x80) != 0;
    let len_code = header[1] & 0x7F;

    let payload_len: usize = match len_code {
        0..=125 => usize::from(len_code),
        126 => {
            let mut ext = [0u8; 2];
            reader.read_exact(&mut ext)?;
            usize::from(u16::from_be_bytes(ext))
        }
        127 => {
            let mut ext = [0u8; 8];
            reader.read_exact(&mut ext)?;
            let raw = u64::from_be_bytes(ext);
            usize::try_from(raw)
                .map_err(|_| ControlError::Protocol("WebSocket frame length overflow".into()))?
        }
        _ => unreachable!(),
    };

    if payload_len > MAX_WS_PAYLOAD_BYTES {
        return Err(ControlError::Protocol(format!(
            "WebSocket payload {payload_len} exceeds limit {MAX_WS_PAYLOAD_BYTES}"
        )));
    }

    let mask_key = if masked {
        let mut m = [0u8; 4];
        reader.read_exact(&mut m)?;
        Some(m)
    } else {
        None
    };

    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload)?;
    }
    if let Some(mask) = mask_key {
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i % 4];
        }
    }

    Ok(WsPart {
        last: (header[0] & 0x80) != 0,
        opcode,
        payload,
    })
}

pub(crate) fn whole_ws_frame(opcode: u8, payload: Vec<u8>) -> Result<WsFrame> {
    match opcode {
        0x1 => {
            let text = String::from_utf8(payload)
                .map_err(|e| ControlError::Protocol(format!("invalid UTF-8 WS text: {e}")))?;
            Ok(WsFrame::Text(text))
        }
        0x2 => Ok(WsFrame::Binary(payload)),
        0x8 => Ok(WsFrame::Close),
        0x9 => Ok(WsFrame::Ping(payload)),
        0xA => Ok(WsFrame::Pong(payload)),
        other => Err(ControlError::Protocol(format!(
            "unsupported WebSocket opcode 0x{other:02X}"
        ))),
    }
}

/// Encode an unmasked server-to-client WebSocket frame into a reusable byte buffer
/// (enables single-allocation fan-out across multiple WebSocket clients).
pub fn encode_ws_server_frame_bytes(frame: &WsFrame) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    let _ = write_ws_frame_inner(&mut buf, frame, None);
    buf
}

/// Write an unmasked server-to-client WebSocket frame.
pub fn write_ws_server_frame<W: Write>(writer: &mut W, frame: &WsFrame) -> Result<()> {
    write_ws_frame_inner(writer, frame, None)
}

/// Write a masked client-to-server WebSocket frame (RFC 6455 §5.1).
pub fn write_ws_client_frame<W: Write>(
    writer: &mut W,
    frame: &WsFrame,
    mask_key: [u8; 4],
) -> Result<()> {
    write_ws_frame_inner(writer, frame, Some(mask_key))
}

fn write_ws_frame_inner<W: Write>(
    writer: &mut W,
    frame: &WsFrame,
    mask_key: Option<[u8; 4]>,
) -> Result<()> {
    let (opcode, data): (u8, &[u8]) = match frame {
        WsFrame::Text(s) => (0x1, s.as_bytes()),
        WsFrame::Binary(b) => (0x2, b.as_slice()),
        WsFrame::Close => (0x8, &[]),
        WsFrame::Ping(b) => (0x9, b.as_slice()),
        WsFrame::Pong(b) => (0xA, b.as_slice()),
    };

    let mask_bit: u8 = if mask_key.is_some() { 0x80 } else { 0x00 };
    let mut head = Vec::with_capacity(14);
    head.push(0x80 | opcode); // FIN=1

    let len = data.len();
    if len <= 125 {
        head.push(mask_bit | (len as u8));
    } else if len <= 65_535 {
        head.push(mask_bit | 126);
        head.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        head.push(mask_bit | 127);
        head.extend_from_slice(&(len as u64).to_be_bytes());
    }

    if let Some(mask) = mask_key {
        head.extend_from_slice(&mask);
        writer.write_all(&head)?;
        let mut masked = data.to_vec();
        for (i, b) in masked.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
        writer.write_all(&masked)?;
    } else {
        writer.write_all(&head)?;
        writer.write_all(data)?;
    }
    writer.flush()?;
    Ok(())
}

/// FIPS 180-4 SHA-1 used exclusively for RFC 6455 `Sec-WebSocket-Accept` handshake.
fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in msg.as_chunks::<64>().0 {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC_u32),
                _ => (b ^ c ^ d, 0xCA62_C1D6_u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

//! The calling side of a WebSocket (RFC 6455), for bytes that come in pieces.

use std::io::{ErrorKind, Write};

use uuid::Uuid;

use crate::error::{ControlError, Result};
use crate::ws::{
    base64_encode, compute_ws_accept_key, read_ws_part, whole_ws_frame, write_ws_client_frame,
    WsFrame, MAX_WS_PAYLOAD_BYTES,
};

/// An answer to the greeting is never longer than this.
const MAX_GREETING: usize = 16 * 1024;
const END: &[u8] = b"\r\n\r\n";

pub struct WsClient {
    host: String,
    key: String,
    open: bool,
    /// Bytes of a frame that is not complete yet.
    rest: Vec<u8>,
    /// The beginning of a message that is cut into several frames, and what kind it is.
    begun: Option<(u8, Vec<u8>)>,
}

impl WsClient {
    pub fn new(host: &str) -> Self {
        Self {
            host: host.to_owned(),
            key: base64_encode(Uuid::new_v4().as_bytes()),
            open: false,
            rest: Vec::new(),
            begun: None,
        }
    }

    pub fn greet(&self, wire: &mut impl Write) -> Result<()> {
        let greeting = format!(
            "GET / HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            self.host, self.key
        );
        Ok(wire.write_all(greeting.as_bytes())?)
    }

    /// Has the other side agreed?
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn send(&self, wire: &mut impl Write, frame: &WsFrame) -> Result<()> {
        let [a, b, c, d, ..] = Uuid::new_v4().into_bytes();
        write_ws_client_frame(wire, frame, [a, b, c, d])
    }

    /// Give it what came in; it returns the frames that are complete.
    pub fn take(&mut self, bytes: &[u8]) -> Result<Vec<WsFrame>> {
        self.rest.extend_from_slice(bytes);
        if !self.open {
            let end = self.rest.windows(END.len()).position(|w| w == END);
            let Some(end) = end else {
                if self.rest.len() > MAX_GREETING {
                    return Err(ControlError::Protocol("no WebSocket answers there".into()));
                }
                return Ok(Vec::new());
            };
            self.agreed(&String::from_utf8_lossy(&self.rest[..end]))?;
            self.open = true;
            self.rest.drain(..end + END.len());
        }
        let mut frames = Vec::new();
        let rest = std::mem::take(&mut self.rest);
        let mut left = rest.as_slice();
        loop {
            let before = left;
            match read_ws_part(&mut left) {
                Ok(part) => frames.extend(self.whole(part.last, part.opcode, part.payload)?),
                Err(ControlError::Io(e)) if e.kind() == ErrorKind::UnexpectedEof => {
                    if before.len() > MAX_WS_PAYLOAD_BYTES + 16 {
                        return Err(ControlError::Protocol(
                            "incomplete WebSocket frame exceeds maximum payload size".into(),
                        ));
                    }
                    self.rest = before.to_vec();
                    return Ok(frames);
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Mixing Station cuts messages of more than 64 KB. A ping may come between the pieces.
    fn whole(&mut self, last: bool, opcode: u8, payload: Vec<u8>) -> Result<Option<WsFrame>> {
        // RFC 6455 §5.5: control frames (opcodes 0x8..=0xF) MUST NOT be fragmented and <= 125 B.
        if opcode >= 8 {
            if !last || payload.len() > 125 {
                return Err(ControlError::Protocol(
                    "fragmented or oversized WebSocket control frame".into(),
                ));
            }
            return whole_ws_frame(opcode, payload).map(Some);
        }
        let (kind, all) = match (opcode, self.begun.take()) {
            (0, None) => {
                return Err(ControlError::Protocol("the end of nothing came".into()));
            }
            (0, Some((kind, mut all))) => {
                if all.len().saturating_add(payload.len()) > MAX_WS_PAYLOAD_BYTES {
                    return Err(ControlError::Protocol("a message without end".into()));
                }
                all.extend(payload);
                (kind, all)
            }
            (_, Some(_)) => {
                return Err(ControlError::Protocol(
                    "new data frame started before fragmented message ended".into(),
                ));
            }
            (_, None) => (opcode, payload),
        };
        if last {
            return whole_ws_frame(kind, all).map(Some);
        }
        self.begun = Some((kind, all));
        Ok(None)
    }

    fn agreed(&self, answer: &str) -> Result<()> {
        let mut lines = answer.lines();
        let first = lines.next().unwrap_or_default();
        if first.split_whitespace().nth(1) != Some("101") {
            return Err(ControlError::Protocol(format!(
                "no WebSocket answers there ({first})"
            )));
        }
        let wanted = compute_ws_accept_key(&self.key);
        let accepted = lines
            .filter_map(|l| l.split_once(':'))
            .any(|(name, value)| {
                name.eq_ignore_ascii_case("sec-websocket-accept") && value.trim() == wanted
            });
        accepted
            .then_some(())
            .ok_or_else(|| ControlError::Protocol("the WebSocket answer does not fit".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ws::write_ws_server_frame;

    #[test]
    fn pieces_of_any_size_make_the_same_frames() {
        for size in [1, 2, 7, 1000] {
            let mut c = WsClient::new("x");
            let mut sent = format!(
                "HTTP/1.1 101 Switching Protocols\r\nsec-websocket-accept: {}\r\n\r\n",
                compute_ws_accept_key(&c.key)
            )
            .into_bytes();
            let frames = [
                WsFrame::Text("a".repeat(300)),
                WsFrame::Ping(vec![1]),
                WsFrame::Text("ö".into()),
            ];
            for f in &frames {
                write_ws_server_frame(&mut sent, f).expect("into memory");
            }
            let mut got = Vec::new();
            for piece in sent.chunks(size) {
                got.extend(c.take(piece).expect("frames"));
            }
            assert_eq!(got, frames);
        }
    }

    #[test]
    fn a_message_in_several_frames_is_one() {
        let mut c = WsClient::new("x");
        c.open = true;
        let mut got = c.take(&[0x01, 2, b'a', b'b', 0x89, 0]).expect("begun");
        got.extend(
            c.take(&[0x00, 1, b'c', 0x80, 1, b'd', 0x81, 1, b'e'])
                .expect("ended"),
        );
        let text = |t: &str| WsFrame::Text(t.into());
        assert_eq!(got, [WsFrame::Ping(Vec::new()), text("abcd"), text("e")]);
        assert!(c.take(&[0x80, 1, b'f']).is_err(), "the end of nothing");
    }

    #[test]
    fn a_web_page_or_a_wrong_key_is_refused() {
        for answer in [
            "HTTP/1.1 200 OK\r\n\r\n<html>",
            "HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Accept: abc\r\n\r\n",
        ] {
            assert!(WsClient::new("x").take(answer.as_bytes()).is_err());
        }
    }
}

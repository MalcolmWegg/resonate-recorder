//! Pure-Rust OSC 1.0 codec, UDP server (`/resonate/*`), and live status broadcaster
//! (`SPEC.md` §2.2.6, `RELIABILITY_AND_DPC.md` §7 localhost-only default).

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{SendTimeoutError, Sender};

use crate::auth::{BindMode, DEFAULT_OSC_PORT};
use crate::command::{ControlEvent, ControlSource, ControlStatus};
use crate::error::{ControlError, Result};

mod addresses;

pub use addresses::{build_status_osc_messages, osc_message_to_action};

/// Supported OSC 1.0 argument types.
#[derive(Debug, Clone, PartialEq)]
pub enum OscArg {
    Int(i32),
    Float(f32),
    String(String),
    Bool(bool),
}

impl OscArg {
    pub fn as_bool(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Int(i) => *i != 0,
            Self::Float(f) => *f > 0.5,
            Self::String(s) => s == "1" || s.eq_ignore_ascii_case("true"),
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match self {
            Self::Float(f) => Some(*f),
            Self::Int(i) => Some(*i as f32),
            Self::String(s) => s.parse().ok(),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// Decoded OSC 1.0 message (`address` + typed arguments).
#[derive(Debug, Clone, PartialEq)]
pub struct OscMessage {
    pub address: String,
    pub args: Vec<OscArg>,
}

impl OscMessage {
    pub fn new(address: impl Into<String>, args: Vec<OscArg>) -> Self {
        Self {
            address: address.into(),
            args,
        }
    }
}

/// Encode an `OscMessage` into 4-byte-aligned OSC 1.0 wire bytes.
pub fn encode_osc_message(msg: &OscMessage) -> Result<Vec<u8>> {
    if !msg.address.starts_with('/') {
        return Err(ControlError::Protocol(format!(
            "OSC address must start with '/': {}",
            msg.address
        )));
    }
    let mut out = Vec::with_capacity(64);
    push_osc_string(&mut out, &msg.address);

    let mut tags = String::with_capacity(1 + msg.args.len());
    tags.push(',');
    for arg in &msg.args {
        match arg {
            OscArg::Int(_) => tags.push('i'),
            OscArg::Float(_) => tags.push('f'),
            OscArg::String(_) => tags.push('s'),
            OscArg::Bool(true) => tags.push('T'),
            OscArg::Bool(false) => tags.push('F'),
        }
    }
    push_osc_string(&mut out, &tags);

    for arg in &msg.args {
        match arg {
            OscArg::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
            OscArg::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
            OscArg::String(s) => push_osc_string(&mut out, s),
            OscArg::Bool(_) => {}
        }
    }
    Ok(out)
}

/// Maximum allowed `#bundle` nesting depth (prevents stack-overflow DoS on crafted UDP packets).
pub const MAX_OSC_BUNDLE_DEPTH: usize = 16;
/// Maximum total OSC messages decoded from a single UDP packet.
pub const MAX_OSC_BUNDLE_MESSAGES: usize = 256;

/// Decode an OSC 1.0 packet (either a single message or `#bundle`) into messages.
pub fn decode_osc_packet(bytes: &[u8]) -> Result<Vec<OscMessage>> {
    let mut out = Vec::new();
    decode_osc_packet_depth(bytes, 0, &mut out)?;
    Ok(out)
}

fn decode_osc_packet_depth(bytes: &[u8], depth: usize, out: &mut Vec<OscMessage>) -> Result<()> {
    if depth > MAX_OSC_BUNDLE_DEPTH {
        return Err(ControlError::Protocol(
            "OSC bundle nesting depth limit exceeded".into(),
        ));
    }
    if bytes.starts_with(b"#bundle\0") {
        if bytes.len() < 16 {
            return Err(ControlError::Protocol("truncated OSC bundle header".into()));
        }
        let mut pos = 16usize;
        while pos + 4 <= bytes.len() {
            let elem_len =
                u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
                    as usize;
            pos += 4;
            let Some(end) = pos.checked_add(elem_len) else {
                return Err(ControlError::Protocol(
                    "OSC bundle element length overflow".into(),
                ));
            };
            if elem_len == 0 || end > bytes.len() {
                return Err(ControlError::Protocol(
                    "invalid OSC bundle element length".into(),
                ));
            }
            decode_osc_packet_depth(&bytes[pos..end], depth + 1, out)?;
            pos = end;
        }
        return Ok(());
    }
    if out.len() >= MAX_OSC_BUNDLE_MESSAGES {
        return Err(ControlError::Protocol(
            "OSC bundle message limit exceeded".into(),
        ));
    }

    let (address, mut pos) = read_osc_string(bytes, 0)?;
    if !address.starts_with('/') {
        return Err(ControlError::Protocol(format!(
            "invalid OSC address: {address}"
        )));
    }
    if pos >= bytes.len() {
        out.push(OscMessage::new(address, Vec::new()));
        return Ok(());
    }
    let (tags, next_pos) = read_osc_string(bytes, pos)?;
    pos = next_pos;
    if !tags.starts_with(',') {
        return Err(ControlError::Protocol(
            "OSC type tag must start with ','".into(),
        ));
    }

    let mut args = Vec::with_capacity(tags.len().saturating_sub(1));
    for tag in tags.chars().skip(1) {
        match tag {
            'i' => {
                if pos + 4 > bytes.len() {
                    return Err(ControlError::Protocol("truncated OSC int32".into()));
                }
                let v = i32::from_be_bytes([
                    bytes[pos],
                    bytes[pos + 1],
                    bytes[pos + 2],
                    bytes[pos + 3],
                ]);
                pos += 4;
                args.push(OscArg::Int(v));
            }
            'f' => {
                if pos + 4 > bytes.len() {
                    return Err(ControlError::Protocol("truncated OSC float32".into()));
                }
                let v = f32::from_be_bytes([
                    bytes[pos],
                    bytes[pos + 1],
                    bytes[pos + 2],
                    bytes[pos + 3],
                ]);
                pos += 4;
                args.push(OscArg::Float(v));
            }
            's' => {
                let (s, next) = read_osc_string(bytes, pos)?;
                pos = next;
                args.push(OscArg::String(s));
            }
            'T' => args.push(OscArg::Bool(true)),
            'F' => args.push(OscArg::Bool(false)),
            other => {
                return Err(ControlError::Protocol(format!(
                    "unsupported OSC type tag '{other}'"
                )));
            }
        }
    }
    out.push(OscMessage::new(address, args));
    Ok(())
}

/// Wait for room, but not when the server is to stop: the one who stops it may be the one who
/// makes the room.
fn hand_over(to: &Sender<ControlEvent>, mut event: ControlEvent, stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        match to.send_timeout(event, Duration::from_millis(25)) {
            Err(SendTimeoutError::Timeout(back)) => event = back,
            _ => return,
        }
    }
}

/// Dedicated UDP OSC control server (`127.0.0.1` by default).
pub struct OscControlServer {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl OscControlServer {
    pub fn start(bind_mode: BindMode, port: u16, action_tx: Sender<ControlEvent>) -> Result<Self> {
        let addr = SocketAddr::new(bind_mode.bind_ip(), port);
        let socket = UdpSocket::bind(addr)?;
        socket.set_read_timeout(Some(Duration::from_millis(25)))?;
        let local_addr = socket.local_addr()?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("rr-osc-server".to_owned())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                while !stop_flag.load(Ordering::SeqCst) {
                    match socket.recv_from(&mut buf) {
                        Ok((len, _)) => {
                            if let Ok(msgs) = decode_osc_packet(&buf[..len]) {
                                for msg in msgs {
                                    if let Some(action) = osc_message_to_action(&msg) {
                                        let event = ControlEvent::now(ControlSource::Osc, action);
                                        hand_over(&action_tx, event, &stop_flag);
                                    }
                                }
                            }
                        }
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                || e.kind() == std::io::ErrorKind::TimedOut => {}
                        Err(_) => thread::sleep(Duration::from_millis(10)),
                    }
                }
            })?;

        Ok(Self {
            local_addr,
            stop,
            worker: Some(worker),
        })
    }

    pub fn default_port() -> u16 {
        DEFAULT_OSC_PORT
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for OscControlServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Lightweight UDP OSC client for broadcasting live status & console messages.
pub struct OscClient {
    socket: UdpSocket,
    target: SocketAddr,
}

impl OscClient {
    pub fn new(target: SocketAddr) -> Result<Self> {
        // From the loopback address nothing gets out of the computer.
        let from = if target.ip().is_loopback() {
            "127.0.0.1:0"
        } else {
            "0.0.0.0:0"
        };
        let socket = UdpSocket::bind(from)?;
        Ok(Self { socket, target })
    }

    pub fn send_message(&self, msg: &OscMessage) -> Result<usize> {
        let bytes = encode_osc_message(msg)?;
        Ok(self.socket.send_to(&bytes, self.target)?)
    }

    pub fn send_status(&self, status: &ControlStatus) -> Result<usize> {
        let mut count = 0usize;
        for msg in build_status_osc_messages(status) {
            self.send_message(&msg)?;
            count += 1;
        }
        Ok(count)
    }
}

fn push_osc_string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn read_osc_string(bytes: &[u8], start: usize) -> Result<(String, usize)> {
    let slice = bytes
        .get(start..)
        .ok_or_else(|| ControlError::Protocol("OSC offset out of bounds".into()))?;
    let nul = slice
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| ControlError::Protocol("unterminated OSC string".into()))?;
    let s = std::str::from_utf8(&slice[..nul])
        .map_err(|e| ControlError::Protocol(format!("invalid UTF-8 OSC string: {e}")))?
        .to_owned();
    let padded = ((nul + 1) + 3) & !3;
    Ok((s, start + padded))
}

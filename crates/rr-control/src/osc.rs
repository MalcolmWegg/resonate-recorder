//! Pure-Rust OSC 1.0 codec, UDP server (`/resonate/*`), and live status broadcaster
//! (`SPEC.md` §2.2.6, `RELIABILITY_AND_DPC.md` §7 localhost-only default).

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::Sender;

use crate::auth::{BindMode, DEFAULT_OSC_PORT};
use crate::command::{ControlAction, ControlEvent, ControlSource, ControlStatus, MetadataPatch};
use crate::error::{ControlError, Result};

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

/// Decode an OSC 1.0 packet (either a single message or `#bundle`) into messages.
pub fn decode_osc_packet(bytes: &[u8]) -> Result<Vec<OscMessage>> {
    if bytes.starts_with(b"#bundle\0") {
        if bytes.len() < 16 {
            return Err(ControlError::Protocol("truncated OSC bundle header".into()));
        }
        let mut pos = 16usize;
        let mut out = Vec::new();
        while pos + 4 <= bytes.len() {
            let elem_len =
                u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
                    as usize;
            pos += 4;
            if elem_len == 0 || pos + elem_len > bytes.len() {
                return Err(ControlError::Protocol(
                    "invalid OSC bundle element length".into(),
                ));
            }
            out.extend(decode_osc_packet(&bytes[pos..pos + elem_len])?);
            pos += elem_len;
        }
        return Ok(out);
    }

    let (address, mut pos) = read_osc_string(bytes, 0)?;
    if !address.starts_with('/') {
        return Err(ControlError::Protocol(format!(
            "invalid OSC address: {address}"
        )));
    }
    if pos >= bytes.len() {
        return Ok(vec![OscMessage::new(address, Vec::new())]);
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
    Ok(vec![OscMessage::new(address, args)])
}

/// Translate a standard `/resonate/*` OSC message into a `ControlAction`.
pub fn osc_message_to_action(msg: &OscMessage) -> Option<ControlAction> {
    let arg0 = msg.args.first();
    match msg.address.as_str() {
        "/resonate/record" => Some(ControlAction::Record),
        "/resonate/stop" => Some(ControlAction::Stop),
        "/resonate/circle" => Some(ControlAction::MarkCircle),
        "/resonate/false_take" | "/resonate/false-take" => Some(ControlAction::MarkFalseTake),
        "/resonate/wild_track" | "/resonate/wild-track" => Some(ControlAction::MarkWildTrack),
        "/resonate/tone" => Some(ControlAction::ToggleTone),
        "/resonate/slate" => Some(match arg0 {
            Some(a) => ControlAction::SlatePtt {
                active: a.as_bool(),
            },
            None => ControlAction::SlateLatchToggle,
        }),
        "/resonate/pl" | "/resonate/private_line" => Some(match arg0 {
            Some(a) => ControlAction::PrivateLinePtt {
                active: a.as_bool(),
            },
            None => ControlAction::PrivateLineLatchToggle,
        }),
        "/resonate/scene" => arg0?.as_str().map(|s| {
            ControlAction::UpdateMetadata(MetadataPatch {
                scene: Some(s.to_owned()),
                ..MetadataPatch::default()
            })
        }),
        "/resonate/take" => {
            let take_num = match arg0? {
                OscArg::Int(v) if *v > 0 => *v as u32,
                OscArg::Float(f) if *f >= 1.0 => f.round() as u32,
                OscArg::String(s) => s.trim_start_matches('T').parse::<u32>().ok()?,
                _ => return None,
            };
            Some(ControlAction::UpdateMetadata(MetadataPatch {
                take: Some(take_num),
                ..MetadataPatch::default()
            }))
        }
        "/resonate/roll" => arg0?.as_str().map(|s| {
            ControlAction::UpdateMetadata(MetadataPatch {
                roll: Some(s.to_owned()),
                ..MetadataPatch::default()
            })
        }),
        "/resonate/notes" => arg0?.as_str().map(|s| {
            ControlAction::UpdateMetadata(MetadataPatch {
                notes: Some(s.to_owned()),
                ..MetadataPatch::default()
            })
        }),
        other => parse_track_osc(other, arg0),
    }
}

fn parse_track_osc(address: &str, arg0: Option<&OscArg>) -> Option<ControlAction> {
    let rest = address.strip_prefix("/resonate/track/")?;
    let (idx_str, cmd) = rest.split_once('/')?;
    let track_1based: usize = idx_str.parse().ok()?;
    let track = track_1based.checked_sub(1)?;
    match cmd {
        "arm" => Some(ControlAction::SetTrackArm {
            track,
            armed: arg0.is_none_or(OscArg::as_bool),
        }),
        "solo" => Some(ControlAction::SetTrackSolo {
            track,
            solo: arg0.is_none_or(OscArg::as_bool),
        }),
        "mute" => Some(ControlAction::SetTrackMute {
            track,
            mute: arg0.is_none_or(OscArg::as_bool),
        }),
        "gain" => Some(ControlAction::SetTrackGain {
            track,
            gain_db: arg0?.as_f32()?,
        }),
        "name" => Some(ControlAction::SetTrackName {
            track,
            name: arg0?.as_str()?.to_owned(),
        }),
        _ => None,
    }
}

/// Build outbound `/resonate/status/*` and `/resonate/meter/*` OSC messages for clients.
pub fn build_status_osc_messages(status: &ControlStatus) -> Vec<OscMessage> {
    let mut msgs = vec![
        OscMessage::new(
            "/resonate/status/tc",
            vec![OscArg::String(status.timecode.clone())],
        ),
        OscMessage::new(
            "/resonate/status/state",
            vec![OscArg::String(status.transport_state.clone())],
        ),
        OscMessage::new(
            "/resonate/status/recording",
            vec![OscArg::Int(i32::from(status.recording))],
        ),
        OscMessage::new(
            "/resonate/status/scene",
            vec![OscArg::String(status.scene.clone())],
        ),
        OscMessage::new(
            "/resonate/status/take",
            vec![OscArg::Int(status.take as i32)],
        ),
    ];
    for (idx, &peak) in status.meter_peaks_dbfs.iter().enumerate() {
        msgs.push(OscMessage::new(
            format!("/resonate/meter/{}", idx + 1),
            vec![OscArg::Float(peak)],
        ));
    }
    msgs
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
                                        let _ = action_tx
                                            .send(ControlEvent::now(ControlSource::Osc, action));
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
        let socket = UdpSocket::bind("127.0.0.1:0")?;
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

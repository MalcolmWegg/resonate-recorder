//! Boom Op & Script Supervisor LAN Sides Sync (`SIDES_INTEGRATION.md` §2, Q51/Q52).
//!
//! Streams the active Scene, Lav-track-colored dialogue blocks (including Q51 Dual Dialogue),
//! live auto-follow cursor + `NEXT SPEAKER` hint, and Q52 Pinned Script Sound Cues over
//! `GET /api/sides`, `POST /api/sides/cues`, and `/ws` broadcasts.

use std::io::Write;
use std::net::TcpStream;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::http_api::SharedHttpState;
use crate::ws::{encode_ws_server_frame_bytes, WsFrame};

/// Single screenplay line or Q51 dual-dialogue block serialized for LAN companions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionSidesLine {
    pub id: String,
    /// `"action"`, `"dialogue"`, or `"dual_dialogue"`.
    pub kind: String,
    pub character: Option<String>,
    pub channel_pill: Option<String>,
    pub color_hex: Option<String>,
    #[serde(default)]
    pub parenthetical: Option<String>,
    pub text: String,
    pub secondary_character: Option<String>,
    pub secondary_channel_pill: Option<String>,
    pub secondary_color_hex: Option<String>,
    #[serde(default)]
    pub secondary_parenthetical: Option<String>,
    pub secondary_text: Option<String>,
    #[serde(default)]
    pub revised: bool,
}

/// Q52 Pinned Sound / Boom Cue synced bidirectionally between Mixer cart and Boom Op iPad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionPinnedCue {
    pub id: String,
    pub scene_number: String,
    pub element_id: String,
    pub text: String,
    pub color: String,
    pub author: String,
}

/// Live Sides snapshot broadcast to Boom Op & Script Supervisor companions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CompanionSidesSync {
    pub scene_number: String,
    pub heading: String,
    pub revision_color: String,
    pub active_element_id: Option<String>,
    pub next_speaker_label: Option<String>,
    pub lines: Vec<CompanionSidesLine>,
    pub cues: Vec<CompanionPinnedCue>,
}

/// Payload accepted by `POST /api/sides/cues`.
#[derive(Debug, Clone, Deserialize)]
pub struct PinCueRequest {
    pub scene_number: String,
    pub element_id: String,
    pub text: String,
    #[serde(default = "default_cue_color")]
    pub color: String,
    #[serde(default = "default_cue_author")]
    pub author: String,
}

fn default_cue_color() -> String {
    "#FFB000".to_owned()
}

fn default_cue_author() -> String {
    "Boom Op".to_owned()
}

const MAX_CUE_CHARS: usize = 200;
const MAX_AUTHOR_CHARS: usize = 32;

/// `true` for `#RGB` / `#RRGGBB` only.
pub fn is_hex_color(c: &str) -> bool {
    let Some(hex) = c.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn clip(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

/// Envelope pushed over `/ws` when Sides state or pinned cues change.
#[derive(Debug, Serialize)]
struct SidesWsEnvelope<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    sides: &'a CompanionSidesSync,
}

/// Broadcast a pre-encoded `sides_sync` frame to all connected WebSocket clients.
pub(crate) fn broadcast_sides_sync(
    shared: &SharedHttpState,
    sides: &CompanionSidesSync,
) -> Result<usize> {
    let json = serde_json::to_string(&SidesWsEnvelope {
        kind: "sides_sync",
        sides,
    })?;
    let encoded = encode_ws_server_frame_bytes(&WsFrame::Text(json));
    let mut delivered = 0usize;
    if let Ok(mut clients) = shared.ws_clients.lock() {
        clients.retain_mut(|stream| {
            if stream.write_all(&encoded).is_ok() && stream.flush().is_ok() {
                delivered += 1;
                true
            } else {
                let _ = stream.shutdown(std::net::Shutdown::Both);
                false
            }
        });
    }
    Ok(delivered)
}

/// Handle `GET /api/sides` (read-only authorized Boom Op / Script Sup / Mixer).
pub(crate) fn handle_get_sides(
    bearer: Option<&str>,
    is_loopback: bool,
    stream: &mut TcpStream,
    shared: &SharedHttpState,
) {
    let allowed = shared
        .auth
        .lock()
        .is_ok_and(|mut a| a.authorize_request(is_loopback, bearer, false).is_ok());
    if !allowed {
        let _ = write_json(stream, 403, r#"{"error":"forbidden"}"#);
        return;
    }
    let json = shared
        .sides
        .lock()
        .ok()
        .and_then(|s| serde_json::to_string(&*s).ok())
        .unwrap_or_else(|| "{}".to_owned());
    let _ = write_json(stream, 200, &json);
}

/// Handle `POST /api/sides/cues` (pin a Q52 Boom/Sound cue and sync live to all companions).
pub(crate) fn handle_post_sides_cue(
    body: &[u8],
    bearer: Option<&str>,
    is_loopback: bool,
    stream: &mut TcpStream,
    shared: &SharedHttpState,
) {
    // Allow read-only Boom Op companions (when enabled) or unlocked mixers to pin non-destructive script cues.
    let allowed = shared
        .auth
        .lock()
        .is_ok_and(|mut a| a.authorize_request(is_loopback, bearer, false).is_ok());
    if !allowed {
        let _ = write_json(stream, 403, r#"{"error":"forbidden"}"#);
        return;
    }
    let Ok(req) = serde_json::from_slice::<PinCueRequest>(body) else {
        let _ = write_json(stream, 400, r#"{"error":"invalid cue json"}"#);
        return;
    };
    let known_line = shared
        .sides
        .lock()
        .is_ok_and(|s| s.lines.iter().any(|l| l.id == req.element_id));
    if req.text.trim().is_empty() || !known_line {
        let _ = write_json(
            stream,
            400,
            r#"{"error":"text and a line of the current scene required"}"#,
        );
        return;
    }

    let cue = CompanionPinnedCue {
        id: format!("cue-{}", uuid::Uuid::new_v4().simple()),
        scene_number: req.scene_number,
        element_id: req.element_id,
        text: clip(&req.text, MAX_CUE_CHARS),
        color: if is_hex_color(&req.color) {
            req.color
        } else {
            default_cue_color()
        },
        author: match clip(&req.author, MAX_AUTHOR_CHARS) {
            a if a.is_empty() => default_cue_author(),
            a => a,
        },
    };

    let snapshot = if let Ok(mut guard) = shared.sides.lock() {
        guard.cues.push(cue.clone());
        Some(guard.clone())
    } else {
        None
    };

    if let Some(snap) = snapshot {
        let _ = broadcast_sides_sync(shared, &snap);
    }

    let resp = serde_json::to_string(&cue).unwrap_or_else(|_| "{}".to_owned());
    let _ = write_json(stream, 200, &resp);
}

fn write_json(stream: &mut TcpStream, status: u16, body: &str) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()?;
    Ok(())
}

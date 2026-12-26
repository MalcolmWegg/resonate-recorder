//! HTTP/1.1 request parser, REST route dispatcher, and RFC 6455 WebSocket upgrade loop
//! supporting `HttpControlServer`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;

use crate::auth::{validate_safe_route_path, CompanionRole};
use crate::command::{ControlAction, ControlEvent, ControlSource, MetadataPatch};
use crate::error::{ControlError, Result};
use crate::http_api::SharedHttpState;
use crate::sides_companion::{handle_get_sides, handle_post_sides_cue};
use crate::web_companion::companion_asset;
use crate::ws::{compute_ws_accept_key, read_ws_frame, write_ws_server_frame, WsFrame};

/// Longest request line plus headers.
const MAX_HEAD_BYTES: u64 = 16 * 1024;

#[derive(Deserialize)]
struct PinLoginReq {
    pin: String,
}

#[derive(Deserialize, Default)]
struct CommsReq {
    active: Option<bool>,
}

/// Handle a single accepted TCP connection (either one HTTP/1.1 request or a `/ws` session).
pub(crate) fn handle_connection(
    mut stream: TcpStream,
    peer: SocketAddr,
    shared: Arc<SharedHttpState>,
) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    // Without a limit anyone on the network could fill the cart's memory.
    let mut head = reader.by_ref().take(MAX_HEAD_BYTES);
    let mut request_line = String::new();
    if head.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        let _ = write_http(
            &mut stream,
            400,
            "application/json",
            r#"{"error":"bad request"}"#,
        );
        return;
    }
    let method = parts[0];
    let raw_target = parts[1];

    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if head.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }

    if head.limit() == 0 || !same_page(&headers) {
        let _ = write_http(
            &mut stream,
            403,
            "application/json",
            r#"{"error":"forbidden"}"#,
        );
        return;
    }

    let safe_path = match validate_safe_route_path(raw_target) {
        Ok(p) => p,
        Err(_) => {
            let _ = write_http(
                &mut stream,
                400,
                "application/json",
                r#"{"error":"unsafe route"}"#,
            );
            return;
        }
    };

    if method == "GET"
        && safe_path == "/ws"
        && headers
            .get("upgrade")
            .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
    {
        handle_websocket(stream, reader, peer, &headers, shared);
        return;
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
        .min(65_536);
    let mut body = vec![0u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body).is_err() {
        let _ = write_http(
            &mut stream,
            400,
            "application/json",
            r#"{"error":"truncated body"}"#,
        );
        return;
    }

    let bearer = extract_bearer(&headers);
    dispatch_http(
        method,
        safe_path,
        &body,
        bearer,
        peer.ip(),
        &mut stream,
        &shared,
    );
}

fn dispatch_http(
    method: &str,
    path: &str,
    body: &[u8],
    bearer: Option<&str>,
    peer: IpAddr,
    stream: &mut TcpStream,
    shared: &SharedHttpState,
) {
    let is_loopback = peer.is_loopback();
    if method == "GET" {
        if let Some((content_type, bytes)) = companion_asset(path) {
            let _ = write_http_bytes(stream, 200, content_type, bytes);
            return;
        }
    }

    if method == "POST" && path == "/api/auth/login" {
        handle_login(peer, body, stream, shared);
        return;
    }

    if method == "GET" && path == "/api/sides" {
        handle_get_sides(bearer, is_loopback, stream, shared);
        return;
    }

    if method == "POST" && path == "/api/sides/cues" {
        handle_post_sides_cue(body, bearer, is_loopback, stream, shared);
        return;
    }

    if method == "GET" && path == "/api/status" {
        let allowed = shared
            .auth
            .lock()
            .is_ok_and(|mut a| a.authorize_request(is_loopback, bearer, false).is_ok());
        if !allowed {
            let _ = write_http(stream, 403, "application/json", r#"{"error":"forbidden"}"#);
            return;
        }
        let json = shared
            .status
            .lock()
            .ok()
            .and_then(|s| serde_json::to_string(&*s).ok())
            .unwrap_or_else(|| "{}".to_owned());
        let _ = write_http(stream, 200, "application/json", &json);
        return;
    }

    let action = match (method, path) {
        ("POST", "/api/record") => Some(ControlAction::Record),
        ("POST", "/api/stop") => Some(ControlAction::Stop),
        ("POST", "/api/circle") => Some(ControlAction::MarkCircle),
        ("POST", "/api/false-take") => Some(ControlAction::MarkFalseTake),
        ("POST", "/api/wild-track") => Some(ControlAction::MarkWildTrack),
        ("POST", "/api/slate") => Some(parse_comms_action(body, false)),
        ("POST", "/api/private-line") => Some(parse_comms_action(body, true)),
        ("POST", "/api/metadata") => match serde_json::from_slice::<MetadataPatch>(body) {
            Ok(patch) => Some(ControlAction::UpdateMetadata(patch)),
            Err(_) => {
                let _ = write_http(
                    stream,
                    400,
                    "application/json",
                    r#"{"error":"invalid metadata json"}"#,
                );
                return;
            }
        },
        _ => None,
    };

    let Some(action) = action else {
        let _ = write_http(stream, 404, "application/json", r#"{"error":"not found"}"#);
        return;
    };

    let auth_ok = shared.auth.lock().is_ok_and(|mut a| {
        matches!(
            a.authorize_request(is_loopback, bearer, true),
            Ok(CompanionRole::MixerUnlocked)
        )
    });
    if !auth_ok {
        let _ = write_http(
            stream,
            403,
            "application/json",
            r#"{"error":"mixer pin required"}"#,
        );
        return;
    }

    let source = if bearer.is_some() {
        ControlSource::WebCompanion
    } else {
        ControlSource::HttpApi
    };
    let _ = shared.action_tx.send(ControlEvent::now(source, action));
    let _ = write_http(stream, 200, "application/json", r#"{"ok":true}"#);
}

fn handle_login(peer: IpAddr, body: &[u8], stream: &mut TcpStream, shared: &SharedHttpState) {
    let Ok(req) = serde_json::from_slice::<PinLoginReq>(body) else {
        let _ = write_http(
            stream,
            400,
            "application/json",
            r#"{"error":"invalid json"}"#,
        );
        return;
    };
    let auth_res = shared
        .auth
        .lock()
        .map_err(|_| ControlError::AuthDenied("auth lock poisoned".into()))
        .and_then(|mut a| a.login_with_pin(peer, &req.pin));
    match auth_res {
        Ok(token) => {
            let resp = format!(r#"{{"token":"{token}","role":"mixer_unlocked"}}"#);
            let _ = write_http(stream, 200, "application/json", &resp);
        }
        Err(ControlError::RateLimited(secs)) => {
            let body = format!(r#"{{"error":"too many wrong PINs","retryAfterSecs":{secs}}}"#);
            let _ = write_http(stream, 429, "application/json", &body);
        }
        Err(_) => {
            let _ = write_http(
                stream,
                401,
                "application/json",
                r#"{"error":"invalid pin"}"#,
            );
        }
    }
}

fn parse_comms_action(body: &[u8], is_private_line: bool) -> ControlAction {
    let req = serde_json::from_slice::<CommsReq>(body).unwrap_or_default();
    match (is_private_line, req.active) {
        (false, Some(active)) => ControlAction::SlatePtt { active },
        (false, None) => ControlAction::SlateLatchToggle,
        (true, Some(active)) => ControlAction::PrivateLinePtt { active },
        (true, None) => ControlAction::PrivateLineLatchToggle,
    }
}

fn handle_websocket(
    mut stream: TcpStream,
    mut reader: BufReader<TcpStream>,
    peer: SocketAddr,
    headers: &HashMap<String, String>,
    shared: Arc<SharedHttpState>,
) {
    let Some(key) = headers.get("sec-websocket-key") else {
        let _ = write_http(&mut stream, 400, "text/plain", "missing Sec-WebSocket-Key");
        return;
    };
    // Browsers can't set headers on a WebSocket, so the page offers its token as the
    // `rr-token.<token>` subprotocol; the handshake must echo the protocol it accepts.
    let protocol_token = ws_protocol_token(headers);
    let bearer = extract_bearer(headers).or(protocol_token);
    let is_loopback = peer.ip().is_loopback();
    let Some(role) = shared
        .auth
        .lock()
        .ok()
        .and_then(|mut a| a.authorize_request(is_loopback, bearer, false).ok())
    else {
        let _ = write_http(&mut stream, 403, "text/plain", "forbidden");
        return;
    };

    let accept = compute_ws_accept_key(key);
    let protocol = protocol_token
        .map(|t| format!("Sec-WebSocket-Protocol: {WS_TOKEN_PREFIX}{t}\r\n"))
        .unwrap_or_default();
    let handshake = format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         {protocol}Sec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    // The cart sends five times a second and never waits for a phone that is asleep.
    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
    // Locked from "connected" until the tablet is on the list: no change falls in between, and
    // the status is always the first message.
    if let Ok(mut clients) = shared.ws_clients.lock() {
        if stream.write_all(handshake.as_bytes()).is_err() || stream.flush().is_err() {
            return;
        }
        let status = shared.status.lock().map(|s| serde_json::to_string(&*s));
        if let Ok(Ok(json)) = status {
            let _ = write_ws_server_frame(&mut stream, &WsFrame::Text(json));
        }
        if let Ok(push_clone) = stream.try_clone() {
            clients.push(push_clone);
        }
    }

    let _ = reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(100)));
    while !shared.stop.load(Ordering::SeqCst) {
        match read_ws_frame(&mut reader) {
            Ok(WsFrame::Text(txt)) => {
                if role == CompanionRole::MixerUnlocked {
                    if let Ok(action) = serde_json::from_str::<ControlAction>(&txt) {
                        let _ = shared
                            .action_tx
                            .send(ControlEvent::now(ControlSource::WebSocket, action));
                    }
                }
            }
            Ok(WsFrame::Ping(data)) => {
                let _ = write_ws_server_frame(&mut stream, &WsFrame::Pong(data));
            }
            Ok(WsFrame::Close) => {
                let _ = write_ws_server_frame(&mut stream, &WsFrame::Close);
                break;
            }
            Ok(WsFrame::Binary(_) | WsFrame::Pong(_)) => {}
            Err(ControlError::Io(ref e))
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
    }
}

/// A browser says which page is asking. Only the cart's own page may, and only under an address
/// or a local name: a web site whose name points at the cart must not read the script.
fn same_page(headers: &HashMap<String, String>) -> bool {
    let Some(host) = headers.get("host") else {
        return !headers.contains_key("origin");
    };
    let name = host.rsplit_once(':').map_or(host.as_str(), |(n, _)| n);
    let local = !name.contains('.')
        || name.parse::<IpAddr>().is_ok()
        || [
            ".local",
            ".lan",
            ".localdomain",
            ".home.arpa",
            ".internal",
            ".ts.net",
        ]
        .iter()
        .any(|end| name.ends_with(end));
    local
        && headers
            .get("origin")
            .is_none_or(|o| o.split_once("://").map(|(_, h)| h) == Some(host.as_str()))
}

fn extract_bearer(headers: &HashMap<String, String>) -> Option<&str> {
    headers.get("authorization").and_then(|v| {
        v.strip_prefix("Bearer ")
            .or_else(|| v.strip_prefix("bearer "))
    })
}

const WS_TOKEN_PREFIX: &str = "rr-token.";

/// Session token offered as a `rr-token.<token>` WebSocket subprotocol, if any.
fn ws_protocol_token(headers: &HashMap<String, String>) -> Option<&str> {
    headers
        .get("sec-websocket-protocol")?
        .split(',')
        .map(str::trim)
        .find_map(|p| p.strip_prefix(WS_TOKEN_PREFIX))
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

fn write_http(stream: &mut TcpStream, status: u16, content_type: &str, body: &str) -> Result<()> {
    write_http_bytes(stream, status, content_type, body.as_bytes())
}

fn write_http_bytes(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

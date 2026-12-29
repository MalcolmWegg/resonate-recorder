//! RFC 6455 WebSocket upgrade and command loop for `HttpControlServer`.

use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crate::auth::CompanionRole;
use crate::command::{ControlAction, ControlEvent, ControlSource};
use crate::error::ControlError;
use crate::http_api::SharedHttpState;
use crate::http_routes::{extract_bearer, write_http};
use crate::ws::{compute_ws_accept_key, read_ws_frame, write_ws_server_frame, WsFrame};

const WS_TOKEN_PREFIX: &str = "rr-token.";

/// Upgrade an accepted HTTP connection to `/ws` and service live status push + commands.
pub(crate) fn handle_websocket(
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

/// Session token offered as a `rr-token.<token>` WebSocket subprotocol, if any.
fn ws_protocol_token(headers: &HashMap<String, String>) -> Option<&str> {
    headers
        .get("sec-websocket-protocol")?
        .split(',')
        .map(str::trim)
        .find_map(|p| p.strip_prefix(WS_TOKEN_PREFIX))
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

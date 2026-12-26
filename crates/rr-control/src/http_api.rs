//! Pure-Rust multithreaded HTTP/1.1 REST + RFC 6455 WebSocket server lifecycle for Stream Deck,
//! Bitfocus Companion, and the LAN Web Companion (`SPEC.md` §2.2.6, `RELIABILITY_AND_DPC.md` §7).

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::Sender;

use crate::auth::{BindMode, CompanionAuth, DEFAULT_HTTP_PORT};
use crate::command::{ControlEvent, ControlStatus};
use crate::error::Result;
use crate::http_routes::handle_connection;
use crate::sides_companion::{broadcast_sides_sync, CompanionSidesSync};
use crate::ws::{encode_ws_server_frame_bytes, write_ws_server_frame, WsFrame};

/// Connections served at the same time. Each one is a thread.
const MAX_CONNECTIONS: usize = 64;

/// Configuration for `HttpControlServer`.
#[derive(Debug, Clone)]
pub struct HttpServerConfig {
    pub bind_mode: BindMode,
    pub port: u16,
    pub read_only_companion: bool,
    pub initial_pin: Option<String>,
}

impl Default for HttpServerConfig {
    fn default() -> Self {
        Self {
            bind_mode: BindMode::LocalhostOnly,
            port: DEFAULT_HTTP_PORT,
            read_only_companion: true,
            initial_pin: None,
        }
    }
}

pub(crate) struct SharedHttpState {
    pub(crate) status: Mutex<ControlStatus>,
    pub(crate) sides: Mutex<CompanionSidesSync>,
    pub(crate) auth: Mutex<CompanionAuth>,
    pub(crate) ws_clients: Mutex<Vec<TcpStream>>,
    pub(crate) action_tx: Sender<ControlEvent>,
    pub(crate) stop: AtomicBool,
}

/// Running HTTP/WS control server operating strictly off the real-time audio thread.
pub struct HttpControlServer {
    local_addr: SocketAddr,
    shared: Arc<SharedHttpState>,
    accept_thread: Option<JoinHandle<()>>,
}

impl HttpControlServer {
    /// Bind and launch the HTTP/WebSocket control server on a dedicated listener thread.
    pub fn start(config: HttpServerConfig, action_tx: Sender<ControlEvent>) -> Result<Self> {
        let auth = match config.initial_pin {
            Some(pin) => {
                CompanionAuth::with_pin(config.bind_mode, config.read_only_companion, pin)?
            }
            None => CompanionAuth::new(config.bind_mode, config.read_only_companion),
        };
        let bind_addr = SocketAddr::new(config.bind_mode.bind_ip(), config.port);
        let listener = TcpListener::bind(bind_addr)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;

        let shared = Arc::new(SharedHttpState {
            status: Mutex::new(ControlStatus::default()),
            sides: Mutex::new(CompanionSidesSync::default()),
            auth: Mutex::new(auth),
            ws_clients: Mutex::new(Vec::new()),
            action_tx,
            stop: AtomicBool::new(false),
        });

        let accept_shared = Arc::clone(&shared);
        let accept_thread = thread::Builder::new()
            .name("rr-http-control".to_owned())
            .spawn(move || accept_loop(listener, accept_shared))?;

        Ok(Self {
            local_addr,
            shared,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn current_pin(&self) -> String {
        self.shared
            .auth
            .lock()
            .map(|a| a.current_pin().to_owned())
            .unwrap_or_default()
    }

    pub fn rotate_pin(&self) -> String {
        self.shared
            .auth
            .lock()
            .map(|mut a| a.rotate_pin())
            .unwrap_or_default()
    }

    pub fn qr_pairing_uri(&self) -> String {
        self.shared
            .auth
            .lock()
            .map(|a| a.qr_pairing_uri(&self.local_addr.to_string()))
            .unwrap_or_default()
    }

    /// Pairing URI advertising an explicit reachable `host:port` (e.g. the cart's LAN IP) instead
    /// of the bind address, which is `0.0.0.0` in LAN mode and unusable by a phone.
    pub fn qr_pairing_uri_for(&self, host_port: &str) -> String {
        self.shared
            .auth
            .lock()
            .map(|a| a.qr_pairing_uri(host_port))
            .unwrap_or_default()
    }

    /// Update live status and broadcast a single pre-encoded RFC 6455 frame to all WebSocket clients.
    pub fn update_status(&self, status: ControlStatus) -> Result<usize> {
        let json = serde_json::to_string(&status)?;
        if let Ok(mut guard) = self.shared.status.lock() {
            *guard = status;
        }
        let encoded = encode_ws_server_frame_bytes(&WsFrame::Text(json));
        let mut delivered = 0usize;
        if let Ok(mut clients) = self.shared.ws_clients.lock() {
            clients.retain_mut(|stream| {
                if stream.write_all(&encoded).is_ok() && stream.flush().is_ok() {
                    delivered += 1;
                    true
                } else {
                    // Half a message may be out: cut it off, the page connects again by itself.
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    false
                }
            });
        }
        Ok(delivered)
    }

    /// Update live Production Sides & Auto-Follow snapshot and broadcast to Boom Op LAN clients.
    pub fn update_sides(&self, sides: CompanionSidesSync) -> Result<usize> {
        // Kept first, sent second: a tablet that connects in between asks for the new page.
        if let Ok(mut guard) = self.shared.sides.lock() {
            *guard = sides.clone();
        }
        broadcast_sides_sync(&self.shared, &sides)
    }

    /// Read back the current Sides snapshot including any Boom Op pinned cues.
    pub fn current_sides(&self) -> CompanionSidesSync {
        self.shared
            .sides
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    /// Gracefully stop accepting new connections and join the accept thread.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        if let Ok(mut clients) = self.shared.ws_clients.lock() {
            for client in clients.iter_mut() {
                let _ = write_ws_server_frame(client, &WsFrame::Close);
            }
            clients.clear();
        }
    }
}

impl Drop for HttpControlServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<SharedHttpState>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, peer)) => {
                // Every connection holds `shared`, and so do the server and this thread.
                if Arc::strong_count(&shared) > MAX_CONNECTIONS + 2 {
                    continue;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                let conn_shared = Arc::clone(&shared);
                let _ = thread::Builder::new()
                    .name("rr-http-conn".to_owned())
                    .spawn(move || handle_connection(stream, peer, conn_shared));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

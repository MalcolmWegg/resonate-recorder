//! LAN Companion / Stream Deck HTTP+WS server lifecycle. Off by default: it binds every
//! interface, so it only starts when the operator turns it on (persisted in `app_settings`).

use std::net::{IpAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::unbounded;
use rr_control::{BindMode, CompanionSidesSync, HttpControlServer, HttpServerConfig};
use serde::Serialize;
use tauri::State;

use crate::commands::SharedEngine;
use crate::control_playback_bridge::{build_control_status, dispatch_control_action};
use crate::engine_bridge::DesktopEngine;

pub const COMPANION_PORT: u16 = 8787;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CompanionServerInfoDto {
    pub url: String,
    pub pin: String,
    pub qr_uri: String,
    pub running: bool,
    /// Last start error (port busy ...), if any.
    pub error: Option<String>,
}

#[derive(Default)]
pub struct CompanionRuntime {
    pub info: CompanionServerInfoDto,
    stop: Option<Arc<AtomicBool>>,
    /// Latest Sides snapshot from the main window (`push_companion_sides`).
    sides: Arc<Mutex<Option<CompanionSidesSync>>>,
}

impl CompanionRuntime {
    pub fn sides_slot(&self) -> Arc<Mutex<Option<CompanionSidesSync>>> {
        Arc::clone(&self.sides)
    }
}

pub struct SharedCompanionInfo(pub Arc<Mutex<CompanionRuntime>>);

/// The cart's primary LAN IPv4 (the address a phone on the same network can reach).
/// `connect` on a UDP socket only selects a route — no packet is sent.
pub fn lan_ipv4() -> Option<IpAddr> {
    let sock = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    sock.connect(("192.0.2.1", 9)).ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// Start the server (no-op if already running). Returns the live connection info.
pub fn start_companion(
    engine: Arc<Mutex<DesktopEngine>>,
    rt: &Arc<Mutex<CompanionRuntime>>,
) -> Result<CompanionServerInfoDto, String> {
    let mut guard = rt
        .lock()
        .map_err(|_| "companion lock poisoned".to_owned())?;
    if guard.info.running {
        return Ok(guard.info.clone());
    }
    let (tx, rx) = unbounded();
    let server = HttpControlServer::start(
        HttpServerConfig {
            bind_mode: BindMode::LanOptIn,
            port: COMPANION_PORT,
            read_only_companion: false,
            initial_pin: None,
        },
        tx,
    )
    .map_err(|e| {
        let msg = format!("LAN Companion could not listen on port {COMPANION_PORT}: {e}");
        guard.info.error = Some(msg.clone());
        msg
    })?;
    let host = match lan_ipv4() {
        Some(ip) => format!("{ip}:{COMPANION_PORT}"),
        None => format!("127.0.0.1:{COMPANION_PORT}"),
    };
    guard.info = CompanionServerInfoDto {
        url: format!("http://{host}"),
        pin: server.current_pin(),
        qr_uri: server.qr_pairing_uri_for(&host),
        running: true,
        error: None,
    };
    let stop = Arc::new(AtomicBool::new(false));
    guard.stop = Some(Arc::clone(&stop));
    let info = guard.info.clone();
    let sides = guard.sides_slot();
    drop(guard);

    std::thread::spawn(move || {
        let mut relay = crate::companion_sides::SidesRelay::default();
        while !stop.load(Ordering::SeqCst) {
            while let Ok(ev) = rx.try_recv() {
                let stopped_take = if let Ok(mut g) = engine.lock() {
                    dispatch_control_action(&mut g, ev.action)
                } else {
                    None
                };
                if let Some(take_id) = stopped_take {
                    crate::take_verify::spawn_take_verification(Arc::clone(&engine), take_id);
                }
            }
            if let Ok(g) = engine.lock() {
                let _ = server.update_status(build_control_status(&g));
            }
            let desktop = sides.lock().ok().and_then(|s| s.clone());
            crate::companion_sides::relay_step(&mut relay, desktop, &server);
            std::thread::sleep(Duration::from_millis(200));
        }
        server.shutdown();
    });
    Ok(info)
}

/// Stop the server and close its port.
pub fn stop_companion(rt: &Arc<Mutex<CompanionRuntime>>) {
    if let Ok(mut g) = rt.lock() {
        if let Some(stop) = g.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        g.info = CompanionServerInfoDto::default();
    }
}

#[tauri::command]
pub fn get_companion_info(
    info: State<'_, SharedCompanionInfo>,
) -> Result<CompanionServerInfoDto, String> {
    info.0
        .lock()
        .map(|g| g.info.clone())
        .map_err(|_| "companion info lock poisoned".into())
}

/// Turn the LAN Companion on/off and remember the choice across restarts.
#[tauri::command]
pub fn set_companion_enabled(
    engine: State<'_, SharedEngine>,
    info: State<'_, SharedCompanionInfo>,
    enabled: bool,
) -> Result<CompanionServerInfoDto, String> {
    let res = if enabled {
        start_companion(Arc::clone(&engine.0), &info.0)
    } else {
        stop_companion(&info.0);
        Ok(CompanionServerInfoDto::default())
    };
    crate::app_settings::update(|s| s.companion_enabled = enabled)?;
    res
}

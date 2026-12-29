//! LAN Companion / Stream Deck HTTP+WS server lifecycle. Off by default: it binds every
//! interface, so it only starts when the operator turns it on (persisted in `app_settings`).

use std::net::{IpAddr, UdpSocket};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver};
use rr_control::{
    BindMode, CompanionSidesSync, ControlEvent, ControlStatus, HttpControlServer, HttpServerConfig,
};
use serde::Serialize;
use tauri::State;

use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::remote::companion_sides::SidesRelay;
use crate::remote::control_playback_bridge::build_control_status;
use crate::system::stay_alive::{keep_doing, lock};

pub const COMPANION_PORT: u16 = 8787;
/// How often the phones are told the state.
const TELL_EVERY: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CompanionServerInfoDto {
    pub url: String,
    pub pin: String,
    pub qr_uri: String,
    pub running: bool,
    /// LAN devices may view sides / status and pin cues without the PIN.
    pub view_without_pin: bool,
    /// Last start error (port busy ...), if any.
    pub error: Option<String>,
}

#[derive(Default)]
pub struct CompanionRuntime {
    pub info: CompanionServerInfoDto,
    stop: Option<Arc<AtomicBool>>,
    worker: Option<std::thread::JoinHandle<()>>,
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

/// Also after a fault: it must still be possible to turn the server off.
fn whole(rt: &Mutex<CompanionRuntime>) -> MutexGuard<'_, CompanionRuntime> {
    rt.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Start the server (no-op if already running). Returns the live connection info.
pub fn start_companion(
    engine: Arc<Mutex<DesktopEngine>>,
    rt: &Arc<Mutex<CompanionRuntime>>,
) -> Result<CompanionServerInfoDto, String> {
    start_with_pin(engine, rt, None)
}

fn start_with_pin(
    engine: Arc<Mutex<DesktopEngine>>,
    rt: &Arc<Mutex<CompanionRuntime>>,
    pin: Option<String>,
) -> Result<CompanionServerInfoDto, String> {
    let view_without_pin = crate::system::app_settings::load().companion_view_without_pin;
    let mut guard = whole(rt);
    if guard.info.running {
        return Ok(guard.info.clone());
    }
    let (tx, rx) = unbounded();
    let server = HttpControlServer::start(
        HttpServerConfig {
            bind_mode: BindMode::LanOptIn,
            port: COMPANION_PORT,
            read_only_companion: view_without_pin,
            initial_pin: pin,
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
        view_without_pin,
        error: None,
    };
    let stop = Arc::new(AtomicBool::new(false));
    guard.stop = Some(Arc::clone(&stop));
    let info = guard.info.clone();
    let sides = guard.sides_slot();
    drop(guard);

    let (mut server, mut relay) = (Some(server), SidesRelay::default());
    let worker = keep_doing("companion", engine, move |engine| {
        if stop.load(Ordering::SeqCst) {
            if let Some(server) = server.take() {
                server.shutdown();
            }
        }
        let Some(server) = &server else {
            return ControlFlow::Break(());
        };
        send_status(engine, |status| {
            let _ = server.update_status(status);
        });
        let desktop = sides.lock().ok().and_then(|s| s.clone());
        crate::remote::companion_sides::relay_step(&mut relay, desktop, server);
        act_until(Instant::now() + TELL_EVERY, &rx, engine);
        ControlFlow::Continue(())
    });
    let mut g = whole(rt);
    if worker.is_none() {
        g.info = CompanionServerInfoDto::default();
        g.stop = None;
        return Err("LAN Companion could not start: the computer has no thread left".to_owned());
    }
    g.worker = worker;
    Ok(info)
}

/// REC and STOP from a phone act when they come, not at the next round.
fn act_until(end: Instant, rx: &Receiver<ControlEvent>, engine: &Arc<Mutex<DesktopEngine>>) {
    while let Ok(ev) = rx.recv_deadline(end) {
        SharedEngine::act(engine, ev.action);
    }
}

/// Hand the present state to `send`. The engine is free again while it is sent: a phone that
/// does not read must never hold up the recorder or the window.
fn send_status(engine: &Mutex<DesktopEngine>, send: impl FnOnce(ControlStatus)) {
    let status = build_control_status(&lock(engine));
    send(status);
}

/// Stop the server and wait until its port is closed (so it can be reopened at once).
pub fn stop_companion(rt: &Arc<Mutex<CompanionRuntime>>) {
    let worker = {
        let mut g = whole(rt);
        if let Some(stop) = g.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        g.info = CompanionServerInfoDto::default();
        g.worker.take()
    };
    if let Some(w) = worker {
        let _ = w.join();
    }
}

fn idle_info() -> CompanionServerInfoDto {
    CompanionServerInfoDto {
        view_without_pin: crate::system::app_settings::load().companion_view_without_pin,
        ..CompanionServerInfoDto::default()
    }
}

#[tauri::command]
pub fn get_companion_info(
    info: State<'_, SharedCompanionInfo>,
) -> Result<CompanionServerInfoDto, String> {
    let live = whole(&info.0).info.clone();
    Ok(if live.running { live } else { idle_info() })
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
        Ok(idle_info())
    };
    crate::system::app_settings::update(|s| s.companion_enabled = enabled)?;
    res
}

/// Let LAN devices view sides / status and pin cues without the PIN (REC / STOP / slate
/// still need it). A running server restarts with the same PIN, which drops every open
/// connection, so turning it off really cuts viewers off.
#[tauri::command]
pub fn set_companion_view_without_pin(
    engine: State<'_, SharedEngine>,
    info: State<'_, SharedCompanionInfo>,
    enabled: bool,
) -> Result<CompanionServerInfoDto, String> {
    crate::system::app_settings::update(|s| s.companion_view_without_pin = enabled)?;
    let (running, pin) = {
        let g = whole(&info.0);
        (g.info.running, g.info.pin.clone())
    };
    if !running {
        return Ok(idle_info());
    }
    stop_companion(&info.0);
    start_with_pin(Arc::clone(&engine.0), &info.0, Some(pin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_is_free_while_a_status_is_being_sent() {
        let engine = Mutex::new(DesktopEngine::new());
        let mut free = false;
        send_status(&engine, |_| free = engine.try_lock().is_ok());
        assert!(free, "a phone that does not read would freeze the recorder");
    }

    #[test]
    fn a_command_does_not_wait_for_the_next_round() {
        let engine = Arc::new(Mutex::new(DesktopEngine::new()));
        let (tx, rx) = unbounded();
        let there = Arc::clone(&engine);
        std::thread::spawn(move || act_until(Instant::now() + Duration::from_secs(5), &rx, &there));
        std::thread::sleep(Duration::from_millis(50)); // It waits already.
        let patch = rr_control::MetadataPatch {
            scene: Some("77".into()),
            ..Default::default()
        };
        let action = rr_control::ControlAction::UpdateMetadata(patch);
        let event = ControlEvent::now(rr_control::ControlSource::HttpApi, action);
        tx.send(event).expect("sent");
        let began = Instant::now();
        while engine.lock().expect("engine").state.scene != "77" {
            assert!(began.elapsed() < Duration::from_secs(2), "it waits");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

//! Cart bridges: OSC, a MIDI controller or Mackie surface, footswitches on a serial port, radio
//! mic receivers, and the console.
//! All off until the operator turns them on. One thread of its own runs them; the sound knows
//! nothing of it, and what they ask for goes the same way as the buttons of the companion page.

pub mod console;
mod console_wire;
mod dead_lines;
mod midi_port;
mod osc;
pub mod radio;
mod serial;
mod worker;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{unbounded, Sender};
use rr_control::{usual_pins, GpioPinBinding, MidiKey, RemoteKey, DEFAULT_OSC_PORT};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::cart::commands::SharedEngine;
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::app_settings;
use crate::system::stay_alive::{caught, lock};
use crate::timecode::mtc_in::MtcSettings;

/// Closing must not wait longer for a controller that does not answer.
const LAST_WORDS: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OscSettings {
    pub on: bool,
    /// Take messages from other devices on the network, not only from this computer.
    pub network: bool,
    pub port: u16,
    /// `address:port` that is told timecode, scene, take and state. Empty = nobody.
    pub send_to: String,
}

impl Default for OscSettings {
    fn default() -> Self {
        Self {
            on: false,
            network: false,
            port: DEFAULT_OSC_PORT,
            send_to: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MidiSettings {
    pub on: bool,
    pub input: Option<String>,
    /// Lights, names and motor faders go here.
    pub output: Option<String>,
    /// The controller is in Mackie Control mode.
    pub mackie: bool,
    pub keys: Vec<MidiKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SerialSettings {
    pub on: bool,
    pub port: Option<String>,
    pub baud: u32,
    pub pins: Vec<GpioPinBinding>,
}

impl Default for SerialSettings {
    fn default() -> Self {
        Self {
            on: false,
            port: None,
            baud: 115_200,
            pins: usual_pins(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BridgeSettings {
    pub osc: OscSettings,
    pub midi: MidiSettings,
    /// Timecode over MIDI, which may come from another port than the controller.
    pub mtc: MtcSettings,
    pub serial: SerialSettings,
    pub radio: radio::RadioSettings,
    pub console: console::ConsoleSettings,
}

/// How one bridge is doing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub connected: bool,
    /// Why it is not, or what does not work.
    pub problem: Option<String>,
    /// The last thing that came in, so that a cable can be checked.
    pub heard: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub osc: Health,
    pub midi: Health,
    pub mtc: Health,
    pub serial: Health,
    /// In the order of the settings.
    pub radio: Vec<radio::ReceiverStatus>,
    #[serde(skip)]
    pub radio_tracks: Vec<radio::TrackRadio>,
    pub console: console::ConsoleStatus,
    #[serde(skip)]
    pub console_colors: Vec<console::TrackColor>,
    /// The key that waits for a button to be taught.
    pub learning: Option<RemoteKey>,
}

/// What the settings page shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgesDto {
    settings: BridgeSettings,
    status: BridgeStatus,
    midi_inputs: Vec<String>,
    midi_outputs: Vec<String>,
    serial_ports: Vec<String>,
    /// This computer on the network.
    address: Option<String>,
}

enum Order {
    Settings(Box<BridgeSettings>),
    Learn(Option<RemoteKey>),
    ConsoleNames,
    End(Sender<()>),
    /// Something in the worker fails.
    #[cfg(test)]
    Fail,
}

/// The running bridges.
#[derive(Clone)]
pub struct Bridges {
    orders: Sender<Order>,
    status: Arc<Mutex<BridgeStatus>>,
}

impl Bridges {
    pub fn start(engine: Arc<Mutex<DesktopEngine>>, settings: BridgeSettings) -> Self {
        let (orders, inbox) = unbounded();
        let status = Arc::new(Mutex::new(BridgeStatus::default()));
        let mut worker = worker::Worker::new(engine, inbox, Arc::clone(&status));
        let started = std::thread::Builder::new()
            .name("cart-bridges".into())
            .spawn(move || worker.run(settings));
        if let (Err(e), Ok(mut s)) = (started, status.lock()) {
            let problem = Some(format!("the bridges did not start: {e}"));
            s.osc.problem.clone_from(&problem);
            s.midi.problem.clone_from(&problem);
            s.mtc.problem.clone_from(&problem);
            s.serial.problem = problem;
        }
        Self { orders, status }
    }

    /// Put out the lights and close the ports, before the program ends.
    pub fn end(&self) {
        let (done, wait) = unbounded();
        if self.orders.send(Order::End(done)).is_ok() {
            let _ = wait.recv_timeout(LAST_WORDS);
        }
    }

    fn view(&self) -> BridgesDto {
        let (midi_inputs, midi_outputs) = midi_port::names();
        BridgesDto {
            settings: app_settings::load().bridges,
            status: self.status.lock().map(|s| s.clone()).unwrap_or_default(),
            midi_inputs,
            midi_outputs,
            serial_ports: serial::names(),
            address: crate::remote::companion_bridge::lan_ipv4().map(|ip| ip.to_string()),
        }
    }
}

pub struct SharedBridges(pub Bridges);

#[tauri::command(async)]
pub fn get_bridges(bridges: State<'_, SharedBridges>) -> BridgesDto {
    bridges.0.view()
}

/// The radio mics on the tracks. Changes come as `radio`.
#[tauri::command(async)]
pub fn get_radio(bridges: State<'_, SharedBridges>) -> Vec<radio::TrackRadio> {
    let status = bridges.0.status.lock();
    status.map(|s| s.radio_tracks.clone()).unwrap_or_default()
}

/// The colours tracks have on the console. Changes come as `console-colors`.
#[tauri::command(async)]
pub fn get_console_colors(bridges: State<'_, SharedBridges>) -> Vec<console::TrackColor> {
    let status = bridges.0.status.lock();
    status.map(|s| s.console_colors.clone()).unwrap_or_default()
}

/// Give all tracks the names on the console, also those with a typed one.
#[tauri::command(async)]
pub fn take_console_names(bridges: State<'_, SharedBridges>) -> BridgesDto {
    let _ = bridges.0.orders.send(Order::ConsoleNames);
    bridges.0.view()
}

/// The taught buttons are the recorder's: the page shows them and can only take one away
/// (`forget_midi_key`), so an old page never brings back or drops one.
#[tauri::command(async)]
pub fn set_bridges(
    bridges: State<'_, SharedBridges>,
    engine: State<'_, SharedEngine>,
    settings: BridgeSettings,
) -> Result<BridgesDto, String> {
    let rolling = lock(&engine.0).is_recording();
    if rolling && app_settings::load().bridges.mtc != settings.mtc {
        return Err("Live-Roll Lock: timecode cannot change while recording".into());
    }
    change(&bridges.0, |s| {
        let keys = std::mem::take(&mut s.midi.keys);
        *s = settings;
        s.midi.keys = keys;
    })
}

#[tauri::command(async)]
pub fn forget_midi_key(
    bridges: State<'_, SharedBridges>,
    key: RemoteKey,
) -> Result<BridgesDto, String> {
    change(&bridges.0, |s| s.midi.keys.retain(|k| k.key != key))
}

/// The next button pressed on the controller does `key`. `None` = stop waiting.
#[tauri::command(async)]
pub fn learn_midi_key(bridges: State<'_, SharedBridges>, key: Option<RemoteKey>) -> BridgesDto {
    let _ = bridges.0.orders.send(Order::Learn(key));
    if let Ok(mut s) = bridges.0.status.lock() {
        s.learning = key;
    }
    bridges.0.view()
}

fn change(bridges: &Bridges, f: impl FnOnce(&mut BridgeSettings)) -> Result<BridgesDto, String> {
    let mut now = BridgeSettings::default();
    let saved = app_settings::update(|s| {
        f(&mut s.bridges);
        now = s.bridges.clone();
    });
    let _ = bridges.orders.send(Order::Settings(Box::new(now)));
    saved.map(|()| bridges.view())
}

/// Nobody knows what a device sends. If that is too much for the app, only the connection to
/// that device starts again.
fn or_failed(f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    caught(f).unwrap_or_else(|| Err("the connection failed inside the app".to_owned()))
}

impl SharedEngine {
    /// Do what a remote control asks for, and all that a stopped take needs.
    pub(crate) fn act(engine: &Arc<Mutex<DesktopEngine>>, action: rr_control::ControlAction) {
        let done = Some(lock(engine)).and_then(|mut g| {
            let id =
                crate::remote::control_playback_bridge::dispatch_control_action(&mut g, action)?;
            let job = crate::script::transcribe_queue::TranscribeJob::for_newest(&g.state);
            Some((id, job))
        });
        let Some((take_id, job)) = done else {
            return;
        };
        crate::takes::take_verify::spawn_take_verification(Arc::clone(engine), take_id);
        if let Some(job) = job {
            crate::script::transcribe_queue::enqueue(job, Arc::clone(engine));
        }
    }
}

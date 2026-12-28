//! The thread that listens to Mixing Station, and the keys of the recorder on the console.
//! Nothing is ever changed on the console but the empty mute groups of those keys.

use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use rr_control::{
    ConsoleKey, ConsoleWants, ControlAction, MixingStation, WsClient, WsFrame, MIXING_STATION_PORT,
};
use serde::Serialize;

use super::console::ConsoleStatus;
use super::Health;

const CONNECT: Duration = Duration::from_secs(3);
/// The longest the thread does not look whether it is to stop.
const WAIT: Duration = Duration::from_millis(250);
/// With a key: its light changes that soon after the recorder.
const SOON: Duration = Duration::from_millis(50);
const TRY_AGAIN: Duration = Duration::from_secs(3);
/// It is asked for a sign of life this often, and is gone after `SILENT` without one.
const PING: Duration = Duration::from_secs(2);
const SILENT: Duration = Duration::from_secs(8);

/// What a soft key of the console does here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyKind {
    Rec,
    Circle,
    FalseTake,
    Wild,
}

/// A key, and why it does nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyStatus {
    pub key: KeyKind,
    pub group: usize,
    pub problem: Option<String>,
}

/// What the keys show.
#[derive(Debug, Default)]
pub struct Lights {
    pub rolling: AtomicBool,
    /// Of the newest take.
    pub circled: AtomicBool,
    pub false_take: AtomicBool,
    pub wild: AtomicBool,
}

impl Lights {
    fn of(&self, key: KeyKind) -> bool {
        let light = match key {
            KeyKind::Rec => &self.rolling,
            KeyKind::Circle => &self.circled,
            KeyKind::FalseTake => &self.false_take,
            KeyKind::Wild => &self.wild,
        };
        light.load(Ordering::SeqCst)
    }
}

pub(super) struct Order {
    pub address: String,
    pub wants: ConsoleWants,
    /// With their mute groups, from 1.
    pub keys: Vec<(KeyKind, usize)>,
    pub lights: Arc<Lights>,
    pub act: Sender<ControlAction>,
}

pub(super) struct Listening {
    stop: Arc<AtomicBool>,
    pub status: Arc<Mutex<ConsoleStatus>>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Key {
    kind: KeyKind,
    group: usize,
    state: ConsoleKey,
}

/// The keys, for one connection.
struct Keys<'a> {
    keys: Vec<Key>,
    order: &'a Order,
}

impl<'a> Keys<'a> {
    fn new(order: &'a Order) -> Self {
        let key = |(kind, group): &(KeyKind, usize)| Key {
            kind: *kind,
            group: *group,
            state: ConsoleKey::default(),
        };
        let keys = order.keys.iter().map(key).collect();
        Self { keys, order }
    }

    /// After each message.
    fn hear(&mut self, station: &mut MixingStation) {
        let heard = station.key_heard();
        for key in &mut self.keys {
            if !station.has_console() || station.in_group(key.group) > 0 {
                key.state.restart(station.light(key.group), Instant::now());
            } else if let Some((_, on)) = heard.filter(|(group, _)| *group == key.group) {
                if let Some(action) = key.pressed(on, &self.order.lights) {
                    let _ = self.order.act.send(action);
                }
            }
        }
    }

    /// The lights that have to be switched now.
    fn switch(&mut self, station: &MixingStation) -> Vec<WsFrame> {
        let light = |key: &mut Key| {
            if !station.has_console() || station.in_group(key.group) > 0 {
                return None;
            }
            let is = self.order.lights.of(key.kind);
            let on = key.state.switch(is, Instant::now())?;
            station.switch(key.group, on).map(WsFrame::Text)
        };
        self.keys.iter_mut().filter_map(light).collect()
    }

    fn status(&self, station: &MixingStation) -> Vec<KeyStatus> {
        let one = |key: &Key| KeyStatus {
            key: key.kind,
            group: key.group,
            problem: problem_of(key, station.in_group(key.group)),
        };
        self.keys.iter().map(one).collect()
    }
}

impl Key {
    fn pressed(&mut self, on: bool, lights: &Lights) -> Option<ControlAction> {
        // What ends a take needs two presses.
        let twice = match self.kind {
            KeyKind::Rec => Some(false),
            KeyKind::FalseTake if lights.of(KeyKind::Rec) => Some(true),
            _ => None,
        };
        let is = lights.of(self.kind);
        let on = self.state.heard(on, is, twice, Instant::now())?;
        match (self.kind, on) {
            (KeyKind::Rec, true) => Some(ControlAction::Record),
            (KeyKind::Rec, false) => Some(ControlAction::Stop),
            (KeyKind::Circle, _) => Some(ControlAction::MarkCircle),
            (KeyKind::Wild, _) => Some(ControlAction::MarkWildTrack),
            (KeyKind::FalseTake, true) => Some(ControlAction::MarkFalseTake),
            (KeyKind::FalseTake, false) => {
                // A take stays false: it is only taken back on the screen.
                self.state.refuse();
                None
            }
        }
    }
}

fn problem_of(key: &Key, members: usize) -> Option<String> {
    let group = key.group;
    match members {
        0 if key.state.is_stuck() => Some(format!(
            "The console does not let mute group {group} be switched: the light may be wrong"
        )),
        0 => None,
        1 => Some(format!(
            "One channel is in mute group {group}. The key does nothing until it is out"
        )),
        n => Some(format!(
            "{n} channels are in mute group {group}. The key does nothing until they are out"
        )),
    }
}

pub(super) fn listen(order: Order) -> Listening {
    let here = Listening {
        stop: Arc::default(),
        status: Arc::default(),
    };
    let (stop, status) = (Arc::clone(&here.stop), Arc::clone(&here.status));
    let run = move || {
        while !stop.load(Ordering::SeqCst) {
            let ended = find(&order.address)
                .and_then(|to| super::or_failed(|| follow(to, &order, &stop, &status)));
            if let (Err(e), Ok(mut s)) = (ended, status.lock()) {
                *s = ConsoleStatus::default();
                s.health.problem = Some(e);
            }
            let since = Instant::now();
            while since.elapsed() < TRY_AGAIN && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(WAIT);
            }
        }
    };
    let started = std::thread::Builder::new()
        .name("cart-console".into())
        .spawn(run);
    if let (Err(e), Ok(mut s)) = (started, here.status.lock()) {
        s.health.problem = Some(e.to_string());
    }
    here
}

pub(super) fn find(address: &str) -> Result<SocketAddr, String> {
    let text = address.trim();
    if text.is_empty() {
        return Err("type the address of the computer Mixing Station runs on".into());
    }
    let wrong = |_| format!("{text} is not an address like 192.168.1.30");
    let mut found = if text.contains(':') {
        text.to_socket_addrs().map_err(wrong)?
    } else {
        (text, MIXING_STATION_PORT)
            .to_socket_addrs()
            .map_err(wrong)?
    };
    found
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| format!("{text} is not found"))
}

fn follow(
    to: SocketAddr,
    order: &Order,
    stop: &AtomicBool,
    status: &Mutex<ConsoleStatus>,
) -> Result<(), String> {
    let gone = |e: std::io::Error| format!("Mixing Station is gone: {e}");
    let mut wire = TcpStream::connect_timeout(&to, CONNECT)
        .map_err(|e| format!("Mixing Station does not answer at {to}: {e}"))?;
    let wait = if order.keys.is_empty() { WAIT } else { SOON };
    wire.set_read_timeout(Some(wait)).map_err(gone)?;
    wire.set_write_timeout(Some(CONNECT)).map_err(gone)?;
    let mut talk = WsClient::new(&to.to_string());
    talk.greet(&mut wire).map_err(|e| e.to_string())?;
    let mut station = MixingStation::new(order.wants.clone());
    let (mut keys, mut buf) = (Keys::new(order), vec![0; 64 * 1024]);
    let (mut last, mut asked) = (Instant::now(), Instant::now());
    let mut greeted = false;
    while !stop.load(Ordering::SeqCst) {
        match wire.read(&mut buf) {
            Ok(0) => return Err("Mixing Station has closed the connection".into()),
            Ok(n) => {
                last = Instant::now();
                let not_it = |e| format!("{to} is not Mixing Station: {e}");
                let frames = talk.take(&buf[..n]).map_err(not_it)?;
                let mut answers = Vec::new();
                if talk.is_open() && !greeted {
                    greeted = true;
                    answers.push(WsFrame::Text(MixingStation::hello()));
                }
                for frame in frames {
                    match frame {
                        WsFrame::Text(t) => {
                            answers.extend(station.take(&t).into_iter().map(WsFrame::Text));
                            keys.hear(&mut station);
                        }
                        WsFrame::Ping(p) => answers.push(WsFrame::Pong(p)),
                        WsFrame::Close => {
                            return Err("Mixing Station has closed the connection".into());
                        }
                        WsFrame::Binary(_) | WsFrame::Pong(_) => {}
                    }
                }
                for answer in &answers {
                    talk.send(&mut wire, answer).map_err(|e| e.to_string())?;
                }
                if greeted {
                    tell(&mut station, &keys, status);
                }
            }
            Err(e) if is_only_late(&e) => {}
            Err(e) => return Err(gone(e)),
        }
        for light in keys.switch(&station) {
            talk.send(&mut wire, &light).map_err(|e| e.to_string())?;
        }
        if talk.is_open() && asked.elapsed() > PING {
            asked = Instant::now();
            let ping = WsFrame::Ping(Vec::new());
            talk.send(&mut wire, &ping).map_err(|e| e.to_string())?;
        }
        if last.elapsed() > SILENT {
            return Err(format!("Mixing Station does not answer any more at {to}"));
        }
    }
    Ok(())
}

fn is_only_late(e: &std::io::Error) -> bool {
    use ErrorKind::{Interrupted, TimedOut, WouldBlock};
    matches!(e.kind(), TimedOut | WouldBlock | Interrupted)
}

fn tell(station: &mut MixingStation, keys: &Keys, status: &Mutex<ConsoleStatus>) {
    // Levels come all the time, the rest seldom.
    let new = station.has_changed().then(|| {
        let problem = match station.refused() {
            Some(e) => Some(format!(
                "Mixing Station does not tell all it was asked: {e}"
            )),
            None if station.has_console() => None,
            None => Some("Mixing Station runs, but is not connected to a console".into()),
        };
        let channels = station.channels();
        ConsoleStatus {
            health: Health {
                connected: problem.is_none(),
                problem,
                heard: None,
            },
            model: station.model().map(str::to_owned),
            inputs: channels.len(),
            named: channels.values().filter(|c| !c.name.is_empty()).count(),
            ports: station.ports().to_vec(),
            channels: Arc::new(channels),
            outputs: Arc::new(station.outputs()),
            talks: station.talks(),
            ..ConsoleStatus::default()
        }
    });
    let shown = keys.status(station);
    if let Ok(mut s) = status.lock() {
        if let Some(new) = new {
            *s = new;
        }
        s.keys = shown;
        s.levels = station.levels().to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(kind: KeyKind, on: bool, lights: &Lights) -> Option<ControlAction> {
        let mut key = Key {
            kind,
            group: 1,
            state: ConsoleKey::default(),
        };
        // It is known for long.
        let long_ago = Instant::now().checked_sub(Duration::from_secs(9));
        key.state
            .restart(Some(!on), long_ago.unwrap_or_else(Instant::now));
        key.pressed(on, lights)
    }

    #[test]
    fn circle_wild_and_false_take_by_a_key() {
        let lights = Lights::default();
        let is = |light: &AtomicBool, on| light.store(on, Ordering::SeqCst);
        use {ControlAction as Do, KeyKind as Key};
        assert_eq!(press(Key::Circle, true, &lights), Some(Do::MarkCircle));
        assert_eq!(press(Key::Wild, true, &lights), Some(Do::MarkWildTrack));
        assert_eq!(
            press(Key::FalseTake, true, &lights),
            Some(Do::MarkFalseTake)
        );
        is(&lights.circled, true);
        assert_eq!(press(Key::Circle, false, &lights), Some(Do::MarkCircle));
        is(&lights.false_take, true);
        assert_eq!(
            press(Key::FalseTake, false, &lights),
            None,
            "it stays false"
        );
        is(&lights.false_take, false);
        is(&lights.rolling, true);
        assert_eq!(
            press(Key::FalseTake, true, &lights),
            None,
            "a bump ends no take"
        );
        assert_eq!(press(Key::Rec, false, &lights), None);
    }
}

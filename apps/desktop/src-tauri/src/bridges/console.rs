//! Names and colours of the console, by way of Mixing Station, and one of its soft keys as REC.
//! Nothing is ever changed on the console but the empty mute group of that key. A thread of its
//! own listens; for the names the recorder is touched once a second, and not while it records.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use rr_control::{
    ConsoleChannel, ConsoleKey, ControlAction, KeyPress, MixingStation, WsClient, WsFrame,
    MIXING_STATION_PORT,
};
use serde::{Deserialize, Serialize};

use super::Health;
use crate::engine_bridge::DesktopEngine;
use crate::screen;
use crate::seed::build_default_tracks;
use crate::types::TrackDto;

const CONNECT: Duration = Duration::from_secs(3);
/// The longest the thread does not look whether it is to stop.
const WAIT: Duration = Duration::from_millis(250);
/// With a REC key: its light changes that soon after the recorder.
const SOON: Duration = Duration::from_millis(50);
const TRY_AGAIN: Duration = Duration::from_secs(3);
/// It is asked for a sign of life this often, and is gone after `SILENT` without one.
const PING: Duration = Duration::from_secs(2);
const SILENT: Duration = Duration::from_secs(8);
const LOOK_AGAIN: Duration = Duration::from_secs(1);

type Channels = BTreeMap<usize, ConsoleChannel>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConsoleSettings {
    pub on: bool,
    /// Of the computer Mixing Station runs on: `address` or `address:port`.
    pub address: String,
    /// The console channel that comes in at input 1. The others follow in order.
    pub first: usize,
    /// The mute group (from 1) a soft key switches as REC. 0 = none.
    pub rec_group: usize,
}

impl Default for ConsoleSettings {
    fn default() -> Self {
        Self {
            on: false,
            address: "127.0.0.1".into(),
            first: 1,
            rec_group: 0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStatus {
    pub health: Health,
    pub model: Option<String>,
    /// How many input channels it has, and how many of them have a name.
    pub inputs: usize,
    pub named: usize,
    /// The REC key works, or why it does not.
    pub key_ready: bool,
    pub key_problem: Option<String>,
    #[serde(skip)]
    channels: Channels,
}

/// The colour a track has on the console.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackColor {
    pub track: usize,
    pub color: &'static str,
}

struct Listening {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<ConsoleStatus>>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct Console {
    listening: Option<Listening>,
    first: usize,
    rolling: Arc<AtomicBool>,
    looked: Option<Instant>,
    /// Names that came from the console: they follow it until somebody types another.
    filled: BTreeMap<usize, String>,
    shown: Vec<TrackColor>,
}

impl Console {
    pub fn set_up(&mut self, new: &ConsoleSettings, rec: Sender<ControlAction>) {
        self.listening = None;
        self.first = new.first.max(1);
        self.looked = None;
        if new.on {
            let key = RecKey {
                group: Some(new.rec_group).filter(|g| *g > 0),
                rolling: Arc::clone(&self.rolling),
                rec,
            };
            self.listening = Some(listen(new.address.clone(), key));
        }
    }

    /// For the light of the REC key.
    pub fn rolls(&self, rolling: bool) {
        self.rolling.store(rolling, Ordering::SeqCst);
    }

    pub fn status(&self) -> ConsoleStatus {
        let status = self.listening.as_ref().and_then(|l| l.status.lock().ok());
        status.map(|s| s.clone()).unwrap_or_default()
    }

    pub fn colors(&self) -> &[TrackColor] {
        &self.shown
    }

    /// Once a second: give tracks without a name of their own the console's. `true` = looked.
    pub fn look(&mut self, engine: &Mutex<DesktopEngine>) -> bool {
        if self.looked.is_some_and(|t| t.elapsed() < LOOK_AGAIN) {
            return false;
        }
        self.looked = Some(Instant::now());
        self.bring(engine, false);
        true
    }

    /// Give all tracks the console's names, also those that were typed.
    pub fn take_all(&mut self, engine: &Mutex<DesktopEngine>) {
        self.bring(engine, true);
    }

    fn bring(&mut self, engine: &Mutex<DesktopEngine>, all: bool) {
        let channels = self.status().channels;
        if channels.is_empty() {
            // Gone for a moment or for good: the tracks keep what they have.
            return;
        }
        let Ok(mut g) = engine.lock() else {
            return;
        };
        if g.is_recording() {
            return;
        }
        let new = self.new_names(&g.state.tracks, &channels, all);
        for (track, name) in &new {
            if let Some(t) = g.state.tracks.get_mut(*track) {
                t.name.clone_from(name);
            }
        }
        let colors = self.colors_of(&g.state.tracks, &channels);
        if !new.is_empty() {
            g.bump_state_rev();
        }
        drop(g);
        self.filled.extend(new);
        if colors != self.shown {
            screen::tell("console-colors", &colors);
            self.shown = colors;
        }
    }

    /// The console's channel at the input of a track. A mix, timecode and the slate have none.
    fn channel_of<'a>(&self, t: &TrackDto, channels: &'a Channels) -> Option<&'a ConsoleChannel> {
        if t.role == "MIX" || t.ltc_channel || t.slate {
            return None;
        }
        let channel = channels.get(&(t.input_source? + self.first))?;
        (!channel.name.is_empty()).then_some(channel)
    }

    fn new_names(
        &self,
        tracks: &[TrackDto],
        channels: &Channels,
        all: bool,
    ) -> Vec<(usize, String)> {
        let usual = build_default_tracks(tracks.len());
        let new = tracks.iter().enumerate().filter_map(|(i, t)| {
            let name = &self.channel_of(t, channels)?.name;
            let nobody_typed_it = t.name.trim().is_empty()
                || usual.get(i).is_some_and(|u| u.name == t.name)
                || self.filled.get(&i) == Some(&t.name);
            (*name != t.name && (all || nobody_typed_it)).then(|| (i, name.clone()))
        });
        new.collect()
    }

    /// Only of tracks that are called as on the console.
    fn colors_of(&self, tracks: &[TrackDto], channels: &Channels) -> Vec<TrackColor> {
        let color = |(track, t): (usize, &TrackDto)| {
            let channel = self.channel_of(t, channels)?;
            let color = channel.color.filter(|_| channel.name == t.name)?;
            Some(TrackColor { track, color })
        };
        tracks.iter().enumerate().filter_map(color).collect()
    }
}

/// The REC key on the console.
struct RecKey {
    group: Option<usize>,
    rolling: Arc<AtomicBool>,
    rec: Sender<ControlAction>,
}

impl RecKey {
    fn heard(&self, key: &mut ConsoleKey, on: bool) {
        let rolling = self.rolling.load(Ordering::SeqCst);
        let action = match key.heard(on, rolling, Instant::now()) {
            Some(KeyPress::Record) => ControlAction::Record,
            Some(KeyPress::Stop) => ControlAction::Stop,
            None => return,
        };
        let _ = self.rec.send(action);
    }

    fn switch(&self, key: &mut ConsoleKey, station: &MixingStation) -> Option<WsFrame> {
        if !station.has_console() || station.in_group() > 0 {
            return None;
        }
        let on = key.switch(self.rolling.load(Ordering::SeqCst), Instant::now())?;
        station.switch(on).map(WsFrame::Text)
    }
}

fn listen(address: String, key: RecKey) -> Listening {
    let here = Listening {
        stop: Arc::default(),
        status: Arc::default(),
    };
    let (stop, status) = (Arc::clone(&here.stop), Arc::clone(&here.status));
    let run = move || {
        while !stop.load(Ordering::SeqCst) {
            let ended = find(&address).and_then(|to| follow(to, &key, &stop, &status));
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

fn find(address: &str) -> Result<SocketAddr, String> {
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
    rec: &RecKey,
    stop: &AtomicBool,
    status: &Mutex<ConsoleStatus>,
) -> Result<(), String> {
    let gone = |e: std::io::Error| format!("Mixing Station is gone: {e}");
    let mut wire = TcpStream::connect_timeout(&to, CONNECT)
        .map_err(|e| format!("Mixing Station does not answer at {to}: {e}"))?;
    let wait = if rec.group.is_some() { SOON } else { WAIT };
    wire.set_read_timeout(Some(wait)).map_err(gone)?;
    wire.set_write_timeout(Some(CONNECT)).map_err(gone)?;
    let mut talk = WsClient::new(&to.to_string());
    talk.greet(&mut wire).map_err(|e| e.to_string())?;
    let (mut station, mut buf) = (MixingStation::with_key(rec.group), vec![0; 64 * 1024]);
    let mut key = ConsoleKey::default();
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
                            let heard = station.key_heard();
                            if !station.has_console() || station.in_group() > 0 {
                                key.restart(station.light(), Instant::now());
                            } else if let Some(on) = heard {
                                rec.heard(&mut key, on);
                            }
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
                    tell(&station, rec.group, &key, status);
                }
            }
            Err(e) if is_only_late(&e) => {}
            Err(e) => return Err(gone(e)),
        }
        if let Some(light) = rec.switch(&mut key, &station) {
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

fn key_problem(station: &MixingStation, group: usize, key: &ConsoleKey) -> Option<String> {
    match station.in_group() {
        0 if key.is_stuck() => Some(format!(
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

fn tell(
    station: &MixingStation,
    group: Option<usize>,
    key: &ConsoleKey,
    status: &Mutex<ConsoleStatus>,
) {
    let channels = station.channels();
    let problem = match station.refused() {
        Some(e) => Some(format!(
            "Mixing Station does not tell all it was asked: {e}"
        )),
        None if station.has_console() => None,
        None => Some("Mixing Station runs, but is not connected to a console".into()),
    };
    let key_problem = group.and_then(|g| key_problem(station, g, key));
    if let Ok(mut s) = status.lock() {
        *s = ConsoleStatus {
            key_ready: group.is_some() && problem.is_none() && key_problem.is_none(),
            key_problem,
            health: Health {
                connected: problem.is_none(),
                problem,
                heard: None,
            },
            model: station.model().map(str::to_owned),
            inputs: channels.len(),
            named: channels.values().filter(|c| !c.name.is_empty()).count(),
            channels,
        };
    }
}

#[cfg(test)]
#[path = "console_tests.rs"]
mod tests;

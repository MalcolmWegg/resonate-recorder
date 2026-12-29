//! Radio mic receivers on the network. Each has a thread of its own: one that does not answer
//! holds up nothing.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rr_control::{EwDx, RadioChannel, RadioChannels, RadioMaker, Shure, StripState};
use serde::{Deserialize, Serialize};

use super::Health;
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::screen;
use crate::system::stay_alive::lock;

/// A transmitter's battery is low, or one is not heard any more.
pub const BANNER: &str = "RADIO";
const CONNECT: Duration = Duration::from_secs(3);
/// The longest a thread does not look whether it is to stop.
const WAIT: Duration = Duration::from_millis(250);
const TRY_AGAIN: Duration = Duration::from_secs(3);
/// Levels come once a second. After this long without any the receiver is gone.
const SILENT: Duration = Duration::from_secs(6);
const ASK_AGAIN: Duration = Duration::from_secs(1);
/// Looks (one a second) without a signal before it is told: a drop-out of a moment is normal.
const LOOKS: u8 = 3;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReceiverSettings {
    pub maker: RadioMaker,
    /// `address` or `address:port`.
    pub address: String,
    /// The track (from 0) of the receiver's channel 1, 2, 3 and so on.
    pub tracks: Vec<Option<usize>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RadioSettings {
    pub on: bool,
    pub receivers: Vec<ReceiverSettings>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiverStatus {
    pub health: Health,
    pub channels: RadioChannels,
}

/// The radio mic of a track.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackRadio {
    pub track: usize,
    pub battery_low: bool,
    #[serde(flatten)]
    pub channel: RadioChannel,
}

struct Listening {
    settings: ReceiverSettings,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<ReceiverStatus>>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct Radio {
    receivers: Vec<Listening>,
    shown: Vec<TrackRadio>,
    looked: Option<Instant>,
    alerts: Alerts,
    told: Option<String>,
}

impl Radio {
    pub fn set_up(&mut self, new: &RadioSettings) {
        self.receivers = match new.on {
            true => new.receivers.iter().cloned().map(listen).collect(),
            false => Vec::new(),
        };
        self.looked = None;
    }

    pub fn status(&self) -> Vec<ReceiverStatus> {
        let status = |r: &Listening| r.status.lock().map(|s| s.clone()).unwrap_or_default();
        self.receivers.iter().map(status).collect()
    }

    /// Once a second: hand what is new to the screen, and tell what is wrong. `true` = looked.
    pub fn look(&mut self, engine: &Mutex<DesktopEngine>, strips: &[StripState]) -> bool {
        if self.looked.is_some_and(|t| t.elapsed() < ASK_AGAIN) {
            return false;
        }
        self.looked = Some(Instant::now());
        let mut now = Vec::new();
        for (r, status) in self.receivers.iter().zip(self.status()) {
            for (n, channel) in status.channels {
                let track = r.settings.tracks.get(usize::from(n) - 1).copied().flatten();
                now.extend(track.map(|track| TrackRadio {
                    track,
                    battery_low: channel.battery_low(),
                    channel,
                }));
            }
        }
        if now != self.shown {
            screen::tell("radio", &now);
            self.shown = now;
        }
        let gone = self
            .receivers
            .iter()
            .zip(self.status())
            .filter_map(|(r, s)| {
                // One that never answered is told on the settings page.
                let was = self.alerts.receivers.contains(&r.settings.address);
                (was && !s.health.connected)
                    .then(|| format!("RECEIVER {} IS GONE", r.settings.address))
            });
        let mut wrong: Vec<String> = gone.collect();
        for (r, s) in self.receivers.iter().zip(self.status()) {
            if s.health.connected && !self.alerts.receivers.contains(&r.settings.address) {
                self.alerts.receivers.push(r.settings.address.clone());
            }
        }
        wrong.extend(self.alerts.of(&self.shown, strips));
        let text = (!wrong.is_empty()).then(|| wrong.join(" · "));
        if text != self.told {
            let mut g = lock(engine);
            match &text {
                Some(t) => g.push_banner("WARNING", BANNER, &format!("RADIO MICS: {t}")),
                None => g.clear_banner(BANNER),
            }
            self.told = text;
        }
        true
    }

    pub fn tracks(&self) -> &[TrackRadio] {
        &self.shown
    }
}

/// What is worth a message. A transmitter that was never on is not.
#[derive(Default)]
struct Alerts {
    /// Those that were connected once.
    receivers: Vec<String>,
    /// Looks without a signal since a transmitter was heard on the track.
    without: BTreeMap<usize, u8>,
}

impl Alerts {
    fn of(&mut self, radios: &[TrackRadio], strips: &[StripState]) -> Vec<String> {
        let mut wrong = Vec::new();
        for r in radios {
            let Some(strip) = strips.get(r.track).filter(|s| s.armed) else {
                self.without.remove(&r.track);
                continue;
            };
            let name = &strip.name;
            match r.channel.linked {
                Some(true) => {
                    self.without.insert(r.track, 0);
                }
                Some(false) => {
                    if let Some(n) = self.without.get_mut(&r.track) {
                        *n = n.saturating_add(1);
                        if *n >= LOOKS {
                            wrong.push(format!("{name} NO SIGNAL"));
                        }
                    }
                }
                None => {}
            }
            if r.battery_low {
                let c = &r.channel;
                wrong.push(match (c.battery_percent, c.battery_minutes) {
                    (Some(p), _) => format!("{name} BATTERY {p} %"),
                    (_, Some(m)) => format!("{name} BATTERY {m} MIN"),
                    _ => format!("{name} BATTERY LOW"),
                });
            }
        }
        wrong
    }
}

fn listen(settings: ReceiverSettings) -> Listening {
    let here = Listening {
        settings: settings.clone(),
        stop: Arc::default(),
        status: Arc::default(),
    };
    let (stop, status) = (Arc::clone(&here.stop), Arc::clone(&here.status));
    let run = move || {
        while !stop.load(Ordering::SeqCst) {
            let told = |channels: &RadioChannels| {
                if let Ok(mut s) = status.lock() {
                    s.health.connected = true;
                    s.health.problem = None;
                    s.channels.clone_from(channels);
                }
            };
            let to = address(&settings);
            let ended = to.and_then(|to| {
                super::or_failed(|| match settings.maker {
                    RadioMaker::Shure => shure(to, &stop, &told),
                    RadioMaker::Sennheiser => ew_dx(to, &stop, &told),
                })
            });
            if let (Err(e), Ok(mut s)) = (ended, status.lock()) {
                s.health.connected = false;
                s.health.problem = Some(e);
                s.channels.clear();
            }
            let since = Instant::now();
            while since.elapsed() < TRY_AGAIN && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(WAIT);
            }
        }
    };
    let started = std::thread::Builder::new()
        .name("cart-radio".into())
        .spawn(run);
    if let (Err(e), Ok(mut s)) = (started, here.status.lock()) {
        s.health.problem = Some(e.to_string());
    }
    here
}

fn address(s: &ReceiverSettings) -> Result<SocketAddr, String> {
    let text = s.address.trim();
    if text.is_empty() {
        return Err("type the address the receiver shows in its network menu".into());
    }
    let wrong = |_| format!("{text} is not an address like 192.168.1.30");
    let mut found = if text.contains(':') {
        text.to_socket_addrs().map_err(wrong)?
    } else {
        (text, s.maker.usual_port())
            .to_socket_addrs()
            .map_err(wrong)?
    };
    found
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| format!("{text} is not found"))
}

fn is_only_late(e: &std::io::Error) -> bool {
    use ErrorKind::{ConnectionReset, Interrupted, TimedOut, WouldBlock};
    // `ConnectionReset` of a datagram: Windows says so when nobody listens over there yet.
    matches!(
        e.kind(),
        TimedOut | WouldBlock | Interrupted | ConnectionReset
    )
}

fn shure(to: SocketAddr, stop: &AtomicBool, told: &dyn Fn(&RadioChannels)) -> Result<(), String> {
    let gone = |e: std::io::Error| format!("the receiver is gone: {e}");
    let mut wire = TcpStream::connect_timeout(&to, CONNECT)
        .map_err(|e| format!("no receiver answers at {to}: {e}"))?;
    wire.set_read_timeout(Some(WAIT)).map_err(gone)?;
    wire.set_write_timeout(Some(CONNECT)).map_err(gone)?;
    wire.write_all(Shure::ASK.as_bytes()).map_err(gone)?;
    let (mut receiver, mut buf, mut last) = (Shure::default(), [0; 4096], Instant::now());
    while !stop.load(Ordering::SeqCst) {
        match wire.read(&mut buf) {
            Ok(0) => return Err("the receiver has closed the connection".into()),
            Ok(n) => {
                for question in receiver.take(&buf[..n]) {
                    wire.write_all(question.as_bytes()).map_err(gone)?;
                }
                if !receiver.channels.is_empty() {
                    last = Instant::now();
                    told(&receiver.channels);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionReset) || !is_only_late(&e) => {
                return Err(gone(e));
            }
            Err(_) => {}
        }
        if last.elapsed() > SILENT {
            return Err(format!(
                "{to} does not speak like a Shure receiver, or not any more"
            ));
        }
    }
    Ok(())
}

fn ew_dx(to: SocketAddr, stop: &AtomicBool, told: &dyn Fn(&RadioChannels)) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let wire = UdpSocket::bind(("0.0.0.0", 0)).map_err(text)?;
    wire.connect(to).map_err(text)?;
    wire.set_read_timeout(Some(WAIT)).map_err(text)?;
    let (mut receiver, mut buf) = (EwDx::default(), [0; 8192]);
    let (mut last, mut asked) = (Instant::now(), None::<Instant>);
    while !stop.load(Ordering::SeqCst) {
        if asked.is_none_or(|t| t.elapsed() >= ASK_AGAIN) {
            for question in receiver.ask() {
                match wire.send(question.as_bytes()) {
                    Err(e) if e.kind() != ErrorKind::ConnectionRefused && !is_only_late(&e) => {
                        return Err(format!("nothing can be sent to {to}: {e}"));
                    }
                    _ => {}
                }
            }
            asked = Some(Instant::now());
        }
        match wire.recv(&mut buf) {
            Ok(n) if receiver.take(&buf[..n]) => {
                last = Instant::now();
                told(&receiver.channels);
            }
            Ok(_) => {}
            // Nobody listens there (yet): no reason to ask faster.
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => std::thread::sleep(WAIT),
            Err(e) if is_only_late(&e) => {}
            Err(e) => return Err(format!("the receiver is gone: {e}")),
        }
        if last.elapsed() > SILENT {
            return Err(format!(
                "no EW-DX receiver answers at {to}. From firmware 4 on, set its 3rd party \
                 access to Legacy in Sennheiser Control Cockpit"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "radio_tests.rs"]
mod tests;

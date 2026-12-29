//! OSC: what comes in from panels and other programs, and what they are told.

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, Receiver, Sender};
use rr_control::{
    build_status_osc_messages, BindMode, ControlEvent, ControlStatus, OscArg, OscClient,
    OscControlServer,
};

use super::{Health, OscSettings};

/// A panel that joins later is told everything by then.
const TELL_ALL_AGAIN: Duration = Duration::from_secs(5);
/// Messages that may wait. More are not read from the network until there is room.
const WAITING: usize = 256;

pub struct Osc {
    pub server: Option<OscControlServer>,
    pub heard: (Sender<ControlEvent>, Receiver<ControlEvent>),
    out: Option<OscClient>,
    told: HashMap<String, Vec<OscArg>>,
    all_told: Option<Instant>,
}

impl Default for Osc {
    fn default() -> Self {
        Self {
            server: None,
            heard: bounded(WAITING),
            out: None,
            told: HashMap::new(),
            all_told: None,
        }
    }
}

impl Osc {
    pub fn open(&mut self, s: &OscSettings) -> Health {
        // The old one closes its port before the new one wants it.
        self.server = None;
        self.out = None;
        self.told.clear();
        let mut health = Health::default();
        if !s.on {
            return health;
        }
        let from = if s.network {
            BindMode::LanOptIn
        } else {
            BindMode::LocalhostOnly
        };
        match OscControlServer::start(from, s.port, self.heard.0.clone()) {
            Ok(server) => {
                self.server = Some(server);
                health.connected = true;
            }
            Err(rr_control::ControlError::Io(e)) => {
                health.problem = Some(format!("port {} is not free: {e}", s.port));
            }
            Err(e) => health.problem = Some(e.to_string()),
        }
        match target(&s.send_to) {
            Ok(to) => self.out = to.and_then(|to| OscClient::new(to).ok()),
            Err(e) => health.problem = Some(e),
        }
        health
    }

    /// Send what has changed, and all of it from time to time.
    pub fn tell(&mut self, status: &ControlStatus) {
        let Some(out) = &self.out else {
            return;
        };
        if self.all_told.is_none_or(|t| t.elapsed() > TELL_ALL_AGAIN) {
            self.told.clear();
            self.all_told = Some(Instant::now());
        }
        for message in build_status_osc_messages(status) {
            if self.told.get(&message.address) != Some(&message.args) {
                let _ = out.send_message(&message);
                self.told.insert(message.address, message.args);
            }
        }
    }
}

/// `None` = nobody is to be told.
pub(super) fn target(text: &str) -> Result<Option<SocketAddr>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let wrong = || format!("{text} is not an address like 192.168.1.20:9001");
    let mut found = text.to_socket_addrs().map_err(|_| wrong())?;
    found.find(SocketAddr::is_ipv4).map(Some).ok_or_else(wrong)
}

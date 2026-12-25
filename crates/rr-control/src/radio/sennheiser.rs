//! Sennheiser Sound Control Protocol (SSC v1) of the EW-DX EM: one JSON object a datagram,
//! `null` asks for a value. A receiver answers 424 for a transmitter that is not there, and a
//! channel it does not have not at all; so what is not told again after some questions is over.

use serde_json::Value;

use super::{RadioChannel, RadioChannels};

/// An EM 4 has four.
const CHANNELS: u16 = 4;
/// Questions without an answer after which a value counts as gone. One may get lost on the way.
const UNANSWERED: u8 = 4;

#[derive(Debug, Default)]
pub struct EwDx {
    pub channels: RadioChannels,
    /// Questions since the receiver and its transmitter last spoke, for each channel.
    silent: [(u8, u8); CHANNELS as usize],
}

impl EwDx {
    /// Ask for everything, once a second. Each string is a datagram of its own.
    pub fn ask(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for (i, silent) in self.silent.iter_mut().enumerate() {
            let n = i as u16 + 1;
            (silent.0, silent.1) = (silent.0.saturating_add(1), silent.1.saturating_add(1));
            if silent.0 > UNANSWERED {
                self.channels.remove(&n);
            } else if silent.1 > UNANSWERED {
                if let Some(c) = self.channels.get_mut(&n) {
                    c.gone();
                }
            }
            out.push(format!(
                r#"{{"rx{n}":{{"name":null,"frequency":null}},"m":{{"rx{n}":{{"rssi":null,"divi":null}}}}}}"#
            ));
            out.push(format!(
                r#"{{"mates":{{"tx{n}":{{"battery":{{"gauge":null,"lifetime":null}},"mute":null}}}}}}"#
            ));
        }
        out
    }

    /// One datagram. `false` = not from such a receiver.
    pub fn take(&mut self, datagram: &[u8]) -> bool {
        let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(datagram) else {
            return false;
        };
        let root = Value::Object(root);
        for i in 0..CHANNELS {
            let (n, silent) = (i + 1, &mut self.silent[usize::from(i)]);
            let rx = &root[format!("rx{n}")];
            let level = &root["m"][format!("rx{n}")];
            let tx = &root["mates"][format!("tx{n}")];
            if rx.is_object() || level.is_object() {
                silent.0 = 0;
                receiver_said(self.channels.entry(n).or_default(), rx, level);
            }
            let battery = &tx["battery"];
            if battery["gauge"].is_u64() || battery["lifetime"].is_u64() || tx["mute"].is_boolean()
            {
                (silent.0, silent.1) = (0, 0);
                transmitter_said(self.channels.entry(n).or_default(), tx);
            }
        }
        true
    }
}

fn receiver_said(c: &mut RadioChannel, rx: &Value, level: &Value) {
    if let Some(name) = rx["name"].as_str() {
        name.trim().clone_into(&mut c.name);
    }
    if let Some(khz) = rx["frequency"].as_f64() {
        c.frequency_mhz = Some(khz / 1000.0);
    }
    if let Some(dbm) = level["rssi"].as_f64() {
        c.rf_dbm = Some(dbm as f32);
    }
    match level["divi"].as_u64() {
        Some(0) => {
            c.gone();
            c.antennas = Some(String::new());
        }
        Some(n) => {
            c.linked = Some(true);
            c.antennas = Some(if n == 1 { "A" } else { "B" }.to_owned());
        }
        None => {}
    }
}

fn transmitter_said(c: &mut RadioChannel, tx: &Value) {
    let battery = &tx["battery"];
    if let Some(percent) = battery["gauge"].as_u64() {
        c.battery_percent = u8::try_from(percent).ok().filter(|p| *p <= 100);
    }
    if let Some(minutes) = battery["lifetime"].as_u64() {
        c.battery_minutes = u16::try_from(minutes).ok();
    }
    if let Some(muted) = tx["mute"].as_bool() {
        c.muted = Some(muted);
    }
}

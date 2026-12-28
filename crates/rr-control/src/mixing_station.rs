//! Mixing Station (Q61): what its desktop app tells about the console it is connected to.
//! Formats as version 3.3.1 sends them over its `REST / Websocket` API, looked at with a dLive
//! and an Avantis in its offline mode. It is only read from, except the one mute group that is
//! the REC key (`console_key`), and that only while nothing is in it.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{json, Value};

/// The port in its settings when nobody has changed it.
pub const MIXING_STATION_PORT: u16 = 8080;

const STATE: &str = "/app/state";
const MODEL: &str = "/app/mixers/current";
const LAYOUT: &str = "/console/information";
const SUBSCRIBE: &str = "/console/data/subscribe";
const VALUE: &str = "/console/data/get/ch.";
const GROUP: &str = "/console/data/get/mutegrp.";
/// The kind of channel that has an input.
const INPUT: u64 = 0;

/// An input channel of the console.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleChannel {
    pub name: String,
    /// `#RRGGBB`. `None` = black, or a colour that is not known.
    pub color: Option<&'static str>,
}

#[derive(Debug, Default)]
struct Heard {
    name: String,
    color: Option<usize>,
}

/// One connection. Give it every message; it says what to send back.
#[derive(Debug, Default)]
pub struct MixingStation {
    /// Its own connection to a console.
    connected: bool,
    model: Option<String>,
    /// Where the input channels begin, and how many there are.
    inputs: Option<(usize, usize)>,
    colors: Vec<Option<&'static str>>,
    heard: BTreeMap<usize, Heard>,
    /// What it did not want to tell.
    refused: Option<String>,
    /// The mute group that is the REC key, from 0.
    group: Option<usize>,
    /// The channels in it.
    members: BTreeSet<usize>,
    light: Option<bool>,
    light_came: bool,
}

impl MixingStation {
    /// Mute group `group` (from 1) of the console is the REC key.
    pub fn with_key(group: Option<usize>) -> Self {
        Self {
            group: group.and_then(|g| g.checked_sub(1)),
            ..Self::default()
        }
    }

    /// The first message. All others follow from the answers.
    pub fn hello() -> String {
        ask("GET", STATE, &Value::Null)
    }

    pub fn take(&mut self, message: &str) -> Vec<String> {
        let Ok(message) = serde_json::from_str::<Value>(message) else {
            return Vec::new();
        };
        let path = message["path"].as_str().unwrap_or_default();
        let body = &message["body"];
        match path {
            STATE => return self.state(body["topState"] == "connected"),
            MODEL => self.model = body["currentModel"].as_str().map(str::to_owned),
            LAYOUT => self.layout(body),
            SUBSCRIBE => {
                if let Some(error) = message["error"].as_str().filter(|_| self.connected) {
                    self.refused = Some(error.to_owned());
                }
            }
            _ => self.value(path, &body["value"]),
        }
        Vec::new()
    }

    fn state(&mut self, connected: bool) -> Vec<String> {
        if connected == self.connected {
            return Vec::new();
        }
        // Another console, or none: what the last one was called is no longer so.
        *self = Self {
            connected,
            group: self.group,
            ..Self::default()
        };
        if !connected {
            return Vec::new();
        }
        let subscribe = |path: &str| {
            let body = json!({ "path": path, "format": "val" });
            ask("POST", SUBSCRIBE, &body)
        };
        let mut all = vec![
            ask("GET", MODEL, &Value::Null),
            ask("GET", LAYOUT, &Value::Null),
            subscribe("ch.*.cfg.name"),
            subscribe("ch.*.cfg.color"),
        ];
        if let Some(g) = self.group {
            all.push(subscribe(&format!("ch.*.grp.mute.{g}")));
            all.push(subscribe(&format!("mutegrp.{g}.mute")));
        }
        all
    }

    fn layout(&mut self, body: &Value) {
        let all = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let number = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
        self.colors = all(&body["channelColors"])
            .iter()
            .map(|c| c["name"].as_str().and_then(color))
            .collect();
        self.inputs = all(&body["channelTypes"])
            .iter()
            .find(|t| t["type"].as_u64() == Some(INPUT))
            .and_then(|t| Some((number(&t["offset"])?, number(&t["count"])?)));
    }

    /// `/console/data/get/ch.0.cfg.name`. A value of null = the channel is gone.
    fn value(&mut self, path: &str, value: &Value) {
        if let Some((g, "mute")) = path.strip_prefix(GROUP).and_then(|p| p.split_once('.')) {
            if g.parse().ok() == self.group {
                self.light = value.as_bool();
                self.light_came = true;
            }
            return;
        }
        let Some((n, what)) = path.strip_prefix(VALUE).and_then(|p| p.split_once('.')) else {
            return;
        };
        let Ok(n) = n.parse::<usize>() else {
            return;
        };
        if let Some(g) = what.strip_prefix("grp.mute.") {
            if g.parse().ok() == self.group && value.as_bool() == Some(true) {
                self.members.insert(n);
            } else {
                self.members.remove(&n);
            }
            return;
        }
        let heard = self.heard.entry(n).or_default();
        match what {
            "cfg.name" => heard.name = value.as_str().unwrap_or_default().trim().to_owned(),
            "cfg.color" => heard.color = value.as_u64().and_then(|n| usize::try_from(n).ok()),
            _ => {}
        }
    }

    /// How the REC key is, if the message just taken said so.
    pub fn key_heard(&mut self) -> Option<bool> {
        self.light.filter(|_| std::mem::take(&mut self.light_came))
    }

    pub fn light(&self) -> Option<bool> {
        self.light
    }

    /// How many channels are in the mute group. It is only a key while there are none.
    pub fn in_group(&self) -> usize {
        self.members.len()
    }

    /// The message that switches the light of the REC key.
    pub fn switch(&self, on: bool) -> Option<String> {
        let g = self
            .group
            .filter(|_| self.connected && self.members.is_empty())?;
        let path = format!("/console/data/set/mutegrp.{g}.mute/val");
        let body = json!({ "format": "val", "value": on });
        Some(ask("POST", &path, &body))
    }

    /// The console it is connected to.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref().filter(|_| self.connected)
    }

    pub fn has_console(&self) -> bool {
        self.connected
    }

    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// The input channels, by the number on the console (from 1).
    pub fn channels(&self) -> BTreeMap<usize, ConsoleChannel> {
        let Some((first, count)) = self.inputs else {
            return BTreeMap::new();
        };
        let channel = |(n, h): (&usize, &Heard)| {
            let number = n.checked_sub(first).filter(|n| *n < count)? + 1;
            let color = h.color.and_then(|c| self.colors.get(c).copied().flatten());
            let name = h.name.clone();
            Some((number, ConsoleChannel { name, color }))
        };
        self.heard.iter().filter_map(channel).collect()
    }
}

fn ask(method: &str, path: &str, body: &Value) -> String {
    json!({ "path": path, "method": method, "body": body }).to_string()
}

/// Consoles name their colours, some with an addition (`Red inv`).
fn color(name: &str) -> Option<&'static str> {
    const KNOWN: [(&str, &str); 10] = [
        ("red", "#FF1744"),
        ("green", "#00C853"),
        ("yellow", "#FFD600"),
        ("blue", "#2979FF"),
        ("magenta", "#E040FB"),
        ("cyan", "#00E5FF"),
        ("white", "#EEEEEE"),
        ("orange", "#FF6D00"),
        ("purple", "#AA00FF"),
        ("pink", "#FF80AB"),
    ];
    let name = name.to_ascii_lowercase();
    KNOWN
        .iter()
        .find(|(word, _)| name.contains(word))
        .map(|(_, hex)| *hex)
}

//! Mixing Station (Q61): what its desktop app tells about the console it is connected to.
//! Formats as version 3.3.1 sends them over its `REST / Websocket` API, looked at with a dLive
//! and an Avantis in its offline mode. It is only read from, except the mute groups that are
//! keys of the recorder (`console_key`), and those only while nothing is in them.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{json, Value};

use crate::console_signals::Signals;
use crate::console_values::{ConsoleInput, ConsolePort, Heard, Patch};

/// The port in its settings when nobody has changed it.
pub const MIXING_STATION_PORT: u16 = 8080;

const STATE: &str = "/app/state";
const MODEL: &str = "/app/mixers/current";
const LAYOUT: &str = "/console/information";
const PORTS: &str = "/console/data/paths/routing.out";
const SUBSCRIBE: &str = "/console/data/subscribe";
const METERS: &str = "/console/metering2/subscribe";
const LEVELS: &str = "/console/metering2/0";
const VALUE: &str = "/console/data/get/";
const MEANING: &str = "/console/data/definitions2/";
const SOURCES: &str = "ch.0.routing.srcCfg.0";
/// The kind of channel that has an input.
const INPUT: u64 = 0;
/// How often levels come, in ms.
const LEVELS_EVERY: u64 = 250;

/// What is asked for. Names, colours and the list of ports always are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConsoleWants {
    /// The mute groups (from 1) that are keys.
    pub groups: Vec<usize>,
    /// The port of which the patch is wanted.
    pub port: Option<usize>,
    /// How loud the inputs are, and whether their channel is open.
    pub levels: bool,
    /// The preamps.
    pub inputs: bool,
    /// Which channels are listened to.
    pub solo: bool,
    pub talkback: bool,
}

/// An input channel of the console.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleChannel {
    pub name: String,
    /// `#RRGGBB`. `None` = black, or a colour that is not known.
    pub color: Option<&'static str>,
    pub solo: bool,
    /// It is not muted and its fader is up.
    pub open: bool,
    pub input: ConsoleInput,
}

#[derive(Debug, Default)]
struct Group {
    /// The channels in it.
    members: BTreeSet<usize>,
    light: Option<bool>,
}

/// One connection. Give it every message; it says what to send back.
#[derive(Debug, Default)]
pub struct MixingStation {
    wants: ConsoleWants,
    /// Its own connection to a console.
    connected: bool,
    model: Option<String>,
    /// Where the input channels begin, and how many there are.
    inputs: Option<(usize, usize)>,
    colors: Vec<Option<&'static str>>,
    heard: BTreeMap<usize, Heard>,
    patch: Patch,
    levels: Vec<f32>,
    /// What it did not want to tell.
    refused: Option<String>,
    /// By their number on the console, from 1.
    groups: BTreeMap<usize, Group>,
    /// A light that was just told.
    light_came: Option<(usize, bool)>,
    talkback: BTreeMap<usize, bool>,
    changed: bool,
}

impl MixingStation {
    pub fn new(wants: ConsoleWants) -> Self {
        let groups = wants.groups.iter().filter(|g| **g > 0);
        Self {
            groups: groups.map(|g| (*g, Group::default())).collect(),
            wants,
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
        if path == LEVELS {
            self.read_levels(body);
            return Vec::new();
        }
        self.changed = true;
        match path {
            STATE => return self.state(body["topState"] == "connected"),
            MODEL => self.model = body["currentModel"].as_str().map(str::to_owned),
            LAYOUT => return self.layout(body),
            PORTS => self.patch.read_ports(body),
            SUBSCRIBE | METERS => {
                if let Some(error) = message["error"].as_str().filter(|_| self.connected) {
                    self.refused = Some(error.to_owned());
                }
            }
            _ => {
                if let Some(path) = path.strip_prefix(VALUE) {
                    self.value(path, &body["value"]);
                } else if path.strip_prefix(MEANING) == Some(SOURCES) {
                    self.patch.in_signals = Signals::of(body);
                } else if path.starts_with(MEANING) {
                    self.patch.out_signals = Signals::of(body);
                }
            }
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
            changed: true,
            ..Self::new(std::mem::take(&mut self.wants))
        };
        if !connected {
            return Vec::new();
        }
        let get = |path: &str| ask("GET", path, &Value::Null);
        let mut all = vec![get(MODEL), get(LAYOUT), get(PORTS)];
        if let Some(port) = self.wants.port {
            all.push(get(&format!("{MEANING}routing.out.{port}.0")));
        }
        if self.wants.port.is_some() || self.wants.inputs {
            all.push(get(&format!("{MEANING}{SOURCES}")));
        }
        all.extend(self.wanted().iter().map(|path| {
            let body = json!({ "path": path, "format": "val" });
            ask("POST", SUBSCRIBE, &body)
        }));
        all
    }

    fn wanted(&self) -> Vec<String> {
        let w = &self.wants;
        let mut all = vec!["ch.*.cfg.name".to_owned(), "ch.*.cfg.color".to_owned()];
        let mut add = |wanted: bool, paths: &[&str]| {
            all.extend(paths.iter().filter(|_| wanted).map(|p| (*p).to_owned()));
        };
        add(w.solo, &["ch.*.solo"]);
        add(w.talkback, &["tb.ch.*.talk"]);
        add(w.levels, &["ch.*.mix.on", "ch.*.mix.lvl"]);
        add(
            w.port.is_some() || w.inputs,
            &["ch.*.routing.srcCfg.*", "ch.*.cfg.srcSel"],
        );
        add(
            w.inputs,
            &[
                "ch.*.preamp.trim",
                "ch.*.preamp.inv",
                "ch.*.headamp.*",
                "headamp.*.*",
            ],
        );
        all.extend(w.port.map(|port| format!("routing.out.{port}.*")));
        for g in self.groups.keys().map(|g| g - 1) {
            all.push(format!("ch.*.grp.mute.{g}"));
            all.push(format!("mutegrp.{g}.mute"));
        }
        all
    }

    fn layout(&mut self, body: &Value) -> Vec<String> {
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
        let Some((first, count)) = self.inputs.filter(|_| self.wants.levels) else {
            return Vec::new();
        };
        let meters: Vec<Value> = (first..first + count)
            .map(|n| json!({ "type": 0, "index": n }))
            .collect();
        let body = json!({ "id": 0, "interval": LEVELS_EVERY, "binary": false, "params": meters });
        vec![ask("POST", METERS, &body)]
    }

    fn read_levels(&mut self, body: &Value) {
        #[allow(clippy::cast_possible_truncation)] // a level in dB
        let level = |v: &Value| v[0].as_f64().map_or(f32::NEG_INFINITY, |l| l as f32);
        let levels = body["v"].as_array().into_iter().flatten();
        self.levels = levels.map(level).collect();
    }

    /// `ch.0.cfg.name`. A value of null = the channel is gone.
    fn value(&mut self, path: &str, value: &Value) {
        let mut parts = path.splitn(3, '.');
        let (kind, n, what) = (parts.next(), parts.next(), parts.next().unwrap_or_default());
        let number = n.and_then(|n| n.parse::<usize>().ok());
        match (kind, number) {
            (Some("ch"), Some(n)) => {
                if let Some(g) = what.strip_prefix("grp.mute.") {
                    let group = g.parse::<usize>().ok().map(|g| g + 1);
                    let Some(group) = group.and_then(|g| self.groups.get_mut(&g)) else {
                        return;
                    };
                    if value.as_bool() == Some(true) {
                        group.members.insert(n);
                    } else {
                        group.members.remove(&n);
                    }
                    return;
                }
                self.heard.entry(n).or_default().heard(what, value);
            }
            (Some("headamp"), Some(n)) => self.patch.preamp(&format!("{n}.{what}"), value),
            (Some("mutegrp"), Some(g)) if what == "mute" => {
                if let Some(group) = self.groups.get_mut(&(g + 1)) {
                    group.light = value.as_bool();
                    self.light_came = group.light.map(|on| (g + 1, on));
                }
            }
            (Some("routing"), _) => {
                let (port, output) = what.split_once('.').unwrap_or_default();
                if let Ok(output) = output.parse() {
                    if port.parse().ok() == self.wants.port {
                        self.patch.output(output, value);
                    }
                }
            }
            (Some("tb"), _) => {
                if let Some(Ok(n)) = what.strip_suffix(".talk").map(str::parse) {
                    self.talkback.insert(n, value.as_bool() == Some(true));
                }
            }
            _ => {}
        }
    }

    /// Has something other than levels come since this was asked last?
    pub fn has_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// How a key is, if the message just taken said so: its group, and whether it is lit.
    pub fn key_heard(&mut self) -> Option<(usize, bool)> {
        self.light_came.take()
    }

    pub fn light(&self, group: usize) -> Option<bool> {
        self.groups.get(&group)?.light
    }

    /// How many channels are in the mute group. It is only a key while there are none.
    pub fn in_group(&self, group: usize) -> usize {
        self.groups.get(&group).map_or(0, |g| g.members.len())
    }

    /// The message that switches the light of a key.
    pub fn switch(&self, group: usize, on: bool) -> Option<String> {
        let free = self.groups.get(&group)?.members.is_empty();
        if !self.connected || !free {
            return None;
        }
        let path = format!(
            "/console/data/set/mutegrp.{}.mute/val",
            group.checked_sub(1)?
        );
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

    /// Is somebody talking on a talkback key? `None` = the console has not said yet.
    pub fn talks(&self) -> Option<bool> {
        let known = !self.talkback.is_empty();
        known.then(|| self.talkback.values().any(|on| *on))
    }

    pub fn ports(&self) -> &[ConsolePort] {
        &self.patch.ports
    }

    /// The channel (from 1) that each output of the wanted port gives out.
    pub fn outputs(&self) -> Vec<Option<usize>> {
        let first = self.inputs.map_or(0, |(first, _)| first);
        let channels = self.patch.channels(&self.heard, first).into_iter();
        channels.map(|c| c.map(|n| n + 1)).collect()
    }

    /// How loud the inputs are in dB, channel 1 first.
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }

    /// The input channels, by the number on the console (from 1).
    pub fn channels(&self) -> BTreeMap<usize, ConsoleChannel> {
        let Some((first, count)) = self.inputs else {
            return BTreeMap::new();
        };
        let channel = |(n, h): (&usize, &Heard)| {
            let number = n.checked_sub(first).filter(|n| *n < count)? + 1;
            let channel = ConsoleChannel {
                name: h.name.clone(),
                color: h.color.and_then(|c| self.colors.get(c).copied().flatten()),
                solo: h.solo,
                open: h.is_open(),
                input: self.patch.input(h),
            };
            Some((number, channel))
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
